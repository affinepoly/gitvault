# 08. Background jobs and the outbox relay

Status: Proposed
Source analyzed: `/work/decoded/app/jobs/` (658 job classes), `lib/active_job/queue_adapters/aqueduct_adapter.rb` (enqueue with failover paths and circuit breaker), `lib/active_job/queue_adapters/job_router.rb`, `lib/github/aqueduct/job.rb`, `lib/background_job_queues/`, `config/application.rb` (`queue_adapter = :aqueduct`), the `retry_on_dirty_exit` and `retry_on_recoverable_exceptions` declarations in `app/jobs/`, `Gemfile` (`resqued` 0.13.0), and the `kafka-lite` entry in `Procfile`. Counts from grep: about 1,040 retry or discard references across job files, 22 jobs with uniqueness or dedup logic, 25 references to aqueduct.

## What the current design does

- **ActiveJob on a custom adapter.** Jobs are published through `AqueductAdapter` to a gateway, with failover to another cluster or to hydro. `JobRouter` decides the path per job.
- **Enqueue happens in application code.** A job is queued from a model callback, a controller, or a mutation. Nothing ties the enqueue to the database write that caused it.
- **Retry is declared per job.** `retry_on_dirty_exit` and `retry_on_recoverable_exceptions` are set on each class. Many jobs discard errors silently.
- **Deduplication is per job.** Twenty-two jobs implement their own uniqueness checks.
- **Payloads are arguments.** Jobs receive serialized arguments, which can hold stale state from the time of enqueue.
- **Two systems run side by side.** `resqued` executes jobs, and aqueduct, hydro, and `kafka-lite` carry events.

## Problems

1. **Enqueue is a dual write.** The database change and the enqueue are separate steps. If the process dies between them, the change is committed and the job is lost. If the enqueue succeeds and the commit fails, a job runs for a change that never happened. Fundamental 01 rules out this pattern for pushes, and the same applies here.
2. **Failover changes ordering.** When a job moves to a failover path, its order relative to other jobs for the same repository is lost.
3. **Silent discards.** Declaring a job as discard-on-error hides failures that should page someone.
4. **Stale payloads.** A job that ran late operates on arguments captured earlier, and may repeat or undo newer work.
5. **Per-job dedup is inconsistent.** Each implementation picks its own key, so duplicate suppression is unreliable.
6. **658 job classes with no common contract.** Each one reinvents retry, identity, and error handling.

## Decision

1. **Outbox first, publish second.** A command that changes state writes its events to an `outbox` table in the same transaction and shard as the change (fundamental 01 step 3, fundamental 02 for shard placement). Application code never enqueues directly. There is no enqueue in a callback, controller, or mutation.
2. **One relay publishes.** A separate relay service reads committed outbox rows in order and publishes them to the bus. It marks rows as published only after the bus acknowledges. This is the only publisher in the system.
3. **Ordering is per repository.** The bus key is `RepoId`. Events for one repository arrive in commit order on one partition. Events across repositories are unordered and must not be relied on.
4. **At-least-once, with idempotent consumers.** Each outbox row has a unique id. Each consumer records processed ids in its own table, in the same transaction as its effect. A duplicate delivery is a no-op.
5. **Jobs carry ids, not state.** A job's arguments are the subject id and a version or event id. The job loads current state when it runs. It does not carry a payload that can go stale.
6. **Job identity is explicit.** Every job has a `JobKey` derived from its kind, subject, and event id. The key is the dedupe key. Per-job dedup code is removed in favor of this key.
7. **Retry is declared by error kind, not by job.** Following fundamental 04:
   - `Retryable` errors retry with exponential backoff and jitter, up to a fixed attempt count per job kind.
   - `Client` and `Conflict` errors are not retried. They go to a dead-letter queue with the error and the original key.
   - Discard is not a valid policy. A job that cannot run is dead-lettered, and an alert fires above a threshold.
8. **One routing table, no runtime failover choice.** The routing for each job kind is a static, reviewed table. Failover is an operational setting of the relay, not a per-job decision, and ordering is only guaranteed within the path that delivered the event.
9. **Dead-letter replay is a tool.** The DLQ has a replay command that re-publishes by key, with a dry-run mode.
10. **Migration drains, then cuts over.** For each domain, the old ActiveJob queue is drained and stopped before its outbox producer goes live. Both paths never publish the same event.
11. **Observability is per key.** Lag, attempt count, and DLQ depth are reported per job kind and per repository shard, so one hot repository is visible.

## Consequences

- A committed change always produces its events, and a lost process cannot drop them.
- Consumers must be idempotent. That adds a table per consumer, which is the cost.
- Events are delayed by the relay, which is usually short but visible to users in some flows.
- The relay becomes critical infrastructure and needs its own on-call and capacity plan.
- Jobs that read current state may see a newer state than the event described. Handlers must be written to converge, not to replay.

## Open questions

1. Which bus carries the events: `kafka-lite`, aqueduct, or a new service? This decides the ordering and retention guarantees.
2. Outbox retention and cleanup: how long are published rows kept, and who deletes them?
3. Retry budgets per job kind: the current values are scattered across about 1,040 declarations. They must be collected and reviewed before migration.
4. Which of the 22 jobs with custom dedup logic have a key that the new `JobKey` cannot express?

## Depends on

- 01. Ref update (the outbox is written in the same transaction as the ref change).
- 02. Repository identity (the bus key and shard placement).
- 04. Error model (retry policy by `ErrorKind`).
- 05. Concurrency (the relay is a separate service with its own limits).

## Next fundamental

09. Observability and tracing (request ids across services, metric naming, and how the `RepoId` and `JobKey` appear in logs without leaking private data).
