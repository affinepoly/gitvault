# 05. Concurrency model, deadlines, and cancellation

Status: Proposed
Source analyzed: `/work/decoded/config/pitchfork.rb` and `config/unicorn.rb` (process-per-worker server, `worker_processes`, 15 s request timeout, 130 s for gitauth), the `after_request_complete` hook that exits a worker after a timed-out request, and the rest of `app/` and `lib/` (about 40 files with `Thread.new`, about 15 with `Timeout.timeout`, about 54 with `Mutex` or `Concurrent::`).

## What the current design does

- **Process per request.** Pitchfork (Unicorn-style) runs many worker processes, each handling one request at a time. Concurrency comes from process count.
- **Deadline by killing.** Each request has a 15 s timeout. If a worker does not respond, the master kills it. Inside the worker, `Timeout.timeout` interrupts the running code. The comment at `pitchfork.rb:306` says the state after an interrupt is unknown, so the worker is terminated with `Process.exit!` after the request.
- **Long-running work in the request path.** The gitauth service allows 130 s because `_commit_refs` can be slow. That work runs inside the request.
- **Threads in application code.** Around 40 files spawn threads directly. Shared state is guarded by hand-written mutexes.
- **Work queues separate from web.** Background jobs run in `resqued` and the `projects` processors, outside the web workers.

## Problems

1. **Deadlines are enforced by violence.** Interrupting Ruby code mid-operation can leave a transaction, a git lock, or a file half-written. The fix is to kill the process, which throws away warm caches and in-flight work from other requests on that worker.
2. **Cost of isolation.** Each worker is a full Rails process. Memory is multiplied, and concurrency is capped by the worker count.
3. **Long work blocks a worker.** A 130 s request holds a worker for its full duration.
4. **Ad hoc sharing.** Direct thread creation and hand-rolled mutexes make it unclear what is safe to share.
5. **Interaction with fundamental 01.** A push that is cancelled between the git write and the database commit leaves the two out of step, unless the commit is protected from cancellation.

## Decision

1. **Async runtime: Tokio multi-thread.** Request handlers are async. The process is one binary per service, not one process per request.
2. **No blocking in async code.** Git subprocess calls, CPU-heavy work (pack parsing, diff), and any synchronous I/O run on `spawn_blocking` or a dedicated thread pool with a fixed size. A lint (`clippy::disallowed_methods`) bans `std::process::Command::output` and `std::fs` in async modules.
3. **Deadlines are cooperative, not kills.** Each request carries a `Deadline` in its context. Every await point that does I/O observes it, and returns `ServiceError::Retryable` when the deadline passes. No `Timeout` interrupts running code.
4. **Commit work is shielded from cancellation.** The fundamental 01 write path (git CAS, then the database transaction) runs in a task spawned with `tokio::spawn`. The request future may be dropped by the client disconnecting, but the spawned task finishes the commit or the rollback. Dropping a request never leaves a half-applied push.
5. **Bounded concurrency per repository.** A semaphore keyed by `RepoId` limits concurrent ref updates to one repository. This turns contention on a hot repository into queueing, instead of many `RefMoved` conflicts (fundamental 04).
6. **Global limits at the edge.** A concurrency limit per service and a bounded queue reject excess work with `Retryable` rather than growing memory.
7. **Shared state rules.**
   - Shared state is limited to connection pools, caches, and configuration. These are `Arc` values with interior synchronization.
   - No `std::sync::Mutex` is held across an `.await`. Lock scopes are short, and the lint `await_holding_lock` is enforced.
   - Application code does not spawn unmanaged threads. Background work goes through a supervised task set with a name and an owner.
8. **Panics are contained at task boundaries.** A panic in a request task is caught by the runtime, logged with the `RepoId` and operation name, and returned as `Internal`. The process keeps running. A panic in a commit task is treated as a failed commit, and the reconciler from fundamental 01 repairs any gap.
9. **Graceful shutdown.** On SIGTERM the service stops accepting requests, waits for in-flight commit tasks to finish (up to a bound), then exits. It never exits mid-commit.
10. **Background work is separate.** Outbox relay and reconciliation run as their own services, with their own concurrency limits, so a slow job cannot stall requests.

## Consequences

- Concurrency is controlled by configuration (task limits, pool sizes), not by process count.
- Memory per service is lower than one Rails process per worker.
- A cancelled request may still commit. Clients must treat an error as "unknown" and check state, which fits the idempotent CAS in fundamental 01.
- Blocking work needs an explicit decision about which pool it goes to. That is intended.
- Losing process isolation means a memory leak or an unsafe `unsafe` block can affect every request in the service. Mitigation: review rules for `unsafe` and memory limits per service.

## Open questions

1. Deadline length per operation class. The current 15 s is for all web requests, and 130 s is for gitauth. Keep both numbers, or move to per-endpoint budgets?
2. Size of the blocking pool and the per-repository semaphore. These need load data, which the Ruby system can provide.
3. Should commit tasks be owned by the outbox relay so they survive a service restart, instead of only by graceful shutdown?

## Depends on

- 01. Ref update is the single transaction boundary (the shielded commit).
- 04. Error model (`Retryable` for deadlines and queue rejection).

## Next fundamental

06. API surface and compatibility (how the Rust services expose REST and GraphQL during the strangler migration, and how existing clients are kept working).
