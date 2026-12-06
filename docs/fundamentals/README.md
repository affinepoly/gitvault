# Fundamentals (Rust rewrite)

Short design notes on the core decisions of the GitVault rewrite. Written periodically, one fundamental per file, numbered in the order they were decided.

| # | Fundamental | Status |
|---|---|---|
| 01 | [Ref update is the single transaction boundary](01-ref-update-transaction.md) | Proposed |
| 02 | [Repository identity and sharding key](02-repository-identity-and-sharding.md) | Proposed |
| 03 | [Storage engine and schema ownership](03-storage-and-schema-ownership.md) | Proposed |
| 04 | [Error model and layer boundaries](04-error-model.md) | Proposed |
| 05 | [Concurrency model, deadlines, and cancellation](05-concurrency-and-cancellation.md) | Proposed |
| 06 | [API surface and compatibility](06-api-surface-and-compatibility.md) | Proposed |
| 07 | [Authorization model](07-authorization-model.md) | Proposed |
| 08 | [Background jobs and the outbox relay](08-background-jobs-and-outbox.md) | Proposed |
| 09 | [Observability and tracing](09-observability-and-tracing.md) | Proposed |
| 10 | [Testing strategy and the parity oracle](10-testing-and-parity-oracle.md) | Proposed |
| 11 | [Deployment, configuration, and secrets](11-deployment-configuration-and-secrets.md) | Proposed |
| 12 | [Legacy adoption plan](12-legacy-adoption-plan.md) | Proposed |
| 13 | [Governance and decision records](13-governance-and-decision-records.md) | Proposed |
