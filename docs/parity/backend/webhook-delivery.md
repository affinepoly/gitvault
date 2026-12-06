# Webhook delivery

Scope: how a domain event becomes an HTTP POST to a user-configured URL: fan-out, payload building, signing, transport (including TLS), retries, the delivery log, redelivery and ping/test. Hook CRUD REST endpoints are covered only where they touch delivery.

## Summary

| Aspect | Legacy | Rust |
|---|---|---|
| Event triggers | 169 `HookEventSubscriber.subscribe` blocks in `config/instrumentation/hooks.rb` plus direct `Hook::Event::*.queue` calls | Only `RefUpdated` outbox rows (push, create, delete) |
| Event types | 73 `*_event.rb` classes in `packages/webhooks/app/models/hook/event/` | 69 registry entries (`events.rs`), 3 payload builders |
| Payload builders | 77 files in `packages/webhooks/app/models/hook/payload/` | `push_payload`, `create_payload`, `delete_payload` (`payload.rs:125,178,194`) |
| HTTP send, signing, TLS, retries | Not in this repo: done by the external Go service `hookshot-go` | In-process: `gitvault-webhooks::delivery` + worker `PlainHttpSender` |
| TLS | Supported by hookshot-go (likely; `insecure_ssl` config is passed through) | **Not supported.** `https://` deliveries fail with `SendError::Tls`; worker refuses to start the consumer unless `GITVAULT_WEBHOOKS_HTTP_ONLY=true` |
| Delivery log | Owned by hookshot-go (queried over HTTP) | New `hook_deliveries` table (`gitvault-store-mysql::webhooks`) |
| Redelivery / ping / test API | Rails endpoints → Aqueduct `hookshot-redeliveries` queue | Endpoints exist in `gitvault-api-webhooks` with a `HookDispatcher` port; only an in-memory recording dispatcher implements it; crate is not mounted in any binary |

Coverage rating: **partial** (push-family delivery works end to end over plain HTTP against MySQL; everything else is missing).

## Legacy

### Where it lives

- `packages/webhooks/` (183 `.rb` files):
  - `app/models/hook.rb` (hook model, config attributes `content_type url secret insecure_ssl address` at `hook.rb:22`, URL validation `hook.rb:850-875`, `insecure_ssl` default `"0"` at `hook.rb:347`).
  - `app/models/hook/event.rb` (918 lines): `Hook::Event.queue` (`event.rb:42`) builds the event and calls `deliver_later`; queue names `deliver_hook_event`, `deliver_hook_event_low`, `enqueue_to_hookshot`, `enqueue_to_hookshot_low` (`event.rb:55-63`); low-priority routing behind the `webhooks_low_priority_queues` flag and disabled on enterprise (`event.rb:69`).
  - `app/models/hook/event/` (80 files, 73 `*_event.rb` event classes) and `app/models/hook/payload/` (77 payload serializers).
  - `app/models/hook/delivery_system.rb` (1706 lines): fan-out to subscribed hooks, payload generation, enqueue to Aqueduct. Queues `hookshot`, `hookshot-events`, `hookshot-redeliveries` (`delivery_system.rb:30-32`), `HOOKS_PER_BATCH = 7000` (`:38`), unacked-redelivery timeout 60 s (`:50`), send retries 3 (`:56`). Separate Aqueduct clients for hookshot (default, staging, Azure), Actions and ChatOps (`:463-553`). `redeliver` (`:110-132`) enqueues `{hook_id, delivery_id, guid, parent, hook_data, needs_public_key_signature}`; hookshot-go re-reads the stored payload. Public-key signing is behind the `public_key_webhook_signing` flag (`:929-937`).
  - `app/models/hookshot/client.rb`: HTTP client to hookshot-go (`SERVICE_NAME = "hookshot-go"`). `deliver` POSTs payloads too large for Aqueduct (`:46`), zstream-encoded with HMAC-signed size headers (`:128-150`); `deliveries_for_hook`, `delivery_for_hook`, `statuses_for_hooks` read the delivery log back (`:69-121`). Client-side retries on 429/5xx, circuit breaker, 8 s timeout (`:172-185`). Requests are authorized with `OpenSSL::HMAC` over `expires/guid/hook_id` using a shared hookshot token (`:12`).
  - `app/models/hookshot/delivery.rb`: status code to label mapping, read model for the deliveries UI/API.
  - `app/models/hook_deliveries_client.rb`, `hook/status_loader.rb`: last-status per hook.
  - `app/jobs/`: `deploy_key_deleted_webhook_job.rb`, `hydro_generate_hookshot_payloads_repository_deleted_job.rb`.
- `packages/repository_hooks/` (1 file): `hydro_repository_hooks_on_push_job.rb` queues `create`/`delete` events on push.
- `app/jobs/deliver_hook_event_job.rb` (queue `deliver_hook_event`, `retry_on StandardError, wait: :polynomially_longer`), `app/jobs/enqueue_to_hookshot_job.rb` (queue `enqueue_to_hookshot`, `retry_on(Exception, attempts: 5)`, tracks `delivered_hook_ids` so a retry skips hooks already enqueued), `app/jobs/post_push_event_to_hookshot_job.rb`.
- `config/background_job_queues/webhooks.yml`: queue tiers (tier 0, start within 10 s for the high queues; tier 1, 3 min for `_low`), `hookworker` pool.
- `config/instrumentation/hooks.rb` (2826 lines): 169 `HookEventSubscriber.subscribe` blocks map ActiveSupport notifications (e.g. `issue.create`) to `Hook::Event::*.queue`. `send_legacy_webhook` lets Events V2 skip the legacy path.
- REST: `app/api/repository_hooks.rb`, `app/api/organization_hooks.rb`: `/tests` (`:67`), `/pings` (`:84`), deliveries list/get via `HookDeliveriesClient` (`:262`, `:310`), redelivery `POST .../deliveries/:id/attempts` (`:340`), with a gateway rate limit config (`:372`).
- `app/mailers/hook_mailer.rb`: staff disable/enable notices.

### Pipeline (legacy)

1. A model change publishes an instrumentation event, or code calls `Hook::Event::XEvent.queue`.
2. `DeliverHookEventJob` (Aqueduct/resqued, `hookworker` pool) hydrates the event and runs `Hook::DeliverySystem#deliver`, which finds subscribed hooks and builds hookshot payloads.
3. Payloads are enqueued to Aqueduct (`hookshot` queue, or Actions / ChatOps queues), or POSTed directly to hookshot-go when larger than the Aqueduct limit (`delivery_system.rb:646`).
4. hookshot-go (Go, not in `/work/decoded`) performs the HTTP request: signing (`X-Hub-Signature`, `X-Hub-Signature-256`), TLS with optional verification skip (`insecure_ssl`), timeouts, redirects, response capture, its own delivery table and retention (the Rails client filters to 30 days, `hookshot/client.rb:82-91`).
5. Redelivery: Rails enqueues to `hookshot-redeliveries`; hookshot-go replays the stored request.

Note: there is no signature computation in the Ruby tree (grep for `Hub-Signature` finds nothing), so the signing format is inferred from the public contract and from the Rust port's comments. Legacy has no automatic disabling of failing hooks in Ruby; only owners or staff toggle `active` (cited in `delivery.rs:1-11`).

## Rust

### Domain: `crates/domain/gitvault-webhooks`

- `hook.rs` (584 lines): hook model, config names (`hook.rs:13`), limits 20 / 30 / 250 (`:19-23`), `insecure_ssl()` (`:139`), `call()` event filter (`:190`), validation (`:262`).
- `events.rs`: registry of 69 event specs (`ev`/`auto`/`flagged`, from `:76`), target kinds and `parent_prefix` for `X-GitVault-Hook-Installation-Target-Type` (`:41`).
- `payload.rs`: `PAYLOAD_SIZE_LIMIT = 26_214_400` (`:21`), push/create/delete payloads (`:125`, `:178`, `:194`), `build_request` (`:244`): JSON or form body, headers `User-Agent: GitVault-Hookshot/<v>`, `X-GitVault-Event`, `X-GitVault-Delivery`, `X-GitVault-Hook-ID`, target id/type, and signatures.
- `signature.rs`: HMAC-SHA1 `X-Hub-Signature` and HMAC-SHA256 `X-Hub-Signature-256` (`:14-15`, `:38-57`), omitted when no secret; constant-time `verify_sha256` (`:59`).
- `url_rules.rs`: URL validation (`validate_url`, `:51`), loopback/disallowed hosts (`:150-159`), resolved-address SSRF check (`check_resolved_addr`, `:207`).
- `delivery.rs`:
  - `HttpRequest` carries `verify_tls` (`:32`) set from `!hook.insecure_ssl()` (`:250`), resolved `addrs` (DNS-rebinding safe), timeout, response cap.
  - `HttpSender` and `Resolver` ports (`:51-58`); `DeliveryPolicy::default` = 10 s timeout, 1 MiB response cap, no loopback (`:71-81`).
  - `status_code_to_label` / `status_class` mirror `hookshot/delivery.rb` (`:96-119`).
  - `deliver` (`:191`) never panics; records size-limit, DNS/SSRF, timeout, connect and TLS errors into `DeliveryRecord`; redirects recorded, not followed (`:265-268`).
  - `redeliver` (`:284`): same GUID and payload, current hook config, `redelivery = true`.
- `consumer.rs`: `OutboxConsumer` implements the core `OutboxHandler` (`:172-194`). Handles only `OutboxPayload::RefUpdated` (`:134-139`); other kinds (`IssueEvent`, `CommentCreated`) are marked processed and skipped. Emits `push` plus `create`/`delete` (`:113-127`). GUIDs derive from outbox event id + position (`DerivedGuids`, `:55`) so a re-send after a crash reuses `X-GitVault-Delivery`. Port errors are `Retryable`; delivery failures (non-2xx, timeouts, TLS) are only recorded, not retried (`:158-167`, `:190`).

### Storage: `crates/adapters/gitvault-store-mysql::webhooks`

- `hooks.rs`: `MysqlHookStore` over legacy `hooks`, `hook_config_attributes`, `hook_event_subscriptions`. `hook_config_attributes.value` is Active Record encrypted in legacy; the shipped `PlaintextCodec` refuses encryption envelopes (`hooks.rs:18-21`, `:49-60`), so hooks with encrypted secrets cannot be loaded until a real codec exists.
- `deliveries.rs`: `MysqlDeliveryLog` over a new `hook_deliveries` table (`insert` `:145`, `for_hook` `:174`); legacy had none (hookshot-go owned it).
- `processed.rs`: `processed_events` (consumer idempotency) and `outbox_dead_letters`.
- Schema: `/work/rust/schemas/webhooks/0001_baseline.sql`.

### Runtime: `crates/api/gitvault-worker`

- `main.rs:33-41`: the webhooks consumer type is `OutboxConsumer<MysqlHookStore, MysqlRepoContext, DerivedGuids, MysqlDeliveryLog, MysqlProcessedLog, PlainHttpSender, DnsResolver>`, run by `gitvault-jobs::OutboxWorker` (lease per repo partition, backoff, dead letters).
- `adapters.rs:78-185`: `PlainHttpSender`, HTTP/1.1 over plain TCP. `exchange` returns `SendError::Tls("https delivery needs a TLS client, which this build lacks")` for any `https://` URL (`adapters.rs:115-116`). Chunked bodies are not decoded (`:159-160`). `DnsResolver` uses `getaddrinfo` (`:67-76`). `MysqlRepoContext` does not supply the pusher email (`:49-53`).
- `config.rs:15`, `:203-207`: `GITVAULT_WEBHOOKS_HTTP_ONLY` must be `true` when the `webhooks` consumer is enabled; `GITVAULT_WEBHOOKS_ALLOW_LOOPBACK` (`:16`).

### TLS: verdict

TLS is **not supported** in Rust today. The domain model carries `verify_tls` correctly and records TLS failures, but the only production `HttpSender` refuses `https://`. Since nearly all real webhook URLs are HTTPS (and marketplace/sponsors hooks must be HTTPS with verification, `hook.rb:858-864`), production delivery is effectively blocked on this.

### API: `crates/api/gitvault-api-webhooks`

- Routes for repo and org hooks including `/tests`, `/pings`, deliveries list/get, and redelivery `.../attempts` (`lib.rs:180-232`).
- `HookDispatcher` port with `ping` and `redeliver` (`lib.rs:125-130`); the only impl is `memory::RecordingDispatcher` (`memory.rs:131`). `DeliveryStore` similarly in-memory.
- Not referenced by `gitvault-server` or `gitvault-api::app` (grep finds no dependent outside the crate itself), so none of this is served.

## What is needed

1. **TLS client** for `HttpSender` (rustls or native-tls), honouring `verify_tls` (`insecure_ssl = "1"` skips verification), connecting to the pre-resolved `addrs` with SNI from the URL host, and mapping handshake/verification errors to `SendError::Tls`. Then drop the `GITVAULT_WEBHOOKS_HTTP_ONLY` gate. Also decode chunked responses or record them raw by design.
2. **Event coverage**: producers and consumers for the other ~66 registered event types. Today the outbox has only `RefUpdated`, `IssueEvent`, `CommentCreated` (`gitvault-core/src/outbox.rs:108-110`), and the webhooks consumer handles only the first. At minimum: `issues`, `issue_comment`, `pull_request`, `pull_request_review*`, `check_run`/`check_suite`, `status`, `release`, `repository`, `member`/`membership`, `installation*`, `ping`, `meta` (hook deleted).
3. **Payload builders** for each new event (legacy has 77 payload files), plus enriched push payload fields (commits list, pusher email, `compare` URL, head commit) if not already full.
4. **Hook scopes beyond repository**: org, business, app (integration) hooks and installation fan-out (`installation_specifics_for`, `delivery_system.rb:1574`). The consumer only calls `hooks_for_repo`.
5. **Production `HookDispatcher`** for ping/test/redeliver: write an outbox row (or a direct job) that the worker turns into a delivery using `delivery::redeliver` with the payload read from `hook_deliveries`.
6. **Mount `gitvault-api-webhooks`** in the server with MySQL `HookStore`/`DeliveryStore` adapters, and the deliveries rate limit (`repository_hooks.rb:372`).
7. **Secret codec**: an Active Record encryption compatible `ConfigCodec` (needs key management, see configuration and fundamental 11) so legacy hooks with secrets can be read and signed.
8. **Retry policy decision**: legacy retries live in hookshot-go (not visible); Rust retries only storage errors. Decide whether failed HTTP attempts are retried automatically (likely not, matching the public "redeliver manually" contract) and document it.
9. **Delivery retention**: prune `hook_deliveries` (legacy shows 30 days, `hookshot/client.rb:82-91`).
10. **Large payloads and fan-out limits**: batching (`HOOKS_PER_BATCH = 7000`) and the per-hook concurrency inside the worker (the consumer delivers sequentially inside one handler call, `consumer.rs:160-167`), so one repository with many hooks blocks its partition.
11. **Optional**: public-key signing (`public_key_webhook_signing`), Actions/ChatOps routing (Actions-internal consumers), staff disable/enable mail (`hook_mailer.rb`, see email.md), audit entries for hook changes.

## Dependencies

- Outbox producers in each domain write path (fundamental 08) for event coverage.
- Persistent stores for issues, pulls, checks, apps (README "Not yet built") so payloads can be rendered.
- Secret management / encryption key configuration (configuration.md, fundamental 11).
- Server MySQL wiring (`gitvault-server` refuses `GITVAULT_MYSQL_URL`) before the REST side is useful.
- Email (staff notices) and audit log for hook lifecycle events.
