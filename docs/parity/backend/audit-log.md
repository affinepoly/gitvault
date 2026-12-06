# Audit log

Scope: recording audit entries for user/staff actions and git events, storage and search, retention, streaming to external sinks, exports, and the org/enterprise audit log API.

## Summary

| Aspect | Legacy | Rust |
|---|---|---|
| Emission | `Instrumentation::Model#instrument` / `GitVault.instrument` → `Audit::EventForwarder` subscribed to every key in `Audit::ACTIONS` | `AuditRecorder` port + typed constructors; **no domain crate calls it**; `AuditOutboxHandler` turns `RefUpdated` into `git.push` |
| Action catalog | ~1,411 actions in `lib/audit/action_categories.rb`; field allowlists for 374 per-action lists (+21 per-prefix lists) in `lib/audit/fields.rb` (76,313 lines) | 75 actions in `gitvault-audit/src/catalog.rs` (plus a test-only `no.such`) |
| Storage / search | Elasticsearch (`lib/audit/elastic/`), syslog on enterprise, Driftwood query service on cloud | Only `MemAuditLog` (in-memory recorder + searcher); no ES/MySQL/file adapter |
| Query language | `packages/admin/app/models/search/queries/audit_log_query.rb` | `phrase.rs` (port of the ES query phrase language) |
| Retention | `AuditLogCuratorJob`, `AuditLogSettings.retention_months` | `retention.rs` (policy only, no job) |
| Streaming / export | 10 sink configuration models (S3, Splunk, Datadog, HEC, Azure Blob/Hubs, Google Cloud, Purview, Agent365), stream API, Driftwood web/git exports | None |
| API | `app/api/audit_log/{organization,enterprise,streams,helpers}.rb` | `gitvault-api-audit`: org and enterprise `GET .../audit-log` only; not mounted |

Coverage rating: **partial** (model, catalog subset, query language, redaction and retention rules are ported and tested; no persistent store, no emitters, no streaming, API not served).

## Legacy

### Emission

- `lib/instrumentation/model.rb:39` `instrument(key, payload)`: prefixes the key with the model's event prefix, expands context, publishes on `GitVault.instrumentation_service` (ActiveSupport::Notifications). About 1,103 `instrument :sym` / `.instrument(:sym` call sites and 599 `GitVault.instrument` call sites across `app`, `packages`, `lib` (not all are audit actions; webhooks and stats subscribe to the same notifier).
- `config/initializers/audit_log.rb`: `Audit::EventForwarder.attach!`.
- `lib/audit/event_forwarder.rb`: subscribes to every key in `Audit::ACTIONS`, builds the payload (`GitVault.audit.build_payload`: timestamps, `_document_id`, location, categories), type-checks ids, strips `primary_resource`, and forwards to publishers (`event_forwarder/hydro_publisher.rb`, `dotcom_service_publisher.rb`).
- `lib/audit/model.rb`: `audit(key, options)` helper for models (`audit_service.log("#{prefix}.#{key}")`).
- `lib/github/authentication/attempt.rb:908`: auth attempts audited directly.

### Service and backends (`lib/audit/`, 42 `.rb`)

- `service.rb`: `Audit::Service` with `logger` and `searcher`, staff-identity leak guard (`StaffIdentityLeakError`), `service/prepared_data.rb`.
- `lib/github/config/audit_log.rb`: production enterprise uses `Audit::Multi::Logger` of `Audit::Syslog::Logger` plus `Audit::Elastic::Logger` per ES cluster when enabled; dotcom uses Elastic only; all wrapped in `Audit::BackgroundJob` (async). Searcher is always `Audit::Elastic::Searcher`.
- `background_job.rb:34`: `LogAuditEntryJob.perform_later(action, prepared_payload)`.
- `elastic/` (adapter, logger, searcher, migrator, entry_repair, hit, error), `syslog.rb`, `http_fluentbit/`, `hydro.rb`, `multi.rb`, `test/`.
- `driftwood/` (`query.rb`, `async_query.rb`, `web_export.rb`, `git_export.rb`, `git_event_export.rb`): the cloud query/export service client.
- Catalog: `action_categories.rb` (1,422 lines, ~1,411 action entries), `category_types.rb`, `operation_types.rb`, `fields.rb` (allowlists generated from an external repo), `actions_ip_safe.rb`, `actions_hide_country.rb`, `user_dormancy_actions.rb`, `auth_data.rb`, `context.rb`, `type_checker.rb`.

### Jobs (`app/jobs/`), queue `audit_logs`

`log_audit_entry_job.rb`, `hydro_audit_entry_job.rb`, `audit_log_curator_job.rb` (retention by monthly index slices), `audit_log_stream_health_checker_job.rb`, `rebuild_audit_logs_job.rb`, `repair_audit_log_index_job.rb`. Queues in `config/background_job_queues/audit_logs.yml`: `audit_logs`, `audit_log_stream_health_checker`, `background_instrumentation_job`. Stream processors for Driftwood: `lib/github/stream_processors/audit/`.

### Models (`packages/admin/app/models/`, 26 audit files)

`audit_log_entry.rb` (+ `audit_log_entry/`), `audit_log_settings.rb` (retention months), `audit_log_async_query.rb`, `audit_log_web_export.rb`, `audit_log_git_event_export.rb`, `audit_log_stream_configuration.rb`, `audit_log_sink_configuration.rb` and 9 provider sink configurations; `search/queries/audit_log_query.rb`.

### Surfaces

- REST: `app/api/audit_log/organization.rb`, `enterprise.rb`, `helpers.rb`, `streams.rb` (enterprise stream CRUD and stream key, `streams.rb:41-144`).
- GraphQL: `app/platform/objects/audit_log/` (111 object types) and 39 enums/interfaces/unions under `app/platform/{enums,interfaces,unions}/audit_log`.
- Web: `app/views/{orgs,businesses,settings,stafftools}/audit_log`, sink views under `app/views/businesses/audit_log_*`.
- Locale strings: `config/locales/audit_log_entry.en.yml`.

## Rust

### Domain: `crates/domain/gitvault-audit` (about 3,600 lines)

- `lib.rs:1-38`: module map and stated gaps (no Driftwood; staff-actor masking, external identity lookup and `api.request` disclosure marker not ported; outbox-recorded `git.push` lacks IP/token fields).
- `entry.rs` (560): `AuditEntry`, context fields (actor, `actor_ip`, location, user agent, org/business/repo, token id/type/scopes, `operation_type`, `@timestamp`, `_document_id`), `prepare` (= `PreparedData`), `GeoLookup` port with `NoGeo`.
- `catalog.rs` (403): 75 actions with operation type, category, log visibility (org / business cloud / business server, `:88-91`), IP safety and API field list. Families: `git.{clone,fetch,push}`, `hook.*` (5), `integration_installation.*` (7), `oauth_access.*` (4), `org.*` (incl. actions secrets/variables), `personal_access_token.*` (3), `protected_branch.*` (12), `repo.*` (incl. actions secrets/variables, `access`, `create`, `destroy`, `rename`), `repository_ruleset.*` (3), `team.*` (12), `environment.*` (6).
- `fields.rs`: legacy allowlists used by the catalog.
- `events.rs` (696): typed constructors per catalogued event.
- `phrase.rs` (543): search phrase language (`action:`, `actor:`, `repo:`, `created:` ranges, negation).
- `redact.rs` (343): excluded keys, query-string filtering, IP disclosure, API view (`api_document`).
- `retention.rs`: default 3-month query window, limited history on cloud, curator choices `inf/3/6/9/12` (`:21-26`).
- `recorder.rs`: `AuditRecorder` port and `Auditor` (context + event → entry).
- `search.rs`: `AuditSearch` port, request/page types.
- `outbox.rs`: `AuditOutboxHandler`; only `RefUpdated` → `git.push`; idempotent by deriving `_document_id` from the outbox event id (`outbox.rs:1-14`).
- `memory.rs:128-135`: `MemAuditLog`, the only `AuditRecorder` / `AuditSearch` implementation.

### API: `crates/api/gitvault-api-audit`

- Routes `GET /organizations/{id}/audit-log` and `GET /enterprises/{id}/audit-log` (`lib.rs:103-105`), parameters `phrase`, `include` (web/git/all), cursors, order, `per_page` ≤ 100 (`lib.rs:7-19`). In-memory backend.
- No stream endpoints.

### Wiring

- grep for `gitvault_audit` outside its own crate finds only `gitvault-api-audit`: no domain service (repos, orgs, protection, webhooks, apps, auth) records audit events, and `AuditOutboxHandler` is not registered in `gitvault-worker` (`main.rs:46-52` relay handlers are webhooks and notify only).
- `gitvault-setup/src/accounts.rs:62,175`: models `guard_audit_log_staff_actor?` for the staff user created at setup.

## What is needed

1. **Persistent store + search adapter** implementing `AuditRecorder` and `AuditSearch`: decide Elasticsearch/OpenSearch (legacy-compatible indices and monthly slices) or a relational/columnar store; implement `phrase::compile` output against it; cursor paging.
2. **Emitters**: call `AuditRecorder` (or write an audit outbox kind) from each domain write path with request context (IP, user agent, token): repos (create/destroy/rename/visibility/transfer), protection and rulesets, hooks, apps and installations, tokens, org membership and teams, Actions secrets/variables. Prefer outbox to keep the entry in the same transaction (fundamental 08); carry request facts in the envelope (current gap, `lib.rs:33-36`).
3. **Register `AuditOutboxHandler`** in `gitvault-worker` (new consumer toggle), with a production `AuditDirectory`.
4. **Git events**: `git.clone`/`git.fetch` must come from the git transports (git-transports.md); `git.push` already maps from `RefUpdated`.
5. **Catalog growth**: of ~1,411 legacy actions, add the in-scope families (user/account security, `oauth_application`, `business.*`, `repo.*` remainder, `issue`/`pull_request` admin actions, `secret_scanning`, `dependabot`, `codeowners`, `deploy_key`, `public_key`, `two_factor_authentication`, `members_can_*` policies, etc.).
6. **Staff masking**: `set_staff_actor`, impersonation, `StaffIdentityLeakError` guard; needed before stafftools emits entries (enterprise-admin.md).
7. **Retention job** (curator equivalent) and settings storage.
8. **Streaming** (enterprise): stream configuration storage, sink clients (S3, Splunk HEC, Datadog, Azure, GCS), health checker, stream API (`streams.rb`), stream-key encryption. Likely later priority.
9. **Exports**: web/git exports (JSON/CSV), async queries.
10. **Mount `gitvault-api-audit`** in the server; GraphQL audit types only if GraphQL is ported (graphql.md).
11. GeoIP lookup adapter for `GeoLookup` (location fields), optional.

## Dependencies

- Request context propagation (IP, user agent, token) through `gitvault-api` middleware to domain commands.
- Outbox producers and worker registration (fundamental 08).
- Search infrastructure decision (search-indexing.md) if Elasticsearch is reused.
- Orgs/enterprise persistent stores for visibility rules (org vs business log).
- Stafftools (enterprise-admin.md) for staff-actor semantics.
