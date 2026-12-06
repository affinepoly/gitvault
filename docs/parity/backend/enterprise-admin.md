# Enterprise administration, stafftools and site admin

Scope: site-admin/staff tooling (stafftools, devtools, biztools), the enterprise-admin REST and operational surfaces (`/admin/*`, `/enterprise/*`), enterprise (business) account management and its jobs, the `ghe-*` operator scripts, and first-run setup. Copilot, Codespaces, Models and Spark stafftools screens are out of scope.

## 1. Legacy

### 1.1 Staff web tools (Rails controllers)

| Location | Count | Role |
|---|---|---|
| `app/controllers/stafftools/` | 241 entries (722 `.rb` files recursively), plus `app/controllers/stafftools_controller.rb` | Site-admin console: users (suspend/unsuspend `suspended_users_controller.rb`, `site_admin_and_employee_status_controller.rb`, passwords, 2FA, sessions, emails, gpg keys, reserved/retired logins), orgs and businesses (`businesses_controller.rb`, `business_limits_controller.rb`, `organization_limits_controller.rb`), repositories (`repositories/`, reflogs, mirrors, networks, protected branches, rules, redirects, storage, large files/LFS), hooks (`hooks_controller.rb`), search (`search_indexes_controller.rb`, `search_controller.rb`), spam/abuse, DMCA/legal, billing (`billing/`, plan subscriptions, receipts, refunds, Stripe/Zuora webhooks, Apple/Google store notifications), staff notes, LDAP, audit log teaser, feature enrollments, reports. 37 entries are `copilot*`, `codespaces*`, `models_*`, `spark`, `anthropic_*` (out of scope). |
| `app/controllers/biztools/` (+ `biztools_controller.rb`) | 23 files | Business/marketplace operations (e.g. `marketplace_listings_controller.rb`). |
| `app/controllers/devtools/` (+ `devtools_controller.rb`) | 13 files | Developer/feature-flag tooling. |

These render HTML (legacy web frontend, which the rewrite does not reuse) but carry backend operations that must remain reachable somewhere (CLI, API or a new admin UI).

### 1.2 Enterprise-admin REST (`app/api/admin/`, `app/api/enterprise/`)

Route counts by file (grep of `get/post/put/patch/delete` lines):

- `app/api/admin/`: `users_manager.rb` 6 (create user, impersonation OAuth token create/delete, rename, delete), `orgs_manager.rb` 3 (create org, rename), `keys.rb` 2, `tokens.rb` 2, `ldap.rb` 4 (LDAP mapping + sync for users/teams), `pre_receive_hooks.rb` 6, `pre_receive_environments.rb` 8, `webhooks.rb` 5 (global webhooks incl. ping), `elm_migration_state.rb` 1. Total 37.
- `app/api/enterprise/`: `stats.rb` 11 (`/enterprise/stats/{all,repos,hooks,pages,orgs,users,pulls,issues,milestones,gists,comments}`), `settings.rb` 7 (environment, action_mailer, smtp, license, auth, ldap, cas), `migrations.rb` 19, `live_migrations.rb` 9, `avatars.rb` 7 (internal), `contractors.rb` 4 (experimental), `announcement.rb` 3, `actions.rb` 1, `tokens.rb` 1. Total 62.
- Enterprise-account REST (`app/api/enterprise_*.rb`, 34 files: SCIM users/groups, teams, roles, runners, licensing, license sync, token inventory, code security, etc.) is REST surface owned by its domains; listed here only because stafftools/enterprise admin depend on it.

### 1.3 Enterprise accounts (businesses)

- `packages/admin` (155 `.rb`): `app/models/business.rb` (5,273 lines), business orchestrations (`add_owners_business_orchestration.rb`, `add_organizations_...`, `convert_trial_...`, ...), invitations, user accounts, audit log streaming sink configs (S3, Splunk, Datadog, Azure, GCS, HEC; see audit-log.md), compliance reports. 14 jobs in `packages/admin/app/jobs/` (`business_orchestration_job.rb`, `business_orchestration_sweeper_job.rb`, `business_user_accounts_synchronize_job.rb`, `clean_up_old_business_member_invitations_job.rb`, `remove_unaffiliated_member_from_business_job.rb`, ...).
- `packages/enterprise` (23), `enterprise_teams` (14, 5 jobs), `business_settings` (11), `enterprise_navigation` (20).
- `lib/ghec_admin*`, `lib/actions_runner_admin*`, `lib/ghes_parallel_migrator.rb`.

### 1.4 Operator scripts and setup

- `script/ghe-*`: 25 scripts (`ghe-user-promote/demote/suspend/unsuspend`, `ghe-org-admin-promote`, `ghe-org-membership-update`, `ghe-webhook-manage`, `ghe-hook-env-create/update/cleanup`, `ghe-announce`, `ghe-maintenance-banner`, `ghe-license-usage`, `ghe-es-index-status`, `ghe-user-csv`, `ghe-saml-mapping-csv`, `ghe-scim-identities-csv`, `ghe-reset-gh-connect*`, ...).
- `config/enterprise/` (database, memcached, redis, secrets YAML for the enterprise appliance).
- First run: `script/setup`, `lib/tasks/setup.rake`, `db/seeds.rb` (as cited by the Rust port, crates/core/gitvault-setup/src/lib.rs:1-2).

### 1.5 Authorization

`site_admin` OAuth scope with `devtools`/`biztools` children (ported in crates/domain/gitvault-auth/src/scopes.rs:86-88); user `site_admin`/`employee` flags gate stafftools.

## 2. Rust

### 2.1 `crates/api/gitvault-admin` (622 lines incl. tests)

An admin CLI only (Cargo description: "first-run setup, schema migrations, admin creation, development seed"). Commands (src/lib.rs:1-8, `USAGE`): `setup [--reset] [--dev]`, `migrate`, `create-admin <login> <email>`. Config from env (src/config.rs:1-22: `GITVAULT_ENV`, `GITVAULT_DEPLOYMENT_MODE`, `GITVAULT_GIT_ROOT`, `GITVAULT_SCHEMAS_DIR`, `GITVAULT_MYSQL_URL[_FILE]`, `GITVAULT_INITIAL_ADMINS`, `GITVAULT_STAFF_USER`, Gist app settings); secrets via files, redacted in `Debug`. Uses MySQL adapters (`gitvault-store-mysql::accounts`, `-credentials`, `-repos`) when a URL is given, in-memory otherwise (refused in staging/production).

### 2.2 `crates/core/gitvault-setup` (~2.9k lines non-test)

Idempotent bootstrap (src/lib.rs:1-17): migrations, storage root, system accounts (ghost, staff actor, initial admins), built-in OAuth apps, preset/system roles (`system_roles.rs`, 641 lines), billing product ids, dev seed. Has MySQL adapters (`mysql.rs`).

### 2.3 Domain pieces usable by admin features

- `gitvault-users`: `User::is_suspendable` / `suspend` / `unsuspend` (src/user.rs:106-125) and `UsersService::suspend/unsuspend` (src/service.rs:91-98). Comment at user.rs:110-112: side effects (session revocation, billing, notifications) not ported.
- `gitvault-orgs`: `Business` model and roles (src/business.rs, 162 lines, from `business.rb`).
- `gitvault-auth`: `site_admin`, `devtools`, `biztools` scopes.
- `gitvault-webhooks`: `Business` hook target kind (src/events.rs:18), but no global (`/admin/hooks`) webhook management.
- `gitvault-core`: pre-receive hook execution port (`PreReceiveHooks`, src/service.rs:83; script adapter in `gitvault-git`), but no pre-receive hook / environment management.
- `gitvault-api-audit`: `/enterprises/{id}/audit-log` (src/lib.rs:105). `gitvault-api-billing`: enterprise billing usage.

### 2.4 Absent

- No `/admin/*` or `/enterprise/*` endpoints (grep for those route prefixes finds only the enterprise audit-log and billing routes above and rewrite rules in `gitvault-api/src/rewrite/rules.rs`).
- No suspend/unsuspend, promote/demote, rename, impersonation token, global webhooks, pre-receive hook/environment CRUD, LDAP sync, stats, announcement, license, migrations APIs or CLI commands.
- No business orchestrations or enterprise jobs; no SCIM.
- No stafftools-equivalent admin surface (by design the legacy UI is not reused; nothing replaces it yet).
- `create-admin` sets `site_admin` (tests/cli_memory.rs:69) but no other site-admin operation exists.

## 3. What is needed

1. Decide the admin surface: extend `gitvault-admin` CLI (closest to `ghe-*` scripts) and/or port `/admin/*` REST. The REST set is small and well-defined (37 routes in `app/api/admin/`), so porting it is likely the cheaper parity target.
2. User administration: suspend/unsuspend with legacy side effects (revoke sessions and tokens, notifications, audit entries, `suspension_dependency.rb` rules), promote/demote site admin, rename (with redirects), delete (ghost reassignment), impersonation tokens with audit trail.
3. Org administration: create org, rename, `ghe-org-admin-promote`.
4. Global (business/instance) webhooks: CRUD + ping, sharing the delivery pipeline (webhook-delivery.md).
5. Pre-receive hooks: models for hooks/environments/targets, CRUD API, environment download/unpack, and wiring into `ScriptHooks` so configured hooks are what `PreReceiveHooks` runs (git-transports.md).
6. Enterprise stats (`/enterprise/stats/*`): count queries over MySQL stores.
7. Settings/license/announcement endpoints for enterprise deployments; maintenance mode banner.
8. Business orchestrations and member sync jobs if enterprise accounts are in scope (requires the job runtime and org stores).
9. Staff-only authorization path in `gitvault-authz` (site admin overrides, staff access requests for private repo access) used by any admin endpoint, with audit logging of every staff action.

## 4. Dependencies

- MySQL users/org stores and server wiring (README "Not yet built").
- audit-log.md (every admin action audited), webhook-delivery.md, git-transports.md (pre-receive), jobs.md (orchestration jobs), configuration.md (deployment mode `dotcom`/`enterprise` already exists in gitvault-setup), billing.md (stafftools billing).
