# Parity inventory: what the Rust rewrite has, and what it still needs from legacy

This inventory was produced on 2026-12-06 against `main` at `fa730cb`. It compares the legacy backend (`/work/decoded`, the source of truth) and the legacy frontend (`/work/frontend`) with the rewrite (`/work/rust`). Copilot/AI, Codespaces and Spark are out of scope and are only counted.

It complements the existing notes in this directory: `git-refs.md`, `branch-protection.md` and `schema.md`.

## Documents

| Document | Contents |
|---|---|
| [review-findings.md](review-findings.md) | Part A review of committed code: security invariants, what the server actually exposes, 24-endpoint parity spot checks, test quality, duplication. Each finding has a severity, file:line evidence on both sides, and a fix. |
| [backend/README.md](backend/README.md) | Non-REST backend, 14 topics: jobs, GraphQL, git transports, email, search indexing, webhook delivery, billing, enterprise admin, rate limiting, caching, feature flags, configuration, notifications delivery, audit log. |
| [frontend/README.md](frontend/README.md) | Legacy frontend packages (909) by area vs `web/src`, with what each missing page needs and whether the backend serves it. 21 area docs. |
| [persistence.md](persistence.md) | Legacy tables by domain vs `schemas/` and the MySQL adapters, plus which adapters each binary wires. |
| [roadmap.md](roadmap.md) | Recommended order of work, with dependencies and rough sizes. |
| `rest/` | **Not included in this drop** (see "REST inventory" below). The counts are in this README; the per-route table can be regenerated. |

## How it was produced

- **Legacy REST routes:**
  - The source is `tools/legacy-routes/legacy_routes.tsv` (2,244 verb+path rows from `app/api/**/*.rb`).
  - An independent extractor reproduced it row for row, including the 12 rows from the 8 `%r{}` definitions and the subdirectories.
  - Not in the fixture: the 221 Twirp services mounted by `app/api/internal/twirp.rb:77+`.
- **Rust routes:** every `.route(...)` in `crates/*/*/src`, mounted or not. Catch-all dispatchers were expanded by hand: protection `branch_catch_all`, checks `commit_suffix`, and the commit-comments splat. Public paths come from inverting `crates/api/gitvault-api/src/rewrite/rules.rs`.
- **Matching:** parameter syntax was normalised (`:x`, `(\d+)` and `{x}` become one form; `*`, `(.+)` and `{*x}` another), and optional segments were expanded into variants.
- **Mounted:** a route counts as mounted when `gitvault-server` serves it. The server calls `gitvault_api::app::app` (`crates/api/gitvault-server/src/main.rs:90`), which passes an empty `extra` router (`crates/api/gitvault-api/src/app.rs:451-455`), and nothing calls `app_with`. So only routes inside the `gitvault-api` crate are served.
- **Backend, frontend and persistence docs:** produced by reading code (grep and read), with counts from `find`/`grep`. Claims that were inferred and not checked end to end are marked "likely".
- **Tests:** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` were run (results in `review-findings.md` section 4).

### Regenerating the counts

```sh
# legacy route fixture
python3 tools/legacy-routes/extract.py > /tmp/legacy_routes.tsv
diff /tmp/legacy_routes.tsv tools/legacy-routes/legacy_routes.tsv

# Rust routes (all crates), verb + path
grep -rnE '\.route\(\s*"' crates/*/*/src

# what the server mounts
grep -n 'merge\|app_with' crates/api/gitvault-api/src/app.rs crates/api/gitvault-server/src/main.rs

# ignored tests
grep -rn '#\[ignore' crates | wc -l
```

The verifier's matcher (`build.py`, `rustextract.py`, `myextract.py`) and its full per-route output (`match.tsv`: verb, legacy pattern, public path, legacy file:line, area, out-of-scope flag, status, Rust location) are kept outside the repo. Move them into `tools/legacy-routes/` if you want the coverage report to be reproducible in CI. `review-findings.md` section 4 recommends turning it into a two-way parity test.

## Overall status

### REST (legacy route rows; out of scope excluded)

| | Routes | Share |
|---|---|---|
| Legacy rows | 2,244 | |
| Out of scope (Copilot/AI/agents 175, Codespaces 69, Spark `runtime/*` 15) | 259 | |
| **In scope** | **1,985** | 100% |
| Ported and mounted (served by `gitvault-server`) | 38 | 1.9% |
| Ported, not mounted (in an endpoint crate the server does not mount) | 486 | 24.5% |
| Missing | 1,461 | 73.6% |

### REST by area

| Area | Legacy | Mounted | Not mounted | Missing |
|---|---|---|---|---|
| actions (repo, org, enterprise, runners) | 391 | 0 | 58 | 333 |
| enterprise, admin, staff, SCIM | 289 | 0 | 1 | 288 |
| users, orgs, teams | 279 | 0 | 56 | 223 |
| misc / internal | 151 | 0 | 0 | 151 |
| security | 168 | 0 | 26 | 142 |
| apps, oauth | 69 | 1 | 13 | 55 |
| repos | 97 | 19 | 27 | 51 |
| issues | 93 | 0 | 45 | 48 |
| billing | 47 | 0 | 17 | 30 |
| branches, protection, rulesets | 79 | 2 | 50 | 27 |
| checks, statuses, deployments | 39 | 0 | 18 | 21 |
| notifications, activity | 60 | 0 | 41 | 19 |
| git data | 35 | 14 | 4 | 17 |
| pulls, reviews | 45 | 0 | 31 | 14 |
| search | 15 | 0 | 3 | 12 |
| webhooks | 39 | 0 | 28 | 11 |
| contents | 16 | 2 | 6 | 8 |
| packages | 30 | 0 | 24 | 6 |
| pages, wikis | 19 | 0 | 16 | 3 |
| gists | 24 | 0 | 22 | 2 |

#### Fully ported legacy files

All of these are unmounted unless marked.

- **Git data:** git_refs.rb (10, mounted), git_blobs.rb, git_commits.rb and git_tags.rb (partly mounted), repository_contents.rb (1 mounted).
- **Proxy and token revocation:** reposd_proxy.rb and token_revocation.rb (mounted).
- **Gists:** gists.rb, gist_comments.rb.
- **Projects:** projects_v2.rb.
- **Issues:** labels.rb, milestones.rb, issue_assignees.rb, issue_events.rb, issue_timeline.rb.
- **Pulls and reactions:** pull_comments.rb, pull_comment_reactions.rb, pull_request_review_events.rb, pull_request_review_requests.rb, reactions.rb.
- **Webhooks:** repository_hooks.rb, organization_hooks.rb.
- **Commit comments:** repository_commit_comments.rb, repository_commit_comment_reactions.rb.
- **Repository admin:** repository_invitations.rb, repository_keys.rb, repository_autolinks.rb, topics.rb.
- **Events, checks and deployments:** events.rb, statuses.rb, deployments.rb, deployment_statuses.rb.
- **Actions environments:** environment_secrets.rb, environment_actions_variables.rb.
- **Discussions and audit log:** discussions.rb, audit_log/enterprise.rb, audit_log/organization.rb.
- **Security:** organization_dependabot_alerts.rb, organization_secret_scanning.rb, repository_automated_security_fixes.rb, repository_vulnerability_alerts.rb.
- **Apps and wikis:** github_apps.rb, internal/wikis.rb.

#### Legacy files with nothing ported

| Area | Files | Routes |
|---|---|---|
| actions | 45 | 298 |
| enterprise, SCIM | 56 | 288 |
| users, orgs, teams | 37 | 182 |
| misc / internal | 52 | 151 |
| security | 38 | 125 |
| issues | 12 | 40 |
| apps, oauth | 8 | 39 |
| repos | 12 | 33 |
| branches, rulesets | 4 | 20 |
| checks | 4 | 17 |
| git data | 7 | 16 |
| webhooks | 3 | 11 |
| pulls | 2 | 9 |
| contents | 3 | 8 |
| search | 2 | 8 |
| notifications | 3 | 5 |

### REST inventory (`rest/`)

The per-area route documents (`rest/<area>.md`, one row per legacy route with legacy file:line, internal and public path, Rust status and location, and what legacy does that we lack) were requested. They were **not written**: the permission system denied the agent's write to `rest/`, and the verifier did not work around that denial. A generator (`docs.py`, unrun) and the full `match.tsv` exist in the verifier's scratch space, ready to run if the user approves.

### Non-REST, frontend, persistence (summary)

| Track | Status | Details |
|---|---|---|
| Background jobs | partial: outbox relay and reconciler only; about 1,869 legacy job classes | backend/jobs.md |
| GraphQL | none (legacy: 867 object types, 533 mutations) | backend/graphql.md |
| Git transports | smart HTTP built but unmounted; no SSH, LFS or git:// | backend/git-transports.md |
| Webhook delivery | partial: http only (`PlainHttpSender` refuses https), push/create/delete only, legacy encrypted config unreadable | backend/webhook-delivery.md |
| Email | none (legacy: about 81 mailers, 955 templates) | backend/email.md |
| Search indexing | query side partial, indexing none | backend/search-indexing.md |
| Billing | domain only, not enforced | backend/billing.md |
| Enterprise admin and stafftools | stub (CLI only) | backend/enterprise-admin.md |
| Rate limiting, caching | in-process only | backend/rate-limiting.md, backend/caching.md |
| Frontend | repo area partial (read-only, branches only), shell skeleton, every other area none | frontend/README.md |
| Persistence | 13 of 28 domain crates have MySQL adapters; the server wires none; all MySQL tests ignored and never run | persistence.md |
