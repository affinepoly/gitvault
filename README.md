# GitVault Rust rewrite

Workspace for the Rust rewrite. Design decisions live in `docs/fundamentals/`.

## Crates

- `gitvault-core`: domain types and the `UpdateRef` service.
  - `protection`: classic branch protections (rule selection, evaluation, bypass); see `docs/parity/branch-protection.md`
  - `ids`: `RepoId`, `RepoScope`, sharding (fundamental 02)
  - `refs`: `RefName`, `Oid`, `UpdateRef` (fundamental 01)
  - `error`: error model with `ErrorKind` (fundamental 04)
  - `ports`, `service`: ordering: authorize, branch protections, name guards, pre-receive hooks, git CAS, one transaction (fundamentals 01, 07, 08)
  - `memory`: in-memory adapters for tests

## Run

    cargo test
    cargo clippy --all-targets

## Crates (cont.)

- `gitvault-store-mysql`: `Transactional` over MySQL (sqlx 0.9). One transaction writes `ref_history` and `outbox` rows. Schema is `schemas/repositories_pushes/0001_ref_history_and_outbox.sql`.
  - Integration tests in `tests/integration.rs` are `#[ignore]`d. Run them with `GITVAULT_TEST_MYSQL_URL=mysql://... cargo test -p gitvault-store-mysql --test integration -- --ignored` against a disposable MySQL 8 database. They have **not been run yet**.

- `gitvault-git`: `RefStore` over the git CLI. The compare-and-swap is `git update-ref <ref> <new> <old>`, so git verifies the old value under the ref lock. `FlatLocator` maps a `RepoId` to `<root>/<repo_id>.git`, the last segment of the legacy layout. Tests run against real bare repositories, including eight concurrent updates with exactly one winner. `ScriptHooks` runs custom pre-receive hooks as local executables (`hooks.rs`).

- `gitvault-api`: HTTP API (axum). The REST ref endpoints from `app/api/git_refs.rb`: get, get-all, matching, the deprecated list, create, update, and delete. Parity notes and known gaps are in `docs/parity/git-refs.md`. **Writes are not safe to expose yet**: classic branch protections, repository rulesets (`gitvault_core::rulesets`) and pre-receive hooks are enforced, but there is no persistent ruleset store, several rules fail closed, and the MySQL `ProtectionStore` is untested against a real database.

## Not yet built

- Replication: the legacy system commits refs on every replica with a three-phase commit (`DGit.update_refs_coordinator`). `gitvault-git` is single-host.
- Locator for the legacy network layout (`<network storage path>/<repo_id>.git`), which needs the network id from the database.
- Authorization service adapter.
- A persistent `RulesetStore` (only the in-memory one exists; the default `Deps` store is empty and enforces nothing).
- Running the MySQL `ProtectionStore` (`gitvault-store-mysql::protection`) against a real database: its integration tests have never run. Teams, apps and deploy keys in allowances are not modelled (fail closed).
- Reconciler: `ReconcileQueue` is only a port.
- `RepoScope` is defined but not yet required by the ports.
- sqlx compile-time query checking (fundamental 03) needs a database at build time; queries are runtime-checked for now.

