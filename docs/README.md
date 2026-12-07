# GitVault Rust rewrite: workspace guide

Workspace for the Rust rewrite of the legacy backend in `/work/decoded`. Design decisions live in [`fundamentals/`](fundamentals/), parity notes and known gaps in [`parity/`](parity/), the remaining work in [`roadmap/remaining-work.md`](roadmap/remaining-work.md), and database baselines in `schemas/`. Getting started is in the [top-level README](../README.md).

## Run

    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings

## Layout

Crates are grouped by role under `crates/`. Workspace members are the globs `crates/{core,domain,adapters,api,testing}/*`, so a new crate only needs a directory in the right group.

### `crates/core`

- `gitvault-core`: shared types and the one ref write path.
  - `ids`, `refs`, `error`, `auth`: identifiers, ref names and oids, the error model, principals and actions (fundamentals 01, 02, 04, 07).
  - `service`: authorize, protection rules (classic + rulesets), name guards, pre-receive hooks, git compare-and-swap, one transaction (history + outbox).
  - `protection`, `rulesets`: classic branch protections and repository rulesets. Required status checks come from the `StatusCheckOracle` port (implemented in `gitvault-checks`), pull request merges from `WriteOrigin` on `UpdateRef`; merge queue, signatures and deployments fail closed. See `docs/parity/branch-protection.md`.
  - `extract`: the ref/sha/path extractor behind the internal extract-ref endpoint.
  - `ports`, `memory`: port traits and in-memory adapters.
- `gitvault-jobs`: the background job runtime (fundamental 08). `OutboxWorker` relays the outbox per repository partition with lease rows, capped exponential backoff with jitter, attempt counts, dead letters after N attempts, graceful shutdown and plain-struct metrics. `reconcile` repairs ref history after a failed database commit (fundamental 01, decision 6). In-memory adapters in `memory`.

### `crates/domain`

Domain logic ported from legacy packages, each with ports and in-memory adapters:

| Crate | Scope |
|---|---|
| `gitvault-users` | accounts, login and email rules, suspension |
| `gitvault-orgs` | organizations, teams, enterprises |
| `gitvault-authz` | repository permission resolution, `AbilityAuthorizer` |
| `gitvault-auth` | token formats, scopes, request authentication |
| `gitvault-repos` | repository model, naming, visibility, rename, network layout |
| `gitvault-apps` | apps, installations, app JWTs, installation tokens |
| `gitvault-checks` | statuses, check suites/runs, deployments, required-checks evaluator |
| `gitvault-webhooks` | hooks, payloads, signatures, outbox consumer |
| `gitvault-issues` | issues, labels, milestones, sub-issues, shared ids |
| `gitvault-timeline` | comments, reactions, issue events, timeline paging |
| `gitvault-pulls` | pull requests, mergeability, merging, reviews |
| `gitvault-notify` | subscriptions, recipients, mentions, notification threads |
| `gitvault-actions` | workflow runs and jobs, workflows, secrets, variables, runners, retention, policies |
| `gitvault-environments` | deployment environments, protection rules (reviewers, wait timer, branch and tag policies, custom apps) |
| `gitvault-billing` | plans, seats, entitlements |
| `gitvault-search` | search query language, permission filtering, index documents, result paging |
| `gitvault-security` | code/secret/dependency alert lifecycle, enablement, push-protection bypass |

### `crates/adapters`

- `gitvault-git`: git CLI adapters. `RefStore`/`RefReader` (CAS via `git update-ref <ref> <new> <old>`), `ScriptHooks` (pre-receive hooks), `objects` (commit/tree/blob/tag reads), `compare` (ahead/behind, diffs), `merge` (merge/squash/rebase via `merge-tree`). Tests use real bare repositories.
- `gitvault-saml`: SAML for single sign-on: AuthnRequests, SP metadata and response verification. Signatures are checked by libxmlsec1 through a small C shim (`csrc/gv_xmlsec.c`, cargo feature `xmlsec`; system packages `libxmlsec1-dev`, `libxml2-dev`, `pkg-config`), and values are read only from the bytes the signature covers.
- `gitvault-store-mysql`: every MySQL adapter, in one crate with one module per domain, each behind a default-on cargo feature: `accounts` (users, organizations, abilities), `checks`, `credentials` (tokens, apps, installations), `issues` (issues, timeline), `jobs` (partition leases with `SELECT ... FOR UPDATE SKIP LOCKED`, attempt counts, the durable reconcile queue, the reconciler's `ref_history` lookup), `notify`, `pulls`, `repos` (repositories, accounts, rulesets: `MysqlRulesetStore` for the push rule engine, `ruleset_rows` for the rulesets API), `sso` (SSO sign-in requests, the SAML replay cache, recovery codes, OIDC providers) and `webhooks`. The crate root holds `map_error`, `MysqlTransactional` (ref history + outbox), `MysqlProtectionStore` (the push rule engine's reader) and `protection_rows` (whole classic protections for the API). The integration tests are in `tests/`, one file per domain. See `docs/parity/persistence.md`.
- MySQL integration tests are `#[ignore]`d and need `GITVAULT_TEST_MYSQL_URL` pointing at a disposable MySQL 8 database. Run them with `cargo test -p gitvault-store-mysql -- --ignored --test-threads=1`.

### `crates/api`

- `gitvault-api`: HTTP API (axum). Ref endpoints (all 8 from `git_refs.rb`), git objects and contents, repositories, branches and compare, releases, auth headers and token revocation, and `platform` middleware (media types, versioning, rate limits, ETags, pagination). `app::app(Arc<AppState>)` mounts every module behind request id, then `auth::middleware` (authenticates once; handlers read the principal through `shared::request::Authed`), then the rest of the platform stack. `AppState` wires the git adapter to in-memory stores. `shared` holds the time formats, node ids, commit bodies, request steps and the splat-route suffix rules. Each module's `routes()` still works on its own (handlers then authenticate from the header, as before). Mutating requests are refused with 503 unless `AppState::allow_ephemeral_writes` is on, because the stores are in memory (see below).
- `gitvault-app`: the assembled application. `Full` wraps `AppState` and holds every mounted endpoint crate's stores (`src/mount/`: protection, collab, repo, people); each crate's backend trait is implemented for `Full`, and the protection crate's stores are also the core protection and ruleset stores, so ref writes from every crate enforce what the protection API configures. `routes.rs` gives each shared path one owner (dispatchers for `branches/*` and `commits/*`), and `headers.rs` adds legacy's baseline security headers. `avatars/` serves every account's legacy identicon at the URLs `avatar_url` renders (`/avatars/u/{id}`, `/avatars/{login}`, and the `avatars.` host form), outside the API middleware. Issue, pull request, comment, reaction and repository writes record outbox events in the call that writes the row (`mount/collab/{issue_writes,pulls,timeline,repos}.rs`); with no worker in the in-memory application, a middleware relays the outbox in process after each request (`mount/collab/outbox.rs`), feeding the issue search index (`gitvault_search::IssueIndexer`). `mount/git.rs` serves git smart HTTP (`gitvault-git-http`) and Git LFS (`gitvault-lfs`) on the web paths (`/{owner}/{repo}.git/info/refs`, `git-upload-pack`, `git-receive-pack`, `info/lfs/...`), dispatched in front of the API middleware, and is the backend of the SSH server (`gitvault-git-ssh`); pushes over both transports run `UpdateRefService` with the same stores as API writes and relay the outbox afterwards. Not mounted: `gitvault-api-security` (see `src/mount/mod.rs` for it and for held-back routes). `tests/route_parity.rs` checks the served routes against legacy in both directions; `tools/legacy-routes/unserved.tsv` lists the legacy routes not served yet and may only shrink.
- `gitvault-git-ssh`: git over SSH on `russh`: public key authentication (registered user keys and deploy keys, by fingerprint, whole key compared, verified only), strict parsing of `git-upload-pack`, `git-receive-pack` and `git-lfs-authenticate` (no shell), the access checks (`RepoGate`) and write path (`PushReceiver`) of `gitvault-git-http`, host key from a file.
- `gitvault-web-sso`: organization and enterprise SAML and OIDC sign-in on the legacy web paths (`/orgs/{org}/saml/*`, `/enterprises/{id}/saml/*`, `/enterprises/{id}/oidc/initiate`, `/auth/oidc/callback`), the SSO status for the prompt page, recovery codes, token authorization and the provider settings. Mounted by `gitvault-app` (`mount::sso_web`), which also enforces SSO on organization resources (`mount::sso_enforce`).
- `gitvault-server`: binary serving `gitvault_app::app` (with git smart HTTP and LFS) and, with `GITVAULT_SSH_BIND`, the SSH server, with the git CLI under `GITVAULT_GIT_ROOT`; settings in `src/config.rs` (env only, fail fast, no secrets). With `GITVAULT_MYSQL_URL_FILE` (or `GITVAULT_MYSQL_URL`), the domains that have a MySQL adapter persist (`gitvault_app::persistence`; `docs/parity/persistence.md` section 4.1), the rest stay in memory, and startup says which are which. Without it, every store is in memory and writes stay off unless `GITVAULT_ALLOW_EPHEMERAL_WRITES=true`. `GITVAULT_MIGRATE_ON_START=true` applies `schemas/` at startup in development.
- `gitvault-worker`: binary running the outbox relay (webhooks consumer) and the reconciler against MySQL and the git CLI; settings in `src/config.rs`; `--once` drains and exits. Webhook delivery is plain HTTP only (no TLS client yet); the notifications consumer is refused until its `Directory`/`Outgoing` ports have production adapters.

### `crates/testing`

- `gitvault-fuzz` (dev only): seeded fuzz and property targets for the parsers of untrusted input (markdown sanitizer, migration archives, SSH keys and signatures, OAuth redirect URIs, git protocol, LFS and write-endpoint JSON), run by `cargo test`. See [`testing/fuzzing.md`](testing/fuzzing.md).

## Out of scope

- Copilot and the AI/model features (`copilot*`, `github_models`, `spark*` packages and their endpoints): not ported.
- Codespaces (`codespaces`, `cloud_environments` packages and their endpoints): not ported.
- The legacy web frontend: not reused.

## Not yet built

- Persistent wiring in `gitvault-server` (MySQL stores, token store).
- Server wiring of the MySQL adapters for checks, webhooks, notifications and apps, and adapters for releases and the other in-memory-only domains.
- Wiring `CredentialAuthorizer` (user abilities intersected with token and installation grants) and an installation-token authenticator into the production backend; only the in-memory pieces and tests use them so far.
- Giving the API backend a `StatusCheckOracle` (it passes `FailClosedStatusChecks`, so required status checks still fail closed on API writes).
- Replication (legacy three-phase commit across replicas); `gitvault-git` is single-host.
- sqlx compile-time query checking needs a database at build time; queries are runtime-checked for now.

