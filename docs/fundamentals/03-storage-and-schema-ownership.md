# 03. Storage engine and schema ownership

Status: Proposed
Source analyzed: `/work/decoded/db/` (2,716 Rails migrations, 40 `*-structure.sql` dumps, `db/vschema/*.json`, `db/schema-domains.yml`, `db/tableowners.yaml`, `db/topology`, `db/.mysql-version` = 8), and `config/database.yml`.

## What the current design does

- **Engine:** MySQL 8, behind Vitess, with `utf8mb4_unicode_520_ci` as the default collation.
- **Schema as history:** 2,716 Rails migrations are the record of every change. Schema truth is then dumped into 40 `*-structure.sql` files, one per domain, plus a combined `structure.sql`.
- **Ownership:** `schema-domains.yml` groups tables into domains. `tableowners.yaml` (about 1,370 lines) assigns each table to a team. The domain drives the Vitess keyspace in `db/topology`.
- **Sharding metadata:** `db/vschema/*.json` describes vindexes per keyspace. It is maintained separately from the migrations.
- **Inconsistent types:** `repository_id` is `int` in some tables and `bigint unsigned` in others (see fundamental 02). Some tables use `utf8mb3`, others `utf8mb4`.
- **Dual-write tables:** `abilities-dual-write-structure.sql` and `authnd-dual-write-structure.sql` exist for in-flight data migrations between old and new stores.

## Problems

1. **Four sources of schema truth.** Migrations, structure dumps, vschema, and ownership YAML must agree. Nothing forces that, so they drift.
2. **Migration history is the bulk of the cost.** Replaying 2,716 migrations is slow and fragile. The history mostly records changes that are already baked into the dumps.
3. **Dual-write tables are permanent.** They are created for migrations but never removed, so they clutter every domain.
4. **Inconsistent types and collations.** Joins across domains need casts, and the schema has no single rule to check.
5. **ORM coupling.** Schema logic is spread across ActiveRecord models, callbacks, and validations. The database cannot enforce what the code assumes.

## Decision

1. **One schema, owned in the Rust repo.** Each schema domain is a directory of forward-only SQL migrations: `schemas/<domain>/NNNN_description.sql`. The domain name matches the Vitess keyspace one-to-one.
2. **Baseline from the dumps, not from history.** The first migration per domain is generated from the current `*-structure.sql` files and checked into the repo. The 2,716 Rails migrations are archived and not replayed.
3. **Single source for ownership and sharding.** A `schema.toml` per domain declares: owner team, keyspace, sharding key (`repository_id` or none), and vindexes. The vschema JSON is generated from it. The duplicate YAML files are removed.
4. **CI enforces the contract.** The build fails if:
   - a table has no owner or no domain,
   - a sharded table lacks the sharding key column,
   - a `repository_id` column is not `bigint unsigned`,
   - a table uses a collation other than `utf8mb4_0900_ai_ci`. (Choose one and state it here. Open question 2.)
5. **Typed access, no ORM.** Queries use `sqlx` with compile-time checking against a schema snapshot generated from the migrations. There are no models with callbacks. Writes are explicit SQL in the repository layer, which fundamental 01 relies on.
6. **No dual-write tables in the new schema.** Migration from old stores uses a backfill job plus an outbox (fundamental 01), not a parallel table.
7. **Online changes only.** DDL on large tables runs through an online schema-change tool, and never as a blocking `ALTER`. Each migration states whether it is online or offline.
8. **Forward-only.** Migrations are not rolled back. A bad migration is fixed by a new migration.

## Layout

```
schemas/
  repositories/
    schema.toml            # owner, keyspace, sharding key, vindexes
    0001_baseline.sql      # generated from repositories-structure.sql
    0002_add_repo_state.sql
  repositories_pushes/
    schema.toml
    0001_baseline.sql
```

## Consequences

- One place to answer "who owns this table and how is it sharded?"
- Schema history is short and readable. The baseline is the only large file.
- Adding a table requires an owner and a sharding decision, which is intended.
- Existing data must be migrated by backfill, not by schema replay. That work is in scope for the cutover plan, not this fundamental.

## Open questions

1. Migration tool: `sqlx migrate`, or a custom runner that also drives the online schema-change tool?
2. Collation: `utf8mb4_unicode_520_ci` (current) or `utf8mb4_0900_ai_ci` (MySQL 8 default)? Changing it touches every index.
3. Generated vschema: do we keep the Vitess JSON as the artifact, or generate it at deploy time?

## Depends on

- 02. Repository identity and sharding key (the `repository_id` rule is enforced here).

## Next fundamental

04. Error model and the boundary between domain errors and storage errors.
