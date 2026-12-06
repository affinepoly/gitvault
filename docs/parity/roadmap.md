# Roadmap: recommended order of work

This order comes from the findings in `review-findings.md`, the gap inventories under `rest/`, `backend/` and `frontend/`, and `persistence.md`. Sizes are rough:

- S: up to 3 days
- M: 1 to 2 weeks
- L: 3 to 6 weeks
- XL: more than 6 weeks

All sizes assume one engineer who knows the codebase.

## Phase 0: stop the bleeding (before anyone runs the server outside a laptop)

| # | Work | Why | Depends on | Size |
|---|---|---|---|---|
| 0.1 | Route repos authorization through `CredentialAuthorizer`. Add `DeleteRepo`/`CreateRepo` actions with the legacy scopes (`delete_repo`, `repo`/`public_repo`) and fine-grained permissions. Test with scope-less, `public_repo` and fine-grained-subset tokens. | review-findings 1.1 (critical, mounted) | none | S |
| 0.2 | A read-only switch on `gitvault-server`, on by default, that refuses mutating verbs until persistent stores are wired. Alternatively, refuse to bind a non-loopback address with in-memory stores. | review-findings section 2 | none | S |
| 0.3 | Make `POST /user/repos` fail closed (501) until it can create the bare repository, or have it create one through `gitvault-setup`. | Created repositories have no git dir | none | S |
| 0.4 | Merge the two dev seeds into one (`gitvault-setup::dev`) and fix the stale comments. | review-findings section 5 | none | S |

## Phase 1: authorization foundation (blocks mounting any other crate)

| # | Work | Why | Depends on | Size |
|---|---|---|---|---|
| 1.1 | Generate the action catalogue from `config/access_control/programmatic_access.yaml` plus the classic-scope roles in `roles.rb`: one action per `access_definition`, each with its fine-grained permission set, `allows_public_read`, and classic scope. Replace the 5-action enum. Then remap the roughly 150 `Action::{ReadRefs,WriteRef,AdminRepo}` call sites in the endpoint crates. | review-findings 1.2: today statuses, checks, issues and deployments accept `contents: write`, and apps can never administer | 0.1 | L |
| 1.2 | Real role resolution (triage and maintain) through `effective_permission` intersected with the credential, replacing the three-level `repo_role` default. | Triage and maintain collapse today | 1.1 | M |
| 1.3 | Request constraints in `CredentialAuthorizer`: OAuth app access policy, IP allowlist, SAML SSO. Fail closed. | review-findings 1.3 | 1.1, org data in MySQL (2.1) | M |
| 1.4 | User-to-server tokens get an installation-backed grant instead of classic scopes. | review-findings 1.4 | 1.1 | S |
| 1.5 | Error-model unification: one `ApiError` with a per-route operation `documentation_url`, and one `deliver_authorization_error!`. | parity mismatch 1 and the duplication table | none | M |

## Phase 2: persistence and assembly (makes the server real)

| # | Work | Why | Depends on | Size |
|---|---|---|---|---|
| 2.1 | Wire the MySQL adapters that already exist into `gitvault-server`: repos, accounts, abilities, tokens, apps, protections, rulesets. Replace `MemDb`/`MemReconcile` with `MysqlTransactional`/`MysqlReconcileQueue`. | `persistence.md` section 4: the server uses no MySQL | 0.2 | M |
| 2.2 | CI with a MySQL 8 service that runs the 49+ ignored integration tests. Give every bare `#[ignore]` a reason. | The suites have never run | none | S |
| 2.3 | Add schemas for the tables that are queried but have none: `configuration_entries`, `retired_namespaces`, `email_roles`, `reserved_logins`, `deployments`, `deployment_statuses`, `notification_entries`/`_summaries`. Remove the crate-local branch protection DDL and move `required_deployments` into `schemas/`. | `persistence.md` 3.1 | none | S |
| 2.4 | An assembly crate (or `app_with` from the server) that mounts endpoint crates one by one, each behind a feature flag. Mount only after 1.1 lands for that crate. Order: issues/timeline/labels/milestones, pulls/reviews, checks/statuses, contents writes, webhooks, protection/rulesets, apps, accounts. | `rest/`: 486 ported routes are unmounted | 1.1, 2.1 | M (then S per crate) |
| 2.5 | An Active Record encryption-compatible codec for `hook_config_attributes`, so the worker can read legacy hooks. | review-findings 1.6: today every legacy hook fails to decode | none | M |
| 2.6 | Extend the route parity test to every crate, add a coverage report in both directions with a checked-in shrinking allow-list, and use distinctive splat sample values. | review-findings section 4 | none | S |

## Phase 3: close functional gaps in the core developer flow

| # | Work | Depends on | Size |
|---|---|---|---|
| 3.1 | Git transports: mount `gitvault-git-http`. Add SSH (`backend/git-transports.md`) and LFS. | 2.1 | L |
| 3.2 | TLS webhook delivery (`PlainHttpSender` refuses https today), plus the notifications consumer's Directory/Outgoing adapters and email delivery (`backend/email.md`, `backend/notifications-delivery.md`). | 2.1 | M |
| 3.3 | Missing repository REST: `GET /user/repos`, contributors, languages, tags, teams, release assets, generate-notes, template generate, collaborators list and remove, `commits/*/pulls` and `branches-where-head` (stubbed as 404 today). | 2.4 | M |
| 3.4 | Users/orgs/teams REST: `PATCH /user`, org CRUD, memberships, team members, invitations, followers, blocking, keys. About 223 routes. | 1.1, 2.1 | L |
| 3.5 | Persistence for the in-memory-only domains, in this order: releases, gists, repo-admin (stars, topics, deploy keys, invitations, transfers), commit comments, review comments, deployments, discussions, projects, packages, pages. | 2.1 | L (S to M each) |
| 3.6 | The parity mismatches from `review-findings.md` section 3: checks suite-before-validation, `temp_clone_token`, gist body validation, sha length, contents base64 order, `issue` param, webhook config order. | none | S each |

## Phase 4: breadth

| # | Work | Size |
|---|---|---|
| 4.1 | Actions: workflow runs and jobs persistence, runners, runner groups, permissions, policies, caches, artifacts. 333 routes missing, plus the orchestration backend (`backend/jobs.md`). | XL |
| 4.2 | Security: code scanning, secret scanning, Dependabot, advisories, attestations, code-security configurations. 142 routes missing, plus their scanning backends. | XL |
| 4.3 | Search indexing (`backend/search-indexing.md`) and the remaining search endpoints. | L |
| 4.4 | GraphQL (`backend/graphql.md`), if it is in scope. | XL |
| 4.5 | Billing (30 routes), then enterprise, admin and SCIM (288 routes, `backend/enterprise-admin.md`). | XL |
| 4.6 | Frontend: after the backend endpoints a page needs are mounted, port pages area by area in the order of `frontend/README.md`: repository code view, then issues, pulls, notifications and settings. | XL |

## Dependency sketch

```
0.1 ─┬─> 1.1 ─┬─> 1.2
     │        ├─> 1.4
     │        └─> 2.4 ──> 3.3, 3.4, 4.x
0.2 ──> 2.1 ──┬─> 1.3
              ├─> 3.1, 3.2, 3.5
2.2, 2.3, 2.5, 2.6, 1.5, 3.6: independent; start any time
```
