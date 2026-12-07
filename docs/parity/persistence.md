# Persistence parity: legacy MySQL vs Rust

Inventory produced on 2026-12-06 against `main` at `fa730cb`, by reading `/work/decoded/db/*-structure.sql`, `/work/decoded/db/schema-domains.yml`, `/work/rust/schemas/*`, `crates/adapters/gitvault-store-mysql` and the binaries. See `docs/parity/schema.md` for the per-table baseline notes; this page is the coverage view.

## 1. Summary

- **Layout:** every MySQL adapter lives in one crate, `crates/adapters/gitvault-store-mysql`, with one module per domain (`src/accounts/`, `checks/`, `credentials/`, `issues/`, `jobs/`, `notify/`, `pulls/`, `repos/`, `webhooks/`), each behind a default-on cargo feature. The crate root holds `map_error`, `MysqlTransactional` and `MysqlProtectionStore`. Integration tests are in the crate's `tests/`, one file per domain. (Until 2026-12-06 these were ten crates, `gitvault-store-mysql-<domain>`.)

- **Legacy:** about 1,400 `CREATE TABLE` statements in 39 `db/*-structure.sql` dumps. The largest dumps are `structure.sql` (251), `collab` (207), `issues-pull-requests` (177, of which 89 are Vitess `_id_seq`/`_idx` tables), `vt` (122) and `repositories` (79). `db/schema-domains.yml` maps about 1,206 tables to 91 schema domains.
- **Rust:** 112 tables in 18 directories under `schemas/*/NNNN_*.sql` (section 3.1 lists the nine added on 2026-12-06).
  - 93 tables are copied from the legacy dumps. Their column names match legacy: none dropped, added or renamed. Only column names were compared. The SQL headers say types, indexes and collations are kept verbatim.
  - 10 tables are new (section 3.2).
- **Wiring:**
  - `gitvault-server` persists in MySQL when `GITVAULT_MYSQL_URL_FILE` (or `GITVAULT_MYSQL_URL`) is set: repositories, accounts, abilities, tokens, ref history/outbox, reconcile queue, issues, timeline and classic branch protections (section 4). The other domains stay in memory, and the server lists them as EPHEMERAL at startup.
  - `gitvault-worker` uses MySQL for webhooks, the jobs/outbox relay and reconcile.
  - `gitvault-admin` uses MySQL for accounts, credentials, repositories and setup.
- **Tests:** every MySQL integration test is `#[ignore]`d with a reason and needs `GITVAULT_TEST_MYSQL_URL`. On 2026-12-06 every suite was run against MySQL 8 and passes (section 5). There is no CI job yet.

## 2. Port traits vs MySQL adapters vs schemas

| Domain crate | Port traits | MySQL adapter (crate::Type) | Schema dir | In-memory only? |
|---|---|---|---|---|
| gitvault-core (`src/ports.rs`, `auth.rs`, `outbox.rs`, `protection.rs`, `rulesets`) | Transactional, OutboxSource, ProtectionStore, RulesetStore, RepoDirectory, RepoFactsSource, DeadLetters, ProcessedLog, ReconcileQueue, RefStore/RefReader, PreReceiveHooks, StatusCheckOracle | `store_mysql::MysqlTransactional`, `store_mysql::MysqlProtectionStore`, `store_mysql::repos::MysqlRepoStore` (RepoDirectory, RepoFactsSource), `store_mysql::repos::MysqlRulesetStore`, `store_mysql::webhooks::MysqlDeadLetters`/`MysqlProcessedLog`, `store_mysql::jobs::MysqlReconcileQueue` | repositories_pushes, rulesets, repositories, webhooks, jobs, crate-local branch_protections | Refs are stored in git (`gitvault-git::GitCli`) |
| gitvault-jobs | LeaseStore, AttemptStore, ReconcileStore, HistoryLookup, RefLog | `store_mysql::jobs::MysqlJobState`, `MysqlReconcileQueue`, `MysqlHistoryLookup` | jobs (all new) | RefLog: file-based (`gitvault-worker/src/reflog.rs`) |
| gitvault-repos | RepoStore, AccountLookup | `store_mysql::repos::MysqlRepoStore`, `MysqlAccounts` | repositories | Reads `configuration_entries` and `retired_namespaces`, which have **no schema** |
| gitvault-users | UserStore | `store_mysql::accounts::MysqlUserStore` | usersd | Reads `email_roles` and `reserved_logins`, which have **no schema** (DDL only inline in tests) |
| gitvault-orgs | OrgStore | `store_mysql::accounts::MysqlOrgStore` | usersd | no |
| gitvault-authz | AbilityStore | `store_mysql::accounts::MysqlAbilityStore` | iam_abilities, iam | no |
| gitvault-auth | TokenStore | `store_mysql::credentials::MysqlTokenStore` | credentials, permissions | no |
| gitvault-apps | AppStore, TokenStore, RepositoryDirectory | `store_mysql::credentials::MysqlAppStore`, `MysqlInstallationTokenStore` | credentials | RepositoryDirectory has no adapter |
| gitvault-issues | IssueStore | `store_mysql::issues::MysqlIssueStore` | issues_pull_requests/0001 | no |
| gitvault-timeline | CommentStore, EventStore, ReactionStore | `store_mysql::issues::MysqlTimelineStore` | issues_pull_requests | no |
| gitvault-pulls | PullStore, IssueBacking, MergeCommits, RefWriter, TreeLookup | `store_mysql::pulls::MysqlPullStore`, `MysqlIssueBacking` | issues_pull_requests/0002 | The git-side ports are git-backed |
| gitvault-checks | CheckStore, StatusStore, DeploymentStore | `store_mysql::checks::MysqlCheckStore`, `MysqlStatusStore`, `MysqlDeploymentStore` | repositories_actions_checks (4 tables) | `deployments` and `deployment_statuses` have **no schema** (inline in tests) |
| gitvault-notify | SubscriptionStore, SettingsStore, EntryStore, ProcessedEvents, Directory, Outgoing | `store_mysql::notify::MysqlNotifyStore` (the first 4) | notifications | `notification_entries` and `notification_summaries` have no schema. Directory and Outgoing are in-memory only. |
| gitvault-webhooks | HookStore, DeliveryLog, ProcessedEvents, RepoContext, HttpSender, Resolver | `store_mysql::webhooks::MysqlHookStore`, `MysqlDeliveryLog`, `MysqlProcessedLog` | webhooks | The sender is `PlainHttpSender` in the worker and refuses https |
| gitvault-actions | RunStore, CredentialStore, RunnerService, SecretKeys, ... | none | none | **yes** |
| gitvault-activity | EventStore, ActivityDirectory | none | none | **yes** |
| gitvault-audit | AuditRecorder, AuditSearch | none | none (legacy audit storage is external) | **yes** |
| gitvault-billing, gitvault-billing-usage | Entitlements, UsageStore, BudgetStore, ... | none | none (legacy `billing-structure.sql`: 35 tables) | **yes** |
| gitvault-commit-comments | CommitCommentStore, CommitCommentReactionStore | `store_mysql::commit_comments::MysqlCommitCommentStore` | issues_pull_requests/0005 (`commit_comments`, `commit_comment_reactions`) | no |
| gitvault-discussions | DiscussionStore, NumberSequence | none | none (legacy: 21 tables) | **yes** |
| gitvault-gists | GistStore, GistOwnerIndex, GistRefs, GistGit, ... | none | none (legacy `gists`, `gist_comments`, `starred_gists`, `gist_comment_edits`) | **yes** |
| gitvault-packages | PackageStore, BlobStore, ... | none | none (legacy: 13 tables) | **yes** |
| gitvault-pages | PagesStore, CertificateStore, ... | `store_mysql::pages::{MysqlPagesStore, MysqlBuildQueue, MysqlDeploymentStatuses}` | pages (pages, page_builds + `warning`, page_deployments; new pages_build_jobs, pages_build_dedupe_keys, pages_deployment_statuses) | Certificates, protected domains and health checks stay in memory |
| gitvault-projects | ProjectStore, Membership | none | none (legacy: projects 12 tables, memexes 22) | **yes** |
| gitvault-repo-admin | StarStore, TopicStore, DeployKeyStore, AutolinkStore, InvitationStore, ... | `store_mysql::repo_admin::*` | repo_admin (public_keys, stars, topics, repository_topics, key_links), repositories (repository_invitations) | Transfers and the network/fork ports are not persisted | **yes** |
| gitvault-review-comments | CommentStore, DiffSource | none for this port (only `MysqlPullStore` touches review tables) | issues_pull_requests | **yes** |
| gitvault-search | SearchBackend, Directory, RepoAccess | none | none (legacy uses Elasticsearch) | **yes** |
| gitvault-security | AdvisoryDatabase, CodeScanningEngine, SecretDetector | none | none | **yes** |
| gitvault-wikis | WikiStore, WikiReader, WikiObjectWriter | none | `repository_wikis` exists in the schema, but has no adapter | **yes** |
| releases (`gitvault-api/src/releases`), `gitvault-release-assets` | ReleaseStore, AssetStore | `store_mysql::releases::MysqlReleaseStore` (rows; `gitvault_api::stores::AnyReleases` converts), `MysqlAssetStore` | repositories (`0003_releases`), asset_objects | no |

**Count:** 28 domain crates.
- With at least one MySQL adapter: repos, users, orgs, authz, auth, apps, issues, timeline, pulls, checks, notify and webhooks, plus core/jobs.
- In-memory only (12): actions, activity, audit, billing, billing-usage, discussions, gists, packages, projects, search, security and wikis.

## 3. Legacy tables by domain vs Rust schemas

| Legacy domain (tables) | Main legacy tables | Rust dir | Rust tables |
|---|---|---|---|
| repositories (53) + collab (35) + ballast (4) | repositories, repository_networks, releases, repository_topics, mirrors, custom_property_*, merge_queues | repositories | 17 (repositories, networks, redirects, invitations, transfers, wikis, sequences, auth_versions, key_values, internal_repositories, network_privileges, protected_branches, branch_actor_allowances, required_status_checks, review_dismissal_allowances, orchestrations, mirrors) |
| rulesets | repository_rulesets, repository_rule_* | rulesets | 4 |
| repositories_pushes (8) | pushes, ref_pushes, repository_rule_runs/suites | repositories_pushes | 2 new tables (ref_history, outbox). None of the 8 legacy tables. |
| issues_pull_requests (177 in the dump) | issues, pull_requests, comments, events, labels, milestones, reviews, commit_comments, deployments | issues_pull_requests | 21 |
| repositories_actions_checks (43 in the dump) | check_suites/runs/steps/annotations, statuses, workflow_runs, workflows, artifacts | repositories_actions_checks | 4 |
| actions-environments (16) | environments, gates, gate_approvals | none | 0 |
| hooks (3) | hooks, hook_config_attributes, hook_event_subscriptions | webhooks | 3 legacy + 3 new |
| integrations (32) + collab (8) + authentication (33) | integrations, installations, oauth_applications, oauth_accesses, public_keys, gpg_keys | credentials | 10 |
| permissions (6) | permissions, *_programmatic_access_grants | permissions | 6 |
| iam (2), iam_abilities (5) | abilities, roles, role_permissions, user_roles | iam, iam_abilities | 2 + 5 |
| usersd (23) + users (94) + collab (57) + ballast (22) | users, user_emails, teams, businesses, followers, reserved_logins | usersd | 13 |
| accounts (4) | business/team orchestrations | accounts | 4 |
| notifications (10) + entries (5) + summaries (1) + repositories_notify (24) | subscriptions, thread_*, user_settings, entries | notifications | 5 legacy + 1 new |
| billing (32), sponsors (29) | billing_*, coupons, plan_trials | none | 0 |
| packages (13), artifact-registry (5) | registry_packages, package_versions, package_files | none | 0 |
| discussions (21), projects (12), memexes (22), gists (4), pages (12) | | none | 0 |
| vulnerabilities (12), token_scanning_service (54), security enablement/analytics (14) | | none | 0 |
| stratocaster (3), search (3), spam (8), reminders (8), storage (6), assets (17), migrations (15), imports (3), pre_receive (3), oidc (3), gitbackups (15), spokes (14) | | none | 0 |

### 3.1 Schema sources

Every table an adapter queries now has a schema under `schemas/`, copied verbatim from the legacy dumps. The crate-local `branch_protections` copy is gone (its DDL matched `schemas/`), and tests use the `schemas/` files only, with no inline DDL. Added on 2026-12-06:

| Table | Schema file | Used by |
|---|---|---|
| configuration_entries | `configurations/0001_baseline.sql` | store-mysql::repos, ::accounts |
| reserved_logins, retired_namespaces | `users_ballast/0001_baseline.sql` | store-mysql::accounts (users), ::repos |
| email_roles | `usersd/0002_email_roles.sql` | store-mysql::accounts (users) |
| deployments, deployment_statuses | `issues_pull_requests/0003_deployments.sql` | store-mysql::checks |
| notification_entries | `notifications_entries/0001_baseline.sql` | store-mysql::notify |
| notification_summaries | `notifications_summaries/0001_baseline.sql` | store-mysql::notify |
| required_deployments | `repositories/0002_required_deployments.sql` | store-mysql::protection, ::protection_rows |

- `crates/core/gitvault-setup/src/mysql.rs:10-16` records that OAuth client secrets and `billing_product_uuids` have no table.

### 3.2 New tables (no legacy equivalent)

job_leases, job_attempts, reconcile_queue (`schemas/jobs`); ref_history, outbox (`schemas/repositories_pushes`); notification_processed_events; hook_deliveries, processed_events, outbox_dead_letters (`schemas/webhooks`); programmatic_access_tokens (`schemas/credentials`; legacy kept these in an external service).

## 4. Wiring into binaries

| Binary | MySQL adapters | Evidence |
|---|---|---|
| gitvault-server | With `GITVAULT_MYSQL_URL_FILE` (preferred) or `GITVAULT_MYSQL_URL`: see the table below. Without them, everything is in memory, as before. | `crates/api/gitvault-app/src/persistence.rs`, `crates/api/gitvault-server/src/startup.rs` |
| gitvault-worker | MysqlTransactional, MysqlDeadLetters, MysqlJobState, MysqlReconcileQueue, MysqlHistoryLookup, MysqlHookStore, MysqlDeliveryLog, MysqlProcessedLog, MysqlRepoStore, MysqlUserStore. The notify consumer is linked but refused by config. | `crates/api/gitvault-worker/src/main.rs`, `src/config.rs` |
| gitvault-admin | MysqlUserStore, MysqlOrgStore, MysqlTokenStore, MysqlRepoStore, plus setup's own MySQL stores | `crates/api/gitvault-admin/src/lib.rs`, `crates/core/gitvault-setup/src/mysql.rs` |
| No binary | store-mysql::checks, ::pulls; MysqlRulesetStore, MysqlAppStore, MysqlInstallationTokenStore | `grep store-mysql crates/api/*/Cargo.toml` |

### 4.1 gitvault-server, per domain

The server prints this list at startup. Every legacy keyspace is one database: each adapter's `*Pools` gets the same pool. With MySQL, mutating requests are accepted without `GITVAULT_ALLOW_EPHEMERAL_WRITES`, because every write-path domain persists. The in-memory domains are still writable, and their data is lost on exit. `GITVAULT_MIGRATE_ON_START=true` applies pending migrations at startup; it is accepted only with `GITVAULT_ENV=development` or `test`. The dev seed runs only on a database with no `users` row, and never rewrites an existing token file.

| Domain | Backend with MySQL | Selection type |
|---|---|---|
| repositories | `repos::MysqlRepoStore` (default branch from the bare repo's `HEAD`) | `gitvault_api::stores::AnyRepos` |
| accounts (users, organizations, emails) | `repos::MysqlAccounts`, `accounts::MysqlUserStore`, `accounts::MysqlOrgStore` | `AnyAccounts`, `AnyOrgs`, `Stores::users` |
| abilities | `accounts::MysqlAbilityStore` (org base permission is the organization's `default_repository_permission` entry: `read` deletes it, `none`/`write`/`admin` are stored) | `AnyAbilities` |
| repository settings (discussions, merge settings) | `repos::MysqlRepoSettings` over `configuration_entries` with legacy's keys and values (module docs list them); `use_squash_pr_title_as_default` is derived from a `PR_TITLE` squash title, as legacy serializes it | `gitvault_api::stores::AnyRepoSettings` |
| tokens | `credentials::MysqlTokenStore` | `AnyTokens` |
| sign-in (passwords, sessions, two-factor, passkeys, counters) | `signin::MysqlSignInStore` (`schemas/signin`); password resets revoke tokens through `MysqlTokenStore::revoke_all_for_actor` | `gitvault_app::stores::AnySignInStore` |
| ref history and outbox | `MysqlTransactional` | `AnyTx` |
| reconcile queue | `jobs::MysqlReconcileQueue` | `AnyReconcile` |
| issues, labels, milestones | `issues::MysqlIssueStore` | `gitvault_app::stores::AnyIssues` |
| comments, reactions, events | `issues::MysqlTimelineStore` | `AnyComments`, `AnyReactions`, `AnyEvents` |
| classic branch protections | `protection_rows::MysqlProtectionRows` | `AnyProtections` |
| rulesets (repository and organization) | `repos::MysqlRulesetRows` | `AnyRulesets` |
| pull requests, reviews, review requests | `pulls::MysqlPullStore` (with `pulls::queries`) | `AnyPulls` |
| review comments (threads, comments, reactions) | `review_comments::MysqlCommentStore` | `AnyReviewComments` |
| webhooks (hooks, delivery queue, delivery log) | `webhooks::MysqlHookStore` (config encrypted with the `GITVAULT_SECRETS_KEYRING` codec, `Persistence::with_codec`), `webhooks::MysqlDeliveryQueue`, `webhooks::MysqlDeliveryLog` | `mount::repo::webhooks::{AppHookStore, AppQueue, AppLog}` |
| releases, latest release, release assets | `releases::MysqlReleaseStore` (`releases`, `repository_latest_releases`), `releases::MysqlAssetStore` (`release_assets`); asset content in `LocalFsBlobStore` under `GITVAULT_LFS_ROOT` (in memory without it) | `gitvault_api::stores::AnyReleases`, `mount::repo::release_assets::{AppAssets, AppBlobs}` |
| commit comments and reactions | `commit_comments::MysqlCommitCommentStore` | `gitvault_app::stores::AnyCommitComments` |
| statuses, check suites and runs, deployments | `checks::MysqlStatusStore`, `MysqlCheckStore`, `MysqlDeploymentStore` | `gitvault_app::mount::repo::checks::{AppStatuses, AppChecks, AppDeployments}` |
| notifications (subscriptions, watching, inbox entries) | `notify::MysqlNotifyStore` | `gitvault_app::mount::collab::notify::{AppSubscriptions, AppEntries}` |
| SSO (SAML providers, identities and attributes, groups, credential authorizations, SSO sessions) | `sso::MysqlSsoStore` over the legacy SAML tables (`schemas/sso/0002_saml_identities.sql`); provider secrets and `hashed_token` are not modelled (module docs) | `gitvault_app::stores::AnySso` |
| repository admin (deploy keys, stars, topics, autolinks, invitations) | `repo_admin::{MysqlDeployKeys, MysqlStars, MysqlTopics, MysqlAutolinks, MysqlInvitations}` (`schemas/repo_admin`, `repository_invitations`) | `gitvault_app::stores::{AnyDeployKeys, AnyStars, AnyTopics, AnyAutolinks, AnyInvitations}` |
| Git LFS object metadata and locks | `lfs::MysqlLfs` (`media_blobs`; `lfs_locks` is new, legacy keeps locks outside MySQL) | `gitvault_app::stores::{AnyLfsObjects, AnyLfsLocks}` |
| Pages (sites, builds, deployment records, build queue, deployment statuses) | `pages::{MysqlPagesStore, MysqlBuildQueue, MysqlDeploymentStatuses}` (`schemas/pages`; the queue and status tables are new, legacy keeps them in its builder and deployer services) | `gitvault_app::stores::{AnyPagesStore, AnyBuildQueue, AnyDeploymentStatuses}` |
| apps, gists, transfers, and every other domain | in memory (EPHEMERAL) | none yet |

The collab outbox (`gitvault_app::mount::collab::outbox`) stays in process. On MySQL, the ref-update envelopes are the worker's to relay, so the in-process relay sees none of them, and push activity events and search updates from pushes are not produced by the server alone. The repository settings store (`has_discussions`, merge settings) is still in memory. The issues search index is in memory too; on MySQL the server rebuilds it from the stored issues and pull requests at startup (`Full::reindex_search`). On MySQL the API queues pings, test pushes and redeliveries on `hook_delivery_jobs`, which `gitvault-worker` (or the in-process worker, `GITVAULT_IN_PROCESS_DELIVERY`) sends and records in `hook_deliveries`; the delivery endpoints read that log (cursors are `c<offset>`), and a hook's `last_response` is its latest attempt (`Hook::StatusLoader`). The in-process consumer keeps its processed outbox ids in memory. Review threads store the merge base they were placed on (`original_base_commit_id`) and fill `original_positioning`/`latest_positioning` as legacy does at creation; review comment reactions are in `pull_request_review_comment_reactions` (schemas/issues_pull_requests/0004). Mutating requests run in their own task (`gitvault_app::completion`), so a client that disconnects does not cancel a write halfway.

Rulesets are written as legacy writes them: an organization source as `source_type = 'User'` (the polymorphic base class; `Organization` is read and matched too), conditions with `condition_type = 'fnmatch'`, bypass actor `type` `*BypassActor` with NULL actor columns for `OrganizationAdmin` and `DeployKey`. The rule engine reads the records through `RulesetRecord::to_core` on both backends, so push and merge enforcement match the API's view; `repos::MysqlRulesetStore` (the legacy-faithful reader, with business rulesets and role names from `roles`) is not used by the server. One mismatch remains in the API layer: it treats `RepositoryRole` bypass ids 2, 4 and 5 as maintain, write and admin (the dotcom role ids), while `gitvault-admin setup` numbers the system roles in `system_roles.yml` order. MySQL's JSON type does not keep object key order, so rule parameters read back with sorted keys.

Pull requests on MySQL: the store writes the `merged` issue event in the merge transaction, so the recorder does not add a second one. Review and review request ids are reserved as placeholder rows (`pull_request_id = 0`) that the save claims; an unused reservation stays as an orphan row that no read returns. `created_at`, `updated_at` and `merged_at` are `pull_requests` columns; `closed_at` and the lock come from the backing issue.

Apps in classic protections are a deliberate deviation. Legacy stores an app's installation (`IntegrationInstallation` allowances, and for push restrictions a `permissions` row on `ProtectedBranch/contents`), while the API model carries the app id. `protection_rows` stores apps as `actor_type = 'Integration'` rows holding the app id, in the same tables. The push rule engine reads `User` rows only, so these rows grant nothing at push time.

## 5. MySQL integration tests

Run on 2026-12-06 against MySQL 8, with `--ignored --test-threads=1`:

| Suite | Ignored tests | Result |
|---|---|---|
| gitvault-store-mysql `tests/outbox.rs` | 2 | pass |
| `tests/protection.rs` (core reader and `protection_rows`) | 3 | pass |
| `tests/accounts.rs` | 5 | pass |
| `tests/accounts_users.rs` | 5 | pass |
| `tests/checks.rs` | 5 | pass |
| `tests/credentials.rs` | 5 | pass |
| `tests/issues.rs` | 3 | pass |
| `tests/jobs.rs` | 7 | pass |
| `tests/notify.rs` | 6 | pass |
| `tests/pulls.rs` | 3 | pass |
| `tests/repos.rs` | 2 | pass |
| `tests/webhooks.rs` | 4 | pass |
| gitvault-app `tests/mysql_e2e.rs` (writes through the HTTP API, then a rebuild from fresh state reads them back) | 1 | pass |
| gitvault-setup `tests/mysql_integration.rs` (migrate and setup twice, idempotent) | 1 | pass |

- Bugs these runs found, all fixed:
  - `map_error` matched MySQL error numbers against the SQLSTATE, so `Conflict` and `Deadlock` were never produced.
  - `create_user` returned no timestamps.
  - Two `INSERT ... SELECT ... ON DUPLICATE KEY UPDATE` statements in pulls had ambiguous column names.
  - `CLIENT_FOUND_ROWS` (set by sqlx) made a no-op upsert count as one affected row. This broke `MysqlProcessedLog::claim` and hid review-id conflicts in `save_review`.
  - `MysqlRepoStore::insert` did not create the `repository_sequences` row, so issues could not be created in a new repository.
  - One test inserted a `users` row without `display_login`, which legacy declares NOT NULL.
- The fixture (`tests/common`) caches the schema: when the schema files are unchanged, it empties tables instead of recreating them, because DDL is slow on loaded hosts.
- Every ignore marker gives a reason.
- Recommendation: add a CI job with a MySQL 8 service container.

## 6. What is needed

1. Done: schemas for the tables queried without one (3.1); the crate-local branch_protections copy is removed.
2. Done for repos, accounts, abilities, tokens, protections, issues, timeline, `MysqlTransactional` and `MysqlReconcileQueue` (4.1). Rulesets (`AnyRulesets`), pull requests (`AnyPulls`) and review comments (`AnyReviewComments`) are wired too. Still to wire: checks, apps. Each needs a MySQL implementation of its API-side port (the app registry), and the collab outbox needs a MySQL append path.
3. Write adapters and schemas for the in-memory-only domains. Suggested order: releases, gists, repo-admin (stars, topics, deploy keys, invitations, transfers), commit comments, actions (workflow_runs/workflows/check_steps), environments, deployments, discussions, projects, packages, pages, security, billing.
4. Run the ignored integration suites in CI.
