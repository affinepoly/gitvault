# 02. Repository identity and sharding key

Status: Proposed
Source analyzed: `/work/decoded/db/topology`, `db/vschema/*.json`, `db/schema-domains.yml`, `lib/github/sql_checkers/table_sharding/statement_checker.rb`, and the `*-structure.sql` files.

## What the current design does

- The database is split into Vitess keyspaces, one per schema domain (`repositories_pushes`, `issues_pull_requests`, `repositories_actions_checks`, `notifications_entries`, and others). Some are unsharded (`0`), and the sharded ones are split into `-80` and `80-`.
- Inside a sharded keyspace, the vschema uses a **hash vindex on `repository_id`**. Every per-repository row is placed by hashing its repository.
- `db/vschema/repositories.json` is empty, so the **`repositories` table itself is unsharded**. It is a global table.
- Child tables that are queried by their own id (for example `issues`, `pull_request_review_comments`, `agent_assignments`) use **lookup vindexes** (`*_id_ks_idx`, about 420 in `issues-pull-requests.json`). These map `id -> keyspace_id` so a lookup by child id can route to the right shard without knowing the repository.
- A lint, `statement_checker.rb`, rejects queries that touch a sharded table without its sharding key. The key is `repository_id` for pushes, ref updates, rule runs, and event-action tables.
- `schema-domains.yml` groups tables into domains, and `tableowners.yaml` assigns each to a team.

## Problems

1. **Two identifiers per row.** A row has its own `id` and a `repository_id`. Many queries are by `id`, so the system needs lookup tables to route them. Each lookup table is another write that must stay consistent with its owner row.
2. **Inconsistent keys.** Some tables use `int` for `repository_id` (for example `pull_request_review_comments`) and some use `bigint unsigned`. A cross-table join then needs a cast, and the schema has no single type for the key.
3. **Global table as a hot spot.** `repositories` is unsharded, but every push updates it (`pushed_at`, `refset_updated_at`). Under the fundamental 01 design, every ref update writes here.
4. **Cross-shard transactions.** A transaction that spans two keyspaces cannot be atomic in this model. Fundamental 01 assumed one transaction per push, so this must be ruled out.

## Decision

1. **`RepoId` is a typed, opaque, globally unique `u64`.** It is generated once and never reused. Every per-repository type in Rust takes `RepoId`, never a raw integer.
2. **Partition key = `RepoId`.** Every per-repository table is partitioned by `RepoId` with one hash function. Child rows carry `RepoId` as a column, even when a lookup by their own id is also needed.
3. **Child ids encode the shard.** A new child id is `(RepoId-derived shard bits) | sequence`, so `id -> shard` is computed without a lookup table. Lookup tables are removed for new tables. Legacy lookup tables remain until migrated.
4. **Transactions are scoped to one `RepoId`.** A command that writes per-repository state is one transaction on one shard. Anything global (the `repositories` row, owners, billing) is written through an outbox, not in the same transaction.
5. **`repositories` moves out of the hot path.** Its push-time fields (`pushed_at`, `refset_updated_at`) move to a per-repo `repo_state` row on the repo's shard. The global row is updated asynchronously from the outbox. This matches fundamental 01.
6. **One type, one key.** All `repository_id` columns become `bigint unsigned` in new schemas. Legacy `int` columns are widened in migration.
7. **Enforcement in the type system.** Repository queries require a `RepoScope` value. A query without one does not compile. This replaces the runtime lint.

## Consequences

- Operations on one repository are local and atomic.
- Cross-repository operations (fork listings, org-wide search, user feeds) become fan-out reads or outbox-fed read models. They are not transactions.
- Renaming or transferring a repository does not move its data, because the `RepoId` is stable.
- Hot repositories can still overload one shard. That is accepted for now; splitting one repository across shards is out of scope.

## Open questions

1. Hash function and shard count: keep Vitess's hash vindex (so the Rust layer is compatible during migration), or choose our own?
2. Shard-bit encoding in child ids: how many bits, and does it survive a reshard?
3. Do forks share a shard with their parent, or does each repo place independently? (Fork networks in `network_id` may need co-location.)

## Depends on

- 01. Ref update is the single transaction boundary.

## Next fundamental

03. Storage engine and schema ownership (migrations, one source of truth for schema, and generated `sqlx` types).
