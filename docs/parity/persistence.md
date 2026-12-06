# Persistence parity: legacy MySQL vs Rust

Inventory produced on 2026-12-06 against `main` at `fa730cb`, by reading `/work/decoded/db/*-structure.sql`, `/work/decoded/db/schema-domains.yml`, `/work/rust/schemas/*`, `crates/adapters/gitvault-store-mysql` and the binaries. See `docs/parity/schema.md` for the per-table baseline notes; this page is the coverage view.

## 1. Summary

- **Layout:** every MySQL adapter lives in one crate, `crates/adapters/gitvault-store-mysql`, with one module per domain (`src/accounts/`, `checks/`, `credentials/`, `issues/`, `jobs/`, `notify/`, `pulls/`, `repos/`, `webhooks/`), each behind a default-on cargo feature. The crate root holds `map_error`, `MysqlTransactional` and `MysqlProtectionStore`. Integration tests are in the crate's `tests/`, one file per domain. (Until 2026-12-06 these were ten crates, `gitvault-store-mysql-<domain>`.)

- **Legacy:** about 1,400 `CREATE TABLE` statements in 39 `db/*-structure.sql` dumps. The largest dumps are `structure.sql` (251), `collab` (207), `issues-pull-requests` (177, of which 89 are Vitess `_id_seq`/`_idx` tables), `vt` (122) and `repositories` (79). `db/schema-domains.yml` maps about 1,206 tables to 91 schema domains.
- **Rust:** 103 tables in 14 directories under `schemas/*/NNNN_*.sql`, plus a crate-local copy for branch protections (section 3.1).
  - 93 tables are copied from the legacy dumps. Their column names match legacy: none dropped, added or renamed. Only column names were compared. The SQL headers say types, indexes and collations are kept verbatim.
  - 10 tables are new (section 3.2).
- **Wiring:**
  - `gitvault-server` uses no MySQL at all.
  - `gitvault-worker` uses MySQL for webhooks, the jobs/outbox relay and reconcile.
  - `gitvault-admin` uses MySQL for accounts, credentials, repositories and setup.
- **Tests:** every MySQL integration test is `#[ignore]`d and needs `GITVAULT_TEST_MYSQL_URL`. There is no CI config in the repo, and the README says these tests have not been run yet.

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
| gitvault-commit-comments | CommitCommentStore, CommitCommentReactionStore | none | none | **yes** |
| gitvault-discussions | DiscussionStore, NumberSequence | none | none (legacy: 21 tables) | **yes** |
| gitvault-gists | GistStore, GistOwnerIndex, GistRefs, GistGit, ... | none | none (legacy `gists`, `gist_comments`, `starred_gists`, `gist_comment_edits`) | **yes** |
| gitvault-packages | PackageStore, BlobStore, ... | none | none (legacy: 13 tables) | **yes** |
| gitvault-pages | PagesStore, CertificateStore, ... | none | none (legacy `pages-structure.sql`: 12 tables) | **yes** |
| gitvault-projects | ProjectStore, Membership | none | none (legacy: projects 12 tables, memexes 22) | **yes** |
| gitvault-repo-admin | StarStore, TopicStore, DeployKeyStore, AutolinkStore, InvitationStore, ... | none | `repository_invitations` and `repository_transfers` exist in `schemas/repositories`, but nothing reads them | **yes** |
| gitvault-review-comments | CommentStore, DiffSource | none for this port (only `MysqlPullStore` touches review tables) | issues_pull_requests | **yes** |
| gitvault-search | SearchBackend, Directory, RepoAccess | none | none (legacy uses Elasticsearch) | **yes** |
| gitvault-security | AdvisoryDatabase, CodeScanningEngine, SecretDetector | none | none | **yes** |
| gitvault-wikis | WikiStore, WikiReader, WikiObjectWriter | none | `repository_wikis` exists in the schema, but has no adapter | **yes** |
| releases (`gitvault-api/src/releases`) | API-local store | none | none (legacy `releases` table) | **yes** |

**Count:** 28 domain crates.
- With at least one MySQL adapter: repos, users, orgs, authz, auth, apps, issues, timeline, pulls, checks, notify and webhooks, plus core/jobs.
- In-memory only (16): actions, activity, audit, billing, billing-usage, commit-comments, discussions, gists, packages, pages, projects, repo-admin, review-comments, search, security and wikis.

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

### 3.1 Duplicate or divergent schema sources

- `crates/adapters/gitvault-store-mysql/schemas/branch_protections/0001_protected_branches.sql` defines protected_branches, branch_actor_allowances, required_status_checks, review_dismissal_allowances and required_deployments. `0002_abilities.sql` there defines abilities.
  - Four of those tables, and abilities, are also defined under `schemas/`.
  - **`required_deployments` exists only in the crate-local copy.**
  - Fix: delete the crate-local copy and point the tests at `schemas/`.
- Tables that adapters query but no `schemas/` directory defines (their DDL is pasted inline in tests):

| Table | Used by | Inline DDL |
|---|---|---|
| configuration_entries, retired_namespaces | store-mysql::repos | store-mysql::accounts / store-mysql::repos tests |
| email_roles, reserved_logins | store-mysql::accounts/src/user.rs | tests/users_integration.rs |
| deployments, deployment_statuses | store-mysql::checks/src/deployment.rs | tests/integration.rs |
| notification_entries, notification_summaries | store-mysql::notify | tests/integration.rs |

- `crates/core/gitvault-setup/src/mysql.rs:10-16` records that OAuth client secrets and `billing_product_uuids` have no table.

### 3.2 New tables (no legacy equivalent)

job_leases, job_attempts, reconcile_queue (`schemas/jobs`); ref_history, outbox (`schemas/repositories_pushes`); notification_processed_events; hook_deliveries, processed_events, outbox_dead_letters (`schemas/webhooks`); programmatic_access_tokens (`schemas/credentials`; legacy kept these in an external service).

## 4. Wiring into binaries

| Binary | MySQL adapters | Evidence |
|---|---|---|
| gitvault-server | None. It refuses to start when `GITVAULT_MYSQL_URL` is set, and its Cargo.toml has no store-mysql dependency. | `crates/api/gitvault-server/src/config.rs:93-96` |
| gitvault-worker | MysqlTransactional, MysqlDeadLetters, MysqlJobState, MysqlReconcileQueue, MysqlHistoryLookup, MysqlHookStore, MysqlDeliveryLog, MysqlProcessedLog, MysqlRepoStore, MysqlUserStore. The notify consumer is linked but refused by config. | `crates/api/gitvault-worker/src/main.rs`, `src/config.rs` |
| gitvault-admin | MysqlUserStore, MysqlOrgStore, MysqlTokenStore, MysqlRepoStore, plus setup's own MySQL stores | `crates/api/gitvault-admin/src/lib.rs`, `crates/core/gitvault-setup/src/mysql.rs` |
| No binary | store-mysql::checks, -issues, -pulls; MysqlProtectionStore, MysqlRulesetStore, MysqlAbilityStore, MysqlAppStore, MysqlInstallationTokenStore, MysqlTimelineStore | `grep store-mysql crates/api/*/Cargo.toml` |

## 5. MySQL integration tests

| Crate | Tests | `#[ignore]`d |
|---|---|---|
| gitvault-store-mysql | 14 | 4 |
| -accounts | 31 | 10 |
| -checks | 25 | 5 |
| -credentials | 24 | 5 |
| -issues | 24 | 3 |
| -jobs | 7 | 7 |
| -notify | 17 | 6 |
| -pulls | 13 | 3 |
| -repos | 22 | 2 |
| -webhooks | 16 | 4 |

- Every test that needs a database is ignored; the rest are unit tests.
- 34 of the ignore markers are a bare `#[ignore]` with no reason; make them all `#[ignore = "needs MySQL 8 ..."]`.
- To run them: set `GITVAULT_TEST_MYSQL_URL` to a disposable MySQL 8 database and run `cargo test -- --ignored`.
- Recommendation: add a CI job with a MySQL 8 service container, so these tests actually run.

## 6. What is needed

1. Add schemas for the tables queried without one (3.1), and remove the crate-local branch_protections copy.
2. Wire into `gitvault-server` the MySQL adapters that already exist: repos, accounts, abilities, tokens, apps, protections, rulesets, issues, timeline, pulls, checks, webhooks. Also `MysqlTransactional` and `MysqlReconcileQueue` in place of `MemDb`/`MemReconcile`.
3. Write adapters and schemas for the in-memory-only domains. Suggested order: releases, gists, repo-admin (stars, topics, deploy keys, invitations, transfers), commit comments, review comments, actions (workflow_runs/workflows/check_steps), environments, deployments, discussions, projects, packages, pages, security, billing.
4. Run the ignored integration suites in CI.
