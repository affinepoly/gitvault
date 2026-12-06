# Background jobs and their triggers

Scope: the legacy ActiveJob estate (job classes, queueing, scheduling, event-driven triggers) and what the Rust rewrite has in its place (`gitvault-jobs`, `gitvault-worker`, outbox consumers). Out of scope: Copilot/AI/models, Codespaces, Spark jobs (counted below only so the totals match the tree).

## 1. Legacy

### 1.1 Job class counts

Counted with `find ... -name '*.rb'` (files, not classes; nearly every file is one job class).

| Location | Files | Notes |
|---|---|---|
| `app/jobs/` | 658 (575 top-level entries) | 26 subfolders; largest: `actions` 16, `packages` 13, `code_scanning` 12, `reminders` 10, `pages` 10, `memex_hydro_project_automation` 7, `dependabot` 7, `trade_controls` 5, `search_engine_indexing` 3 |
| `packages/*/app/jobs/` | 1,211 across 81 packages | see 1.2 |
| `lib/` | effectively 0 | `lib/github/jobs/facts_from_survey_answers.rb` is the only file under a `jobs` dir and is not a job; the other `lib` hits are clients (`lib/dependabot/twirp/update_jobs_client.rb`) and stats (`lib/github/middleware/stats/tracker/jobs.rb`) |
| **Total** | **~1,869** | fundamental 08 cites 658, which is `app/jobs` only |

Base class: `ApplicationJob < ActiveJob::Base` at `packages/application/app/jobs/application_job.rb`. It mixes in `ActiveJob::TenantContext`, `LockingJob` (Redis locks), `PerformanceResult`, `ScheduledJob`, `SmartDatabaseSelection`, sets `DEFAULT_TIMEOUT = 1.hour`, validates queue names in a `before_enqueue` (`ALLOWED_QUEUE_NAMES`, unrecognised queue reported to Failbot or raised), supports a per-job `ttl`, and wraps every perform in logging/package/source-tag contexts.

### 1.2 Grouping by domain (packages)

Top packages by job file count (`packages/<pkg>/app/jobs`):

| Package | Jobs | In scope? |
|---|---|---|
| security_products | 135 | yes (security alerts) |
| billing | 113 | yes |
| copilot | 106 | no |
| security_overview_analytics | 82 | yes |
| codespaces | 67 | no |
| repositories | 62 | yes |
| github_sponsors | 62 | yes (low priority) |
| issues | 52 | yes |
| notifications | 50 | yes |
| pull_requests | 47 | yes |
| apps | 42 | yes |
| licensing | 34 | yes |
| security_products_enablement | 27 | yes |
| secret_scanning | 27 | yes |
| planning | 20 | yes |
| admin | 14 | yes |
| orgs | 13 | yes |
| growth, external_identities, checks | 12 each | yes |
| dependency_graph | 10 | yes |
| (56 more packages) | 1–9 each | mixed |

Top-level `app/jobs/*.rb` by filename prefix (a rough domain signal): `hydro_*` 35 (event-driven, see 1.4), `remove_*` 25, `update_*` 19, `repair_*` 16 (mostly search-index repair: `repair_users_index_job.rb`, `repair_code_search_index_job.rb`, ...), `spokes_*` 15 (replication), `repository_*` 15, `memex_*` 14, `business_*` 14, `page_*`/`dpages_*` 18, `purge_*` 10, `gitbackups_*` 8, `mailchimp_*` 8.

Jobs relevant to already-ported Rust domains (non-exhaustive, all verified to exist):

- Webhooks: `app/jobs/deliver_hook_event_job.rb`, `enqueue_to_hookshot_job.rb`, `post_push_event_to_hookshot_job.rb`, `hook_delivery_race_condition_check_job.rb`, `queue_memex_project_item_webhooks_job.rb`.
- Search indexing: `app/jobs/search_engine_indexing/` (3), `index_source_code_job.rb`, 16 `repair_*_index_job.rb`, `purge_spammy_from_search_index_job.rb`, `packages/elastomer/app/jobs` (7).
- Audit: `log_audit_entry_job.rb`, `hydro_audit_entry_job.rb`, `audit_log_curator_job.rb`, `rebuild_audit_logs_job.rb`, `repair_audit_log_index_job.rb`, `audit_log_stream_health_checker_job.rb`.
- Email: `mailchimp_*` (8), `email_invoice_job.rb` (billing), `deliver_integration_update_email_job.rb` (apps), `application_delivery_job.rb` (ActionMailer delivery).
- Push fan-out: 25 subclasses of `Repositories::PushHydroMessageJob` (`packages/repositories/app/public/repositories/push_hydro_message_job.rb:5`).

Filename matches for `hook|notif|index|push|receive|mail|email|audit` in all job dirs: 241.

### 1.3 Queueing system

- Adapter: `config/application.rb` sets `config.active_job.queue_adapter = :aqueduct`. The adapter is `lib/active_job/queue_adapters/aqueduct_adapter.rb`: `enqueue` routes via `JobRouter.route_for(job)` and fails over to alternative paths (second aqueduct cluster or Hydro); `enqueue_all` partitions bulk jobs across two gateways; `enqueue_at` handles delayed jobs, bouncing far-future timestamps through `IntermediaryScheduledAqueductJob`.
- Worker runtime: `resqued` 0.13.0 (Gemfile), `config/resqued/` (34 worker-pool files), `Procfile` entries `resqued`, `aqueduct-lite`, `aqueduct-bridge`, `kafka-lite`.
- Queue definitions: `config/background_job_queues/` (141 YAML files, one per area), each queue with `scheduling_hints` (tier, `should_start_within`) and per-deployment placement (dotcom/enterprise/proxima/development).
- Client libs: `lib/github/aqueduct/` (client, composite/staging backends, `resque_import.rb`, socket/status servers), `lib/github/job_coordination/` (Redis/cache-proxy coordination), `config/redis_job_coord.yml`, `config/redis_active_job_payload_pointers.yml` (large payloads stored out of band; likely).
- Retry/discard declarations in job dirs: `retry_on` 669 lines, `discard_on` 186 lines; 445 job files reference locking (`LockingJob`/`lock_with`/`locked_by`).

### 1.4 What enqueues jobs (triggers)

1. **Direct `perform_later` from code** (non-test lines): `app/` 688, `packages/` 1,451, `lib/` 99. Split: controllers 367, `app/api` 67, `app/platform` (GraphQL) 25, package models 858, other jobs 652 (job chains). There is no `app/models`; models live in packages.
2. **Model callbacks**: 1,376 `after_commit`/`after_*_commit` declarations in `packages/*/app/models`; many enqueue (the enqueue is not transactional with the write, fundamental 08 problem 1).
3. **Hydro (Kafka) events bridged to queues**: `config/aqueduct_hydro_message_bridge/dotcom.yml` maps topics to queues (340 `queue:` entries). Code publishes with `GlobalInstrumenter.instrument` (1,217 call sites). The push fan-out is the critical one: topic `gitvault.repositories.v1.Pushed` feeds 25 queues (`hydro_webhook_on_push`, `hydro_notifications_on_push`, `hydro_search_on_push`, `hydro_issues_on_push`, `hydro_pull_requests_on_push`, `hydro_releases_on_push`, `hydro_pages_on_push`, `hydro_actions_on_push`, `hydro_secret_scanning_on_push`, `hydro_code_scanning_on_push`, `hydro_dependency_graph_platform_on_push`, `hydro_repository_hooks_on_push`, `hydro_schedule_maintenance_on_push`, `hydro_stratocaster_on_push` (activity feed), `hydro_wikis_on_push`, `hydro_profiles_on_push`, `hydro_quarantine_commits_on_push`, and others). `gitvault.repositories.v1.RefUpdateRecorded` and `...Purged` have their own fan-out. Example: `app/jobs/hydro_search_on_push_job.rb` re-instruments `search_indexing.repository_changed` for default-branch updates.
4. **Timers (cron)**: `ActiveJob::ScheduledJob.schedule(interval:, scope: :global|:host|:process)` (`lib/active_job/scheduled_job.rb:22`), used in 304 job files; run by `TimerDaemon` (`lib/timer_daemon.rb:64`, Redis-synchronised) from `config/timers.{fe,enterprise,proxima,fs,pages-dfs}.rb` (1,797 lines total), which load `packages/job_scheduling` (`JobEnqueuingProxyJob`, `JobScheduler`).

## 2. Rust

### 2.1 Runtime (`crates/core/gitvault-jobs`)

- `OutboxWorker` (`src/runtime.rs:121`): reads committed outbox rows, groups by partition (`PartitionKey::repo`/`event`, `src/state.rs:27`), takes a lease per partition (`LeaseStore`, `src/state.rs:57`), dispatches to a tuple of `OutboxHandler`s, records attempts (`AttemptStore`, `src/state.rs:95`), dead-letters after `max_attempts`. `tick`/`drain`/`run` at `:181`/`:411`/`:426`. `WorkerConfig` defaults (`:61-90`): batch 100, concurrency 8, lease 60 s, poll 500 ms, shutdown grace 30 s. `Toggle<H>` (`:441`) enables/disables a handler.
- `RetryPolicy` (`src/retry.rs:18`, default at `:27`): base 1 s, cap 300 s, 8 attempts, capped exponential with jitter.
- `Reconciler` (`src/reconcile.rs:198`): repairs ref history/outbox after a git CAS succeeded but the DB commit failed (fundamental 01 decision 6).
- `Shutdown`, `Metrics` (plain counters), `memory` in-memory adapters.
- Core contracts in `crates/core/gitvault-core/src/outbox.rs`: `OutboxEnvelope`/`OutboxPayload` (`:59`, `:69`) with only three variants, `RefUpdated`, `IssueEvent`, `CommentCreated`; `DeadLetters` (`:288`), `HandlerError::{Retryable, Permanent}` (`:294`), `OutboxHandler` (`:303`), `ProcessedLog` + `Idempotent` wrapper (`:317`, `:323`) for at-least-once dedupe.

### 2.2 Persistence (`crates/adapters/gitvault-store-mysql::jobs`, `schemas/jobs/0001_baseline.sql`)

Tables `job_leases`, `job_attempts`, `reconcile_queue` (new, no legacy equivalent). `MysqlJobState` (`src/leases.rs:30`) claims with `FOR UPDATE SKIP LOCKED` (`:78`) and has `prune` (`:147`); `MysqlReconcileQueue` (`src/reconcile.rs:36`, claim at `:128`). Outbox table itself: `schemas/repositories_pushes/0001_ref_history_and_outbox.sql` and `0002_outbox_envelope.sql` (versioned JSON envelope).

### 2.3 Binary (`crates/api/gitvault-worker`)

`src/main.rs` builds one relay with handlers `(Toggle<Webhooks>, Toggle<Notify>)` and passes `Toggle(None)` for notify (`:107`), plus the reconciler (`:115-132`). `src/app.rs` runs both `--once` or forever. Config in `src/config.rs` (env table at `:8-25`): `GITVAULT_WORKER_CONSUMERS` accepts `webhooks`, `notify`, `reconcile`, but `notify` is refused (`:178-181`). Webhook delivery is HTTP only: `GITVAULT_WEBHOOKS_HTTP_ONLY` must be `true` (`:203`), sender is `PlainHttpSender` (`src/adapters.rs:85`).

### 2.4 Outbox consumers

| Consumer | Location | Payloads handled | Wired into worker? |
|---|---|---|---|
| Webhooks `OutboxConsumer` | `crates/domain/gitvault-webhooks/src/consumer.rs:172` | `RefUpdated` (push event; `:136`) | yes |
| Notifications | `crates/domain/gitvault-notify/src/consumer.rs` (`:60`, `:70`), wrapped by `NotifyHandler` (`gitvault-worker/src/adapters.rs:191`) | `IssueEvent`, `CommentCreated` | no, refused by config |
| Audit `AuditOutboxHandler` | `crates/domain/gitvault-audit/src/outbox.rs:63` | `RefUpdated` -> `git.push` | no |
| Activity `ActivityHandler` | `crates/domain/gitvault-activity/src/consumer.rs:289` | all three | no |

### 2.5 Producers

Production code writes only `RefUpdated`: `crates/core/gitvault-core/src/service.rs:125` (the single ref write path, also used by git smart-HTTP pushes, `crates/api/gitvault-git-http/src/push.rs:18-21`) and the reconciler (`gitvault-jobs/src/reconcile.rs:256`). No issue, pull, or comment service writes `IssueEvent`/`CommentCreated` (grep for `OutboxPayload::IssueEvent` outside consumers/tests finds none). Moreover `gitvault-api`'s `AppState` uses the in-memory `MemDb` transaction (`crates/api/gitvault-api/src/app.rs:158`) and `MemReconcile` (`:159`), so API writes today never reach the MySQL outbox the worker reads.

### 2.6 Not present

- No scheduler/cron equivalent of `TimerDaemon` (no cron/interval code outside the worker poll loop). Domain retention rules exist as pure logic with nothing running them on a timer: `crates/domain/gitvault-audit/src/retention.rs` models the `AuditLogCuratorJob` slice-dropping rule; `gitvault-actions` `storage` models artifact retention limits (settings only, no sweeper).
- No delayed jobs (`enqueue_at`), no per-job TTL, no named queues/priorities.
- No generic "job" type for non-outbox work (e.g. repository maintenance, exports, deletes, billing sync); only outbox handlers and the reconciler.
- No dead-letter replay tool (fundamental 08 decision 9); dead letters are written (`MysqlDeadLetters`) but only readable by SQL.
- No bus: the relay calls handlers in-process from MySQL; the fundamental's open question 1 (which bus) is unresolved.

## 3. What is needed

1. **Producers for every event the consumers expect**: issue/PR/comment services must append `IssueEvent`/`CommentCreated` in the same transaction as their write (needs the MySQL issues/timeline stores to share the transaction with the outbox).
2. **Wire persistent stores into `gitvault-server`** so API writes land in the MySQL outbox (README "Not yet built"); swap `MemReconcile` for `MysqlReconcileQueue`.
3. **Production adapters for `gitvault-notify` `Directory`/`Outgoing`**, then lift the `notify` refusal; wire `AuditOutboxHandler` and `ActivityHandler` as consumers (each with a `ProcessedLog`).
4. **Expand `OutboxPayload`** to cover the legacy fan-out topics that matter: repository created/deleted/renamed/transferred/purged, member/team changes, release published, check suite/run and status changes, workflow runs, deployments, installation changes. Each legacy `hydro_*_on_push` queue should map to either a consumer of `RefUpdated` or be dropped as out of scope (Copilot, Codespaces, models, sponsors analytics).
5. **A scheduler** for periodic work (the 304 `schedule(interval:)` jobs): a leased singleton tick in the worker that writes "timer" rows or runs registered periodic tasks; first users: audit retention, actions retention, outbox/lease pruning (`MysqlJobState::prune`), stale webhook delivery cleanup, search-index repair.
6. **A command-style job queue** for work not caused by a committed fact (repo deletion/purge, exports, bulk org operations, billing sync), with `JobKey` dedupe (decision 6) and delayed execution; can reuse lease/attempt tables.
7. **DLQ replay tool** (`gitvault-admin` subcommand) with dry run; per-kind lag/DLQ metrics exported (fundamental 09).
8. **Inventory of the ~1,869 legacy jobs** mapped to: port / fold into a consumer / drop (out of scope) / replace with synchronous code. The retry budgets (669 `retry_on`, 186 `discard_on`) need review per fundamental 08 open question 3.
9. **Cutover plan per domain** (decision 10: drain legacy queue, then enable outbox producer).

## 4. Dependencies

- Persistent wiring of `gitvault-server` (configuration.md) and MySQL stores for issues/pulls/timeline.
- Webhook TLS delivery (webhook-delivery.md) before the webhooks consumer can serve real hooks.
- Notifications delivery and email (notifications-delivery.md, email.md) for the notify consumer.
- Search indexing (search-indexing.md) needs `RefUpdated`/repo events and a scheduler for repair.
- Audit log (audit-log.md) for `AuditOutboxHandler` wiring.
