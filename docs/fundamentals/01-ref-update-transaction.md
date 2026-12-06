# 01. Ref update is the single transaction boundary

Status: Proposed
Source analyzed: `/work/decoded` (Rails monolith). Schema observed in `db/repositories-structure.sql`, `db/repositories-pushes-structure.sql`, and `db/*-dual-write-structure.sql`.

## Problem in the current design

A push or ref change touches several stores, and no single transaction covers them:

- **Git refs** live on the gitrpcd daemons (`gitrpcd1..5`), outside MySQL.
- **Repository metadata** lives in `repositories` (`pushed_at`, `pushed_at_usec`, `refset_updated_at`, `disk_usage`, `watcher_count`, and more).
- **Push history** is written to `pushes` and `ref_pushes`.
- **Events and side effects** go to `event_action_ref_updates` and to Stratocaster and notification tables.
- **Authorization** data is dual-written (`abilities-dual-write`, `authnd-dual-write`).

The codebase has 218 `transaction` blocks and 106 after-commit or after-save callbacks. Side effects are spread across callbacks, so the order and atomicity of a push are hard to reason about. A failure midway can leave git and the database disagreeing.

## Decision

1. **Git is the source of truth for refs.** The database never stores a ref value as authoritative. It stores history and derived state.
2. **One aggregate per ref update.** A ref update is one Rust command, `UpdateRef { repo, ref, expected_old, new }`. It is the only place that changes ref-related state.
3. **Condense the transactions.** Each command runs as exactly one database transaction that writes:
   - the `pushes` row and the `ref_pushes` upsert,
   - the `repositories` denormalized fields (`pushed_at`, `refset_updated_at`),
   - an `outbox` row for every side effect (events, notifications, Stratocaster, search index).
   No side effect runs inside the transaction. No callback fires a second write.
4. **Git write happens first, under compare-and-swap.** The ref moves with `expected_old`. If the CAS fails, the command returns a conflict and writes nothing.
5. **Outbox for everything else.** A relay reads committed outbox rows and delivers them. Delivery is at-least-once, so consumers are idempotent keyed by `outbox.id`.
6. **Reconciliation, not dual writes.** If the DB write fails after the git write succeeds, a reconciler re-reads the ref from git and repairs history from the ref reflog. There are no dual-write tables in the new design.

## Commit ordering

```
1. validate (authz, branch rules)           no write
2. git CAS: ref expected_old -> new         external, idempotent by (repo, ref, new)
3. BEGIN
     insert pushes, upsert ref_pushes
     update repositories (pushed_at, refset_updated_at)
     insert outbox rows
   COMMIT
4. relay outbox -> events, notifications, search
```

Step 3 is the only transaction. Step 2 is retried on DB failure, which is safe because the CAS makes the git write idempotent.

## Consequences

- Fewer, larger transactions with explicit scope. Easier to test: one command in, one commit out.
- Side effects are asynchronous and must tolerate duplicates.
- A push can be visible in git before its history row exists, for a short window. Readers of history must accept that lag.
- Authorization is checked before the git write, in the same process, so no dual-write of permissions is needed.

## Open questions

1. Is `repositories.pushed_at_usec` needed, or can `pushed_at` with microsecond precision replace it?
2. Does the MySQL/Vitess sharding require the push transaction to stay within one shard? (The `repositories` row and its `pushes` rows should share a shard key, `repository_id`.)
3. Where does the outbox live: the same MySQL database, or a log such as Kafka (`kafka-lite` exists in the Procfile)?

## Next fundamental

02. Repository identity and sharding key (`repository_id` as the partition key across all per-repo tables).
