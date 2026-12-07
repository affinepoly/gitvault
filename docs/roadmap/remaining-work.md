# Remaining work toward a deployable GitVault

Status: Active. Written on 2026-12-06 against `main` at `5727172`.
Related:
- Coverage views: [`docs/parity/roadmap.md`](../parity/roadmap.md), [`docs/parity/persistence.md`](../parity/persistence.md), [`docs/parity/rest/`](../parity/rest/).
- Unserved routes: [`tools/legacy-routes/unserved.tsv`](../../tools/legacy-routes/unserved.tsv).
- Other roadmap items: [`clickhouse-analytics.md`](clickhouse-analytics.md), [`feature-opportunities.md`](feature-opportunities.md).

## Where we are

- **Backend.** One assembled application (`crates/api/gitvault-app`) serves every mounted endpoint crate over one shared state.
  - Writes go through `UpdateRefService`.
  - Authorization is the user's ability intersected with the credential grant, with account scopes.
  - Every response carries security headers.
  - Route parity: about 530 of about 2,240 distinct legacy routes are served. `unserved.tsv` may only shrink.
- **Frontend.** Every page of the legacy app has a port on the latest Primer. Pages whose endpoints are not served show a calm "not available yet" state.
- **Development server.** In-memory stores, a development seed, optional writes (`GITVAULT_ALLOW_EPHEMERAL_WRITES`), and the `web/dev_server.py` proxy.
- **Testing.** Workspace unit and integration tests, route parity in both directions, smoke probes per mounted crate, and a seeded fuzzing harness (`docs/testing/fuzzing.md`). Live browser tests are in progress (`web/e2e/`).

## Priorities

Each item lists what "done" means. The order is the recommended order of work; items 1 to 4 are what a first real deployment needs.

### 1. MySQL persistence

**Status (2026-12-06): in progress.**

- Done:
  - With `GITVAULT_MYSQL_URL_FILE` (or `GITVAULT_MYSQL_URL`), `gitvault-server` persists repositories, accounts, abilities, tokens, ref history/outbox, the reconcile queue, issues, the timeline, classic branch protections, rulesets, and pull requests with reviews and review requests. It logs each domain's backend at startup. See `docs/parity/persistence.md` section 4.1.
  - `gitvault-admin migrate` applies `schemas/`, and so does `GITVAULT_MIGRATE_ON_START` in development.
  - Every ignored suite passes against MySQL 8.
  - A restart of the real binary kept users, tokens, repositories, issues, comments, labels and protections.
- Still in memory: review and commit comments, checks, apps, webhooks, notifications, and every domain without an adapter. Adapters exist for checks, apps, webhooks and notifications, but their API-side ports (the app registry, webhook `DeliveryStore`) have no MySQL implementation yet.

- Done when:
  - `gitvault-server` runs on MySQL 8 with `GITVAULT_MYSQL_URL` (or `_FILE`);
  - schemas are applied by a migration command;
  - every existing adapter is wired in place of its in-memory store;
  - the ignored integration suites pass against a real MySQL 8.4;
  - a restart keeps all data.
- Then: adapters and schemas for the domains that are still in memory only. Order: releases, gists, repo admin (stars, topics, deploy keys, invitations, transfers), commit and review comments, discussions, projects, packages, deployments and environments, Actions metadata, pages, security, billing.

### 2. Git over HTTP, SSH and LFS

Status: done (2026-12-07). `git clone`, `fetch` and `push` work over HTTP with a token (`/{owner}/{repo}.git`, also through `web/dev_server.py`) and over SSH with a registered user key or deploy key (`GITVAULT_SSH_BIND`). Pushes go through `UpdateRefService` with the API's protection and ruleset stores, record `pushed_at` and relay the outbox (PushEvent, search); rejected refs are reported per ref with the legacy messages. LFS batch, upload and download work with git-lfs over both transports, objects stored under `GITVAULT_LFS_ROOT`. Streaming, size limits, timeouts and a concurrency limit apply to both transports. `crates/api/gitvault-app/tests/git_transport.rs` drives real git and git-lfs.

- Left for later:
  - LFS object and lock rows, and `public_keys.accessed_at`, are in memory (they follow the MySQL wiring of item 1);
  - LFS budgets and per-plan size limits (one deployment-wide limit today) and per-repository LFS switches;
  - SSH certificates, `git-lfs-transfer` (the pure-SSH LFS protocol; clients fall back to `git-lfs-authenticate`), and `git-upload-archive`;
  - a separate git host (item 7): the transports share the web host today;
  - rewriting LFS hrefs in `web/dev_server.py` for port forwards (git bodies are relayed unchanged).

### 3. Web sign-in and sessions

The frontend signs in with a token. There is no password login, session, 2FA, device verification, OAuth web authorization flow or SAML/OIDC login.

- Done when users sign in with a password and 2FA, OAuth apps can complete the web flow, and SAML/OIDC login works for organizations and enterprises.
- Requirements:
  - server-side session state with an absolute lifetime;
  - sessions, tokens, SSH keys and passkeys revoked on password reset;
  - uniform error responses (no account enumeration);
  - attempt limits on every factor, for every authentication backend;
  - an assertion replay cache for SAML;
  - sudo mode that grants only on a positive verification.
- Status of SAML and OIDC (`gitvault-saml`, `gitvault-web-sso`, `gitvault_store_mysql::sso`):
  - done: SAML sign-in for organizations and enterprises (libxmlsec1 signature checks on the assertion actually read, certificate pinned to the configured one, audience, recipient, destination and validity checks, `InResponseTo` bound to the browser, a replay cache, no DTDs); OIDC sign-in for enterprises (discovery, cached JWKS, ID token checks with an algorithm allow-list, PKCE, `state` and `nonce`); identity linking; SSO sessions; recovery codes; token authorization requests; the SSO requirement on organization resources for sessions and tokens; provider settings; the SSO pages in `web/`;
  - left: SAML providers, identities and SSO sessions are still in memory (`MemSso`); organization plan facts (`business_plus`) have no source, so enforcement stays off until an organization is marked as on the enterprise plan; enterprise URLs use the enterprise id (no slug lookup in `OrgStore`); "Test SAML configuration" before saving; encrypted assertions; the enterprise OIDC settings page.

### 4. Delivery workers and secret storage

Status: mostly done; what is left is listed under "Left".

- **Webhooks (done):** the webhooks consumer queues deliveries
  (`gitvault_webhooks::queue`, MySQL table `hook_delivery_jobs`); the
  `DeliveryWorker` claims them under leases and sends through
  `gitvault_outbound::HttpsSender` (connects only to the checked addresses,
  rustls with verification, `insecure_ssl` skips only the chain check, no
  redirects, timeouts, capped response), signs like legacy, retries
  transient failures with backoff and logs every attempt. New hooks are
  pinged; redelivery loads the delivery by (hook, delivery).
- **Email (done for account mail):** `gitvault_outbound::SmtpMailer`
  (STARTTLS required by default, implicit TLS, plaintext only behind a
  development flag and never with credentials) behind the sign-in mail
  port, with the legacy templates (text and HTML).
- **Workers (done):** `gitvault-worker` runs the relay, the delivery worker
  and the reconciler; several may run. `gitvault-server` delivers in
  process only with `GITVAULT_IN_PROCESS_DELIVERY` (development).
- **Stored secrets (done for the columns that exist):** `gitvault-secrets`
  (AES-256-GCM, per-column keys derived from a key ring on disk, key id
  stored with each value, newest key for writes, `gitvault-admin secrets
  keygen` / `reencrypt`). Applied to hook config values and TOTP seeds;
  services stop at startup when the key ring is missing.

Left:
- notification email (the notifications consumer has no mail adapter yet)
  and the email verification flow (template exists, no token flow);
- MySQL adapters for the API delivery log (`hook_deliveries`) and hook
  lookup in `gitvault-server`; the worker writes the log;
- Actions secrets, SSO keys and third-party tokens have no persistent
  store yet; wrap them with the codec when one is added (Actions values
  are sealed boxes whose private key is not kept);
- a rate limit on pings and redeliveries.

### 5. REST waves

Unserved routes by area, from `unserved.tsv`:

| Area | Routes | Notes |
|---|---|---|
| Actions (repository, organization, enterprise) | ~236 | repository and organization settings, secrets, variables, caches, OIDC templates, runner groups and runners are served (wave 2); runner tokens, JIT, scale sets and hosted runners wait for item 6; enterprise follows |
| Enterprise and site administration (`enterprises/*`, `enterprise/*`, `admin/*`, staff) | ~340 | |
| Internal service APIs | ~150 | port only those the Rust services need; each needs caller authentication that signs method, path and body |
| Organization administration (settings, custom roles, custom properties, teams, org hooks) | ~90 | |
| Security products (code scanning, secret scanning, Dependabot, advisories, dismissal requests) | ~73 | code scanning alerts, analyses, SARIF uploads and default setup are served (credential layer over `security_events`); secret scanning, Dependabot and settings need the same legacy-exact credential mapping first |
| Environments | 0 | served: `gitvault-environments` + `gitvault-api-environments` (in memory; the MySQL adapter is pending) |
| Pages, repository hooks, source imports | ~40 | Pages: the health check and deployment creation are held back |
| Copilot, Codespaces, agents | ~130 | out of scope |

Each wave ends with parity tests, smoke probes and a smaller `unserved.tsv`.

### 6. Engines behind ports

These APIs can be served today, but the work behind them is faked:
- package storage.

Each needs a real adapter or an integration with an external service.

Pages builds and deployments are real (`gitvault_pages::engine`):
- Pushes to a site's source branch and `POST .../pages/builds` queue a build. A build worker (leases, one build per site at a time) builds the site from the git tree at the commit and records the build with legacy statuses, timings, commit, pusher and errors.
- Jekyll is not run, and no user code or plugin ever is. With `.nojekyll` every file is published as is; without it, the files Jekyll never copies are left out and Jekyll sites get a warning. Symlinks resolve inside the site only. Limits: site size, file count, file size and build timeout.
- Sites are stored content-addressed (memory, or files under `GITVAULT_PAGES_ROOT`) and activated atomically; the newest request wins.
- The deployment status and cancel routes are served. Creating a deployment from a workflow artifact waits for the Actions artifact store and OIDC validation.
- Left: MySQL adapters for the Pages stores, build queue and deployment statuses (then the `pages` consumer in `gitvault-worker`); serving sites on their own hosts (item 7; `PagesSiteReader` is the port, and `GITVAULT_PAGES_DEV_SERVE` serves them on the main origin for development only).

Code scanning analyses are real (`gitvault-code-scanning`). GitVault runs no analysis tool: clients upload SARIF.
- `POST .../code-scanning/sarifs` checks the legacy limits (gzip and decompressed size, schema) and that the commit and ref exist in the repository, stores the gzip (memory, or files under `GITVAULT_CODE_SCANNING_ROOT`), queues it and answers 202 with `{id, url}`.
- A leased worker parses SARIF 2.1.0 strictly and with bounds (runs, results, rules, locations, nesting, string sizes), records one analysis per tool and category, matches results to alerts by fingerprint, and creates, fixes, reopens and closes alerts and their instances per ref. Dismissals survive re-analysis. URIs in SARIF are never fetched or used as paths; rule help and messages are stored raw.
- Pull request uploads create and complete a check run per tool, listing the new alerts.
- Upload status, analyses (JSON, SARIF download, deletion with the `confirm_delete` chain), alerts and instances are served from this data. Default setup reports not-configured and refuses to enable.
- Left: MySQL adapters for the code scanning stores and queue (then the `code-scanning` consumer in `gitvault-worker`; the server processes uploads in process meanwhile); check run annotations (the checks store has none yet); audit log entries for deletions; organization security manager roles in the app.

Actions self-hosted runners and job execution are real (`gitvault_actions_engine`, `gitvault_actions_service`, `docs/parity/backend/actions-runners.md`):
- The official runner registers with a registration token from the REST API, takes jobs through the broker and run service, streams step updates and logs through the results service, and reports results (checked with the official runner 2.338.2: `echo hello` and a masked secret). Runs, jobs, steps, logs and reviews are served through the REST endpoints.
- Pushes and pull requests start runs from `.github/workflows` and `.gitvault/workflows` (bounded YAML reader; nothing a workflow names is fetched by the server). Workflow dispatch, rerun, rerun failed jobs, cancel, force-cancel and fork run approval work.
- Job tokens are fine-grained tokens on the one repository, expire with the job and are revoked at its end. OIDC ID tokens are signed with ES256 and published through discovery and JWKS.
- Fork pull requests: no secrets, no configuration variables, read-only tokens, no ID tokens, and approval before running when the author cannot write. Runners only receive jobs their labels and runner group allow.
- Environments: branch policies, wait timers and required reviewers.
- Left: MySQL adapter for `EngineStore` (tables listed in the parity doc) and the `actions` consumer in `gitvault-worker` (triggers now run in the in-process relay only); `uses:` actions and reusable workflows, job and service containers, artifacts and caches, concurrency groups, schedules, live log streaming, just-in-time runner configuration and custom deployment protection rules.

### 7. Separate hosts

User content must not share the main origin. That rules out raw files, SVG and HTML, attachments, Pages and notebooks.
- Add the **uploads**, **codeload** (archives), **raw** and **user-content** hosts.
- Serve user content with `nosniff`, a sandboxing CSP, and attachment disposition for active types.
- Never derive `Content-Type` from the request.

### 8. GraphQL

Not started. It denies by default like legacy, and enforces visibility on every node-id lookup.

### 9. Frontend gaps

- Pull requests: inline review threads on a real server (needs the review comment routes), suggested changes, the Checks tab, auto-merge and merge queue, forks in new pull requests.
- Issues: reactions, file uploads (needs the uploads host), issue templates.
- Settings: Environments (needs item 5), Email notifications (the page calls `notifications/email`, which no backend serves; it needs an endpoint or a different page).
- Not ported at all: the enterprise and site administration UI.
- Quality:
  - an accessibility pass against WCAG 2.2 AA (keyboard focus, target sizes, contrast in light and dark, accessible names);
  - an independent review of the browser-side sealed-box code in `web/src/legacy/encryption/`.

### 10. Operations

- **Packaging:** container image and single-binary build.
- **Configuration and secrets:** documented in fundamental 11.
- **Observability:** structured logs, metrics, traces (fundamental 09).
- **Data:** backups and restore, and the migration and upgrade procedure.
- **Search:** the search index is in memory and needs a persistent backend.

### 11. Benchmarks and bottlenecks

There are no performance numbers yet. Measure the application, find where time and resources go, and write the results down.

- Benchmarks:
  - **REST:** load tests of the hot endpoints (repository, contents and trees, commits, issue and pull request lists and pages, search, notifications), each read-only and with writes, at rising concurrency. Record throughput, p50/p95/p99 latency and errors.
  - **Git:** clone, fetch and push throughput once item 2 lands.
  - **Storage:** the in-memory stores and the MySQL adapters (item 1), including query counts per request, so N+1 queries show up.
  - **Background work:** the outbox relay, search indexing and webhook delivery.
  - **Frontend:** bundle size, first load and route changes on the deployed build, through the dev proxy and directly.
- Profiling: CPU flame graphs and allocation profiles of the server under load, lock contention in shared state, and MySQL slow-query and `EXPLAIN` output.
- Reproducible: the scripts and their configuration live in the repository, run against a seeded instance, and record the hardware and the commit they ran on.
- Done when `docs/performance/` holds a Markdown report covering:
  - the method and setup;
  - the results tables;
  - the bottlenecks found, ranked by impact, each with its evidence and a proposed fix;
  - a baseline that later runs compare against.

### 12. Continuous improvement of the Rust code

Starts once items 1 to 11 are done, and then continues for as long as there is work. New code follows these rules from now on, so it needs no rework later.

- **No free functions** except `main` and a few justified helpers. Behaviour lives on types: `pub struct X` with `impl X`, or on traits.
- **Rustdoc on every public item**, in one shape: a summary line, then `# Parameters:` (one bullet per argument), `# Note` (caveats and recommended values), `# Returns` and `# Errors`. Sections with nothing to say are left out.
- Each pass covers one crate at a time. It moves free functions onto types, brings the docs into that shape and turns on `missing_docs` for the crate. Each pass keeps `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` green, and changes no behaviour.

## Tracking

Update this page when an item starts or finishes. Link the commits or pull requests in the item. Keep `unserved.tsv` and the parity documents as the source of truth for route coverage.
