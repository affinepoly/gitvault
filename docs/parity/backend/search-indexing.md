# Search indexing (Elasticsearch / Elastomer / Blackbird)

Scope: how legacy keeps search indexes in sync with MySQL and git, how it queries them, and what the Rust rewrite has. The REST search endpoints themselves are covered only as far as they depend on the index.

## 1. Legacy

### 1.1 Elastomer: the Elasticsearch layer (`lib/elastomer`, 120 files)

| Path | Count | Role |
|---|---|---|
| `lib/elastomer/indexes/*.rb` | 25 | One class per index: `audit_log`, `azure_models`, `code_search`, `commits`, `dependabot_alerts`, `discussions`, `enterprises`, `gists`, `issues`, `labels`, `marketplace_listings`, `memex_project_items`, `project_cards`, `projects`, `pull_requests`, `registry_packages`, `releases`, `repos`, `repository_actions`, `showcases`, `topics`, `users`, `vulnerabilities`, `wikis`, `workflow_runs`. Each owns its mapping and settings. |
| `lib/elastomer/adapters/*.rb` | 34 | Turn one database record (type + id) into an index document: e.g. `issue.rb`, `pull_request.rb`, `repository.rb`, `user.rb`, `code.rb` (walks the git tree via `git_repository_code_iterator.rb`), plus `bulk_*` adapters (`bulk_issues`, `bulk_pull_requests`, `bulk_discussions`, `bulk_projects`, `bulk_releases`, `bulk_dependabot_alerts`) that reindex everything under one repository. |
| `lib/elastomer/router.rb`, `router/` (6), `slicer.rb`, `slicers/` (2) | | Resolve which cluster/index is readable or writable for a document (multi-cluster, slicing by value, dual writes during reindex). |
| `lib/elastomer/config.rb` | | Cluster map, read/open timeouts. |
| `lib/elastomer/reindex.rb`, `search_index_manager.rb`, `upgrade_shims.rb` | | Index lifecycle: create, reindex, promote, upgrade. |
| `lib/elastomer/interfaces/**` | 25 | Typed mapping / document interfaces (memex project items etc.). |
| `lib/elastomer.rb` | | Entry points: `store` (index a document through every writable index, `each_writable_index`, retry classification) and `remove_from_search_index` (lib/elastomer.rb:277). |
| `packages/elastomer/app/models/elastomer/interfaces/api/**` | ~50 | Typed request/response wrappers over the ES HTTP API (search, bulk, update/delete by query, aggregations). |

Configuration: `GitVault.elasticsearch_host` / `elasticsearch_audit_log_host` and `elasticsearch_url` (built as `http://<host>`, lib/github/config.rb:2767-2779), `es_query_timeout` (config.rb:2796). Job coordination Redis: `config/redis_search_index_job_coord.yml`.

### 1.2 Indexing jobs

Core pair (`packages/search/app/jobs/`):

- `AddToSearchIndexJob` (`add_to_search_index_job.rb`): `queue_as :index_high`; builds the document through the adapter for `(type, id)` and writes it to every writable index. Dedupe: a SHA1 GUID of `(type, id, opts)` minus transient keys (`self.guid`), one running job per key (`RUNNING_JOBS_PER_KEY = 1`, `JOB_LOCK_TTL = 30.minutes`). Retries: `retry_on ... wait: :polynomially_longer, attempts: 8` for ES connection failures, Freno throttling, missing models, replication lag (`WaitForReplication::DataUnavailable`), lock contention; ~1h18m minimum window per the comment. Pull requests with `MissingCommitInfo` retry 5 times, then re-enqueue with `skip_commit_info_on_failure`. Emits per-type latency metrics (`PerformStats`).
- `RemoveFromSearchIndexJob` (`remove_from_search_index_job.rb`): same queue, `locked_by` lock, 8 retries on ES errors.
- `BlackbirdAccessibleResourcesJob`: precomputes the set of resources an actor may see for code search (Redis-cached, TTL 5 min, 30 s compute timeout).
- `UpdateSemanticVectorsJob`: embeddings for semantic issue search (AI-adjacent; likely out of scope).

Enqueue path: `Search.add_to_search_index(type, id, opts)` (lib/search.rb:27). It stamps `submitted_at`, `request_id`, the GUID, routes `bulk_issues bulk_projects bulk_pull_requests bulk_discussions bulk_releases code commit wiki` to `index_low` (`USE_INDEX_LOW_QUEUE`, lib/search.rb:14), and either `enqueue_once_per_interval`, hands the job to `Search::Aggregator` (request-scoped batching/dedupe, `packages/search/app/models/search/aggregator.rb`), or calls `perform_later`.

Triggers (verified by grep):

- Model callbacks: 30 `synchronize_search_index` methods across packages (issue, pull_request, issue_comment, label, release, repository via `repository/search_dependency.rb`, topic, gist, profile, discussion, project_card, workflow_run, registry package, marketplace listing, business, protected_branch, vulnerability, wiki, ...). 34 `after_commit/after_save/after_destroy` callbacks reference it, e.g. `packages/repositories/app/models/repository.rb:953` (`after_commit :synchronize_search_index, on: [:update, :destroy]`). Example: `Issue#synchronize_search_index` (packages/issues/app/models/issue.rb:2294) delegates to the pull request when the issue backs one, else enqueues remove when destroyed/not searchable, add otherwise; skippable via `GitVault.context[:skip_search_indexing]`.
- 72 direct `perform_later` calls to the two jobs in app/lib/packages, including stale-hit cleanup from the query side (a query that returns a document whose record is gone enqueues a remove, e.g. `packages/gists/app/models/search/queries/gist_query.rb:291`, `packages/commits/.../commit_query.rb:307`).
- Push: `IndexSourceCodeJob` (`app/jobs/index_source_code_job.rb`, `index_high`) for Elastomer code search (gated by `use_elastomer_code_search?` and `code_search_indexing_enabled?`; removes code when the default branch changed or the repo is not searchable, removes on branch delete, else enqueues `code` with `head_commit_sha`). `HydroSearchOnPushJob` publishes to Hydro for Blackbird.
- Hydro events for Blackbird: `search_indexing.repository_changed` (14 instrument sites) and `search_indexing.repository_deleted` (2), published through `BlackbirdSearch::Publisher.override` (standard / low_latency / sync publisher).

Repair and reconciliation:

- `packages/elastomer/app/jobs/elastomer/`: `repair_job.rb` (base), `reconciler.rb`, `partial_backfill_reconciler.rb`, `delete_index_from_clusters_job.rb`, `search_index_primary_cleanup_job.rb`; `reindex_organization_records_job.rb`, `reindex_user_records_job.rb`.
- 15 `app/jobs/repair_*_index_job.rb` subclasses of `Elastomer::RepairJob` (audit log, code search, enterprises, gists, marketplace listings, projects, project cards, registry packages, releases, repository actions, showcases, users, vulnerabilities, wikis, workflow runs). 35 files reference `Elastomer::RepairJob` or `Elastomer::Reconciler` in total.
- Others in `app/jobs`: `PurgeSpammyFromSearchIndexJob`, `SyncMarketplaceSearchIndexJob`, `MemexProjectReindexContentJob`, `UpdatePrivateSearchOnEnterpriseOrgsJob`, `Packages::VisibilityReindexJob`, `SearchKvCleanupExpiredDataJob`, `BlackbirdOnboardJob`, `BlackbirdOnboardReposJob`, `GitVaultConnectIndexAllReposJob`, `SearchEngineIndexing::*` (sitemaps / Bing URL submission; external SEO, not index sync).

### 1.3 Query side

- `packages/search/app/models/search/`: `query.rb` (base), `parsed_query.rb`, `filter_builder.rb`, `filters/` (21), `aggregations/`, `limiters/` (rate limiters), `results.rb`.
- 82 files under `**/search/queries/*.rb` across packages: issues (plus semantic/hybrid variants), repos, users, commits, code, topics, labels, discussions, wikis, gists, releases, projects/memex, workflow runs, registry packages, marketplace, audit log, enterprise, notifications inbox, security alert queries (dependabot, code scanning, secret scanning), stafftools.
- Blackbird (code search service): `packages/search/app/models/blackbird_search/` (14 files + 6 mocks). `client.rb` (612 lines) is a Twirp client (`count`, `query`, `legacy_query`, `suggest`, code-nav `text_document_definition` / `references`, `get_repository_status`, `lazy_index`).
- REST: `app/api/search.rb` exposes `/search/users`, `/search/topics`, `/search/labels`, `/search/repositories`, `/search/issues`, `/search/code`, `/search/commits` (lines 175-598).

## 2. Rust

### 2.1 `crates/domain/gitvault-search` (domain only, ~4.3k lines non-test)

Crate doc (src/lib.rs:1-10) states it explicitly: "Domain only ... Elasticsearch itself and code search (Blackbird) are not here."

- `parser.rs`, `qualifiers.rs`, `query.rs`, `fields.rs`, `range.rs`: the query language and per-type qualifier rules. `SearchType` has only `Issues`, `Repositories`, `Users` (query.rs:56-60).
- `visibility.rs`: repository permission filter; `Directory`-style port methods (`readable_private_repo_ids_owned_by`, `associated_repo_ids`, `protected_repo_ids`, ...; visibility.rs:54-73).
- `filter.rs`: a filter tree mirroring ES `term/terms/range/exists/prefix/bool` (filter.rs:1-3), so an ES adapter would be a translation.
- `documents.rs`: `Index` enum with `Repos`, `Issues`, `Users` only (documents.rs:20-25); document builders `repository_document` (:163), `issue_document` (:367), `pull_request_document` (:491), `user_document` (:600), ported from `lib/elastomer/adapters/{repository,issue,pull_request,user}.rb` (doc comment :3-8).
- `backend.rs`: `SearchBackend` port with a single `search(&SearchRequest)` method (backend.rs:59-61); no write/index/delete method on the port.
- `memory.rs`: `MemorySearchBackend` for tests; `index(doc)` adds/replaces in a `RwLock<Vec<Document>>` (memory.rs:15-30), substring matching, no scoring.

### 2.2 `crates/api/gitvault-api-search`

Routes `/search/repositories`, `/search/issues`, `/search/users` (src/lib.rs:64-71) over the domain crate. Doc comment (lib.rs:10-13) lists not ported: search rate-limit family, `text-match` highlights, semantic/hybrid issue search, archived PR rewrite, and code, commit, topic, label search. Only referenced by its own tests: `gitvault-server` does not depend on it (crates/api/gitvault-server/Cargo.toml lists gitvault-api, -git, -core, -auth, -repos), so these endpoints are not served by the binary.

### 2.3 Other users

`gitvault-audit` reuses the parser and range filters for audit log phrases (crates/domain/gitvault-audit/src/phrase.rs:32-34). `gitvault-projects` notes that legacy goes through ES and does it in memory (src/query.rs:4).

### 2.4 What is absent

- No Elasticsearch client or adapter anywhere (grep for `elastic` only hits comments).
- No indexing pipeline: no outbox consumer, job, or handler that builds documents and writes them. `OutboxPayload` (crates/core/gitvault-core/src/outbox.rs:69-92) carries `RefUpdated`, `IssueEvent`, `CommentCreated`; nothing consumes them for search. `gitvault-worker` wires only webhooks and the reconciler.
- No repair/reconcile/backfill for indexes, no index mappings or lifecycle (create/reindex/promote), no multi-cluster routing.
- No code search (neither Elastomer `code` nor Blackbird).

## 3. What is needed

1. Decision: keep legacy Elasticsearch clusters and mappings during coexistence (most likely, since legacy keeps writing) or a new engine. Either way the Rust read path must produce byte-compatible documents if both writers share an index.
2. Write side of the port: extend `SearchBackend` (or a new `SearchIndexer` port) with `index(doc)`, `delete(index, id, routing)`, `delete_by_query` (repository removal deletes all its issues/PRs/code, see `repository/search_dependency.rb:26-63`).
3. An Elasticsearch adapter crate (e.g. `crates/adapters/gitvault-search-es`): HTTP client, filter-tree to ES DSL translation, index name/cluster routing equivalent to `Elastomer::Router` (writable vs readable indexes, dual-write during reindex), timeouts from config, retry classification matching `err.retry?`.
4. Indexing triggers: an outbox consumer in `gitvault-worker` that maps domain events to (type, id) reindex requests, deduped per document (legacy: one running job per GUID, 30 min lock) and retried with polynomial backoff over ~1h+ before dead-lettering. New outbox payloads are needed for repository create/update/rename/visibility/delete, user/org changes, PR changes, labels/milestones, releases, etc. (legacy has 30 `synchronize_search_index` sites).
5. Document builders for the remaining in-scope indexes if their REST/GraphQL searches are ported: commits, topics, labels, discussions, wikis, gists, releases, projects/project items, workflow runs, registry packages, audit log (audit has its own ES index path, see audit-log.md), security alert indexes.
6. Repair/backfill jobs equivalent to `Elastomer::RepairJob` and the reconcilers (scan MySQL ranges, compare with index, fix drift). Also stale-hit cleanup on read.
7. Code search: decide between Elastomer `code` (push-driven `IndexSourceCodeJob` from `RefUpdated`) and Blackbird (Twirp client + Hydro `search_indexing.repository_changed/deleted` events + accessible-resources precompute). Without it `/search/code` cannot be ported.
8. Mount `gitvault-api-search` in `gitvault-server` with a real backend and the `Directory` / access adapters backed by MySQL.
9. Metrics equivalent to `add_to_search_index.perform.*` (latency since submit, exit reason).

## 4. Dependencies

- Persistent stores for issues, pulls, repos, users (several MySQL store crates exist; server wiring does not, see README "Not yet built").
- Outbox event coverage for non-ref, non-issue domains (jobs.md).
- Authorization adapters for `visibility.rs` ports (permission filtering must be exact).
- Configuration for ES hosts/timeouts (configuration.md) and a TLS-capable HTTP client (shared concern with webhook-delivery.md).
- Audit log search depends on the same ES adapter (audit-log.md).
