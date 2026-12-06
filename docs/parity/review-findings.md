# Review findings (Part A): committed code on `main` at `fa730cb`

Independent verification of the Rust rewrite against the legacy Ruby backend. Every finding was checked in code; findings marked **verified** were read on both sides or proven by a test run, and findings marked **likely** are inferred from code paths that were not executed. Severity tags:

- `[critical]`: exploitable on the server as shipped, or it breaks a fundamental invariant on a mounted path.
- `[high]`: an invariant break or a widening of access on a path that is not mounted yet, or a large functional break.
- `[medium]`: a parity or robustness defect.
- `[low]`: hygiene.

Paths are relative to `/work/rust` (Rust) and `/work/decoded` (legacy) unless they are absolute.

---

## Executive summary: top 10 findings

1. `[critical]` **Repository endpoints ignore token scopes and fine-grained grants, on the mounted server** (1.1).
   - Evidence: `crates/api/gitvault-api/src/repos/mod.rs:282-300` (comment: "Credentials do not narrow here yet"); `handlers.rs:87,115,490`.
   - Effect: any token of the owner can read private repositories, and can rename, change visibility of, or delete any of the owner's repositories. Legacy requires the `delete_repo` scope (`roles.rb:982`).
   - Fix: use `CredentialAuthorizer` with `DeleteRepo`/`CreateRepo` actions, and add narrowing-token tests.
2. `[high]` **The 5-action core catalogue folds statuses, checks, issues, pulls and deployments into `contents`** (1.2).
   - Evidence: `gitvault-core/src/auth.rs:187-206`; `gitvault-api-checks/src/statuses.rs:60`; `gitvault-apps/src/authz.rs:42-49`.
   - Effect: apps and fine-grained tokens get write access legacy denies (legacy needs `statuses: write`, `checks: write`, `issues: write` per `programmatic_access.yaml:30588, 2984, 14916`). Apps can never administer.
   - Fix: generate actions from `programmatic_access.yaml`.
3. `[high]` **The shipped server exposes in-memory writes** (section 2).
   - Effect: ref writes, repository create/update/delete and release writes are live. History and outbox are lost on restart, and created repositories get no git directory. This contradicts `README.md:62`.
   - Fix: read-only by default until MySQL is wired.
4. `[high]` **No OAuth app policy, IP allowlist or SAML enforcement** (1.3). Fix: add request constraints to `CredentialAuthorizer`.
5. `[high]` **The endpoint crates can't be assembled** (section 2).
   - Evidence: overlapping routes at `gitvault-api-protection/src/lib.rs:343` and `gitvault-api/src/branches/mod.rs:77`; conflicting parameter names at `accounts/src/lib.rs:140` and `repo-admin/src/lib.rs:184`.
   - Fix: a full-assembly test, plus one owner per path.
6. `[medium]` **Error `documentation_url` is `/rest` on most crates; legacy uses per-operation docs** (section 3). Fix: a per-route doc extension and one `ApiError`.
7. `[medium]` **The worker can't read legacy webhooks, and new hook secrets are stored in plaintext** (1.6).
   - Evidence: `gitvault-store-mysql::webhooks/src/hooks.rs:55-72,242`; legacy `hook_config_attribute.rb:6`.
   - Fix: an Active Record encryption codec.
8. `[medium]` **The route parity test checks 40 routes in one direction only, with lenient splats** (section 4).
   - Evidence: `crates/api/gitvault-api/tests/route_parity.rs:18,258-284`.
   - Fix: scan every crate and add a two-way coverage report.
9. `[medium]` **MySQL integration suites (49+ tests) have never run; there is no CI, and 34 are a bare `#[ignore]`** (section 4). Fix: CI with a MySQL 8 service.
10. `[medium]` **Parity defects in endpoint behaviour** (section 3):
    - checks/create persists a suite before validating the body (`gitvault-api-checks/src/checks.rs:350-381`);
    - repos/get lacks `temp_clone_token`;
    - gists/create skips OpenAPI validation and parses the body before checking auth (`gitvault-api-gists/src/handlers.rs:452`);
    - the ref `sha` length check is missing;
    - the default-branch permission 422 is missing.

Verified sound:
- Every ref write goes through `UpdateRefService`, except the two dev seeds.
- No real secrets are in the history; tokens are stored hashed and compared in constant time.
- SQL is parameterised.
- Request bodies are bounded.
- Path components are validated.
- JWT verification is strict.
- Tests and clippy are clean.

---

## 1. Security invariants

### 1.1 `[critical]` Repository endpoints ignore the credential: tokens get the user's full rights (mounted) (verified)

> **Fixed.** `ReposBackend::authz()` (the app's `CredentialAuthorizer`) decides every repository endpoint with the new core actions `ReadMetadata`, `EditRepo` and `DeleteRepo` (classic `delete_repo` scope; fine-grained and app `administration: write`), and creation checks `AccountAction::CreatePublicRepo`/`CreatePrivateRepo` (`public_repo`/`repo`, or `administration: write`). Tests: `crates/api/gitvault-api/tests/repos_api.rs`, module `narrowing`.

- **Rust:** `crates/api/gitvault-api/src/repos/mod.rs:282-300` decides on `effective_permission(user)` for `principal.actor_id()`. The comment at line 289 says "Credentials do not narrow here yet".
  - Every repos handler uses this `access()`: get `handlers.rs:87`, delete `:115`, update `:490`, the list endpoints `:374, :403, :443`, and create-in-org `:669`.
  - `create_for_user` (`handlers.rs:174-209`) accepts any `Principal::Actor`, whatever the token's scopes.
- **Effect:** a classic PAT with no scopes, or a fine-grained PAT limited to one other repository, can:
  - read the owner's private repositories (GET, and the lists);
  - rename a repository, change its visibility, archive it or change its default branch (PATCH/POST);
  - delete it (DELETE);
  - create repositories.
- **Legacy narrows all of these:**
  - `delete_repo` needs the `delete_repo` scope (`config/access_control/roles.rb:982-985`, `role :repo_deleter, scope: "delete_repo"`).
  - `repo_admin` needs `oauth_allows_access?` plus `oauth_application_policy_satisfied?` (`roles.rb:833-838`).
  - Fine-grained tokens are checked against `programmatic_access.yaml` (administration: write, metadata: read).
- **Why it matters now:** these routes are mounted in `gitvault-server` (`crates/api/gitvault-api/src/app.rs:476`). The dev seed issues a `repo`-scoped token (`crates/api/gitvault-server/src/dev_seed.rs:65-79`), and that token can delete the repository even though legacy would require `delete_repo`.
- **Tests:** `crates/api/gitvault-api/tests/repos_api.rs` only uses `MemTokens::insert`, which creates a principal with no grant (`crates/core/gitvault-core/src/memory.rs:412-415`), so nothing exercises a narrowing token.
- **Fix:**
  - Route repos authorization through `Backend::authz()` (`CredentialAuthorizer`), as refs/releases/branches already do.
  - Add core actions for `DeleteRepo` (classic scope `delete_repo`; FG `administration: write`), `CreateRepo` (`repo`/`public_repo`; FG `administration: write` on the owner) and `ReadMetadata`.
  - Add tests with scope-less, `public_repo` and FG-subset tokens.

### 1.2 `[high]` Specific permissions are folded into `contents` for every non-ref domain (not mounted) (verified)

- **The cause:** the core action catalogue has only `ReadRefs`, `WriteRef`, `WriteWorkflowRef`, `AdminRepo` and `BypassBranchProtection` (`crates/core/gitvault-core/src/auth.rs:187-206`). Grants map them as follows:
  - `ReadRefs` maps to `contents: read`.
  - `WriteRef` maps to `contents: write`, for apps (`crates/domain/gitvault-apps/src/authz.rs:42-49`) and fine-grained PATs (`crates/domain/gitvault-auth/src/credential.rs:84-96`).
  - Every other endpoint crate reuses these 5 actions: issues, pulls, checks, statuses, deployments, timeline, commit comments, review comments, actions, webhooks, notify, packages, pages, protection, repo-admin, security, discussions, archives. That is about 150 call sites (`grep -rn 'Action::(ReadRefs|WriteRef|AdminRepo)' crates/api`).
- **Widening (credentials grant more than legacy):**
  - `POST /repositories/:id/statuses/:sha`: Rust needs `WriteRef` (`crates/api/gitvault-api-checks/src/statuses.rs:60`). Legacy needs `statuses: write` (`config/access_control/programmatic_access.yaml:30588-30601`) and, for classic tokens, the `repo:status` scope (`roles.rb:988` and the status_writer role). So an app with only `contents: write`, or a classic `public_repo` token, can set statuses.
  - Check runs need `checks: write` in legacy (`programmatic_access.yaml:2984-2996`); Rust uses `WriteRef` (`checks.rs:240`).
  - Issues need `issues: write` in legacy (`programmatic_access.yaml:14916-14917`); Rust uses `WriteRef` (`gitvault-api-issues/src/lib.rs:56-66`).
  - Deployments (`deployments.rs:95,206,249`) and pulls follow the same pattern.
  - `contents: read` is enough to read private issues, pulls and checks.
- **Narrowing (breaks legitimate legacy integrations):**
  - An app with `issues: write` but no `contents` is denied.
  - `AdminRepo` is always denied for apps and fine-grained PATs (`authz.rs:47`, `credential.rs:93`), so repository webhooks, protection and admin settings never work for them. Legacy allows `repository_hooks: write`, `administration: write` and so on.
  - Triage and maintain roles collapse to read and write (`gitvault-api-issues/src/lib.rs:50-66`).
- **Fix:** generate the action catalogue from `programmatic_access.yaml`, as fundamental 07 decision 6 asks: one action per `access_definition`, carrying its permission set and classic scope. Then map each endpoint to its own action. Until then, keep these crates unmounted (they are, see section 2).

### 1.3 `[high]` No OAuth app access policy, IP allowlist or SAML SSO enforcement (verified absent)

- Legacy applies `oauth_application_policy_satisfied?` (`roles.rb:837`), IP allowlists and SAML (`app/platform/authorization/ip_allowlist.rb`, `saml.rb`).
- `grep -ri 'application_policy\|ip_allow\|saml' crates/domain/gitvault-authz crates/core` finds nothing. Fundamental 07 decision 5 lists network and SSO constraints as part of the intersection.
- Effect: an OAuth app token on an org that restricts third-party apps gets access legacy would refuse. This stays latent until org data is loaded from MySQL.
- **Fix:** add a `RequestConstraints` layer to `CredentialAuthorizer`: app policy, IP and SSO, fail closed when the data is unavailable.

### 1.4 `[medium]` User-to-server tokens are authorized by classic scopes (likely)

- `crates/adapters/gitvault-store-mysql::credentials/src/auth_tokens.rs:105,146`: `Integration` rows become `TokenKind::UserToServer` with `TokenAccess::Scopes(raw_data scopes)`.
- `TokenGrant::Classic` then applies `repo`/`public_repo` (`credential.rs:61-79`).
- Legacy `UserToServerAuthorizer` intersects the user's abilities with the installation's permissions, not with scopes.
  - With empty scopes this fails closed (public reads only).
  - If any u2s row carries `repo` in `raw_data`, it would bypass the installation's permissions.
- **Fix:** give u2s tokens an `InstallationGrant`-style grant, loaded from the installation.

### 1.5 Ref writes: invariant holds (verified)

- **Single CAS path:** every `compare_and_swap` call goes through `UpdateRefService::update_ref` (`crates/core/gitvault-core/src/service.rs:114`).
  - The only `RefStore` implementations are `GitCli` (`crates/adapters/gitvault-git/src/refs.rs:49-80,290`), the quarantine dry run (`gitvault-git-transport/src/quarantine.rs:448`, no write), `MemRefs` and the `Shared` wrapper.
- **Every ref-moving feature uses it:** gists (`crates/domain/gitvault-gists/src/ref_writer.rs:58-69`), wikis (`gitvault-wikis/src/service.rs:252-265`), pulls (`gitvault-pulls/src/service.rs:50`), contents/git data/merges (`gitvault-api-contents/src/contents.rs:331`, `git_data.rs:365`, `merges.rs:84`), and smart-HTTP push (`crates/api/gitvault-git-http/src/push.rs`: dry run then the real service).
- **Object writers never move refs:**
  - `gitvault-git-write` writes objects only.
  - Gists use `hash-object`/`mktree`/`commit-tree`, and `fetch --no-write-fetch-head` with no destination refspec (`git_cli.rs:102-116`).
- **Exceptions, both development-only:**
  - `crates/api/gitvault-server/src/dev_seed.rs:109-112` runs `git update-ref refs/heads/main` on a fresh bare repo. The comment at `dev_seed.rs:10-11` says "the git adapter has no object-write API yet", which is stale now that `gitvault-git-write` exists.
  - `crates/core/gitvault-setup/src/dev.rs` does the same. `[low]`

### 1.6 Secrets (verified)

- **Committed secrets:** the git history has no real tokens.
  - The only token-shaped strings are fixtures: `ghp_000…`, `ghp_aaa…`, `gho_bbb…`, `ghp_Monalisa…`.
  - Two RSA private keys are committed as test fixtures: `crates/domain/gitvault-apps/tests/fixtures/app_key.pem` and `other_key.pem`. `[low]` They will trip secret scanners; generate them at test time, or keep them and add an allowlist entry.
- **Token storage:** tokens are stored and looked up by hash with a constant-time compare (`crates/domain/gitvault-auth/src/store.rs:62`). The dev token is written once with mode 0600 (`dev_seed.rs:81-88`). No log line prints a token.
- `[medium]` **Webhook secrets are stored in plaintext, and legacy rows can't be read.** Legacy encrypts every `hook_config_attributes.value` (`packages/webhooks/app/models/hook_config_attribute.rb:6`, `encrypts :value`).
  - `PlaintextCodec` writes plaintext and refuses ciphertext (`crates/adapters/gitvault-store-mysql::webhooks/src/hooks.rs:55-72`).
  - The worker uses the default codec (`crates/api/gitvault-worker/src/main.rs:88`, `MysqlHookStore<C = PlaintextCodec>` at `hooks.rs:242`).
  - So against a legacy database every hook (url included) fails to decode and nothing is delivered. That fails closed, but it is a functional outage.
  - **Fix:** an Active Record encryption-compatible codec, with keys from the secret store.
- `[low]` **The web client keeps the PAT in `sessionStorage`** (`web/src/session.ts:1`, `web/src/api/client.ts:103`). Any XSS can read it. Legacy uses HttpOnly session cookies. Plan a cookie session before exposing the UI.

### 1.7 SQL construction (verified)

Every `format!` that builds SQL in `crates/adapters/*` interpolates only:
- compile-time column lists and `&'static str` clauses (`gitvault-store-mysql::issues/src/issues.rs:355-358`, `gitvault-store-mysql::repos/src/repo.rs:262-298`);
- table names chosen from enums (`timeline.rs:382,426`);
- `?` placeholder lists.

No user data is concatenated. `placeholders()` is copied seven times (see section 5).

### 1.8 Request bodies and path traversal (verified)

- **Request bodies:**
  - Handlers use `Bytes`/`Json`, so axum's default 2 MiB limit applies.
  - git-http sets `DefaultBodyLimit::max(settings.max_request_bytes)` (`crates/api/gitvault-git-http/src/routes.rs:30-37`).
  - Actions reads at most 1 MiB (`gitvault-api-actions/src/access.rs:66`).
  - `[low]` The ETag middleware buffers whole JSON responses with `to_bytes(body, usize::MAX)` (`crates/api/gitvault-api/src/platform/conditional.rs:127`). Only server-generated bodies pass through it, but a large list response is fully buffered.
- **Paths:**
  - Contents and gists reject `.git`, `.`, `..` and NTFS/HFS aliases (`gitvault-api-contents/src/common.rs:225-250`, `gitvault-gists/src/validation.rs:232-241`; these are duplicates, see section 5).
  - Repository directories come from numeric ids (`FlatLocator`).
  - Archive and describe arguments use `--end-of-options` or are commit oids (`gitvault-api-archives/src/git.rs:49-74`).
  - Rev validation rejects a leading `-` (`gitvault-git/src/rev.rs:64-67`).

### 1.9 404 vs 403 (verified, with one caveat)

- `shared::request::control_access` returns 404 when the caller can't read the repository, and also 404 for a denied write (`crates/api/gitvault-api/src/shared/request.rs:93-106`).
  - Crates that need legacy's `forbid:` 403 implement it locally: issues `access.rs:52-77`, pulls `common.rs:55-75`, repos delete `handlers.rs:115-121`.
  - Each crate re-implements `deliver_authorization_error!` in its own way (section 5).
- The renamed-repository redirect checks `ReadRefs` before answering 301/307 (`app.rs:497-533`).
- The URL rewrite resolves private repositories before authentication, but every outcome is the same legacy 404, so the rewrite does not leak existence.
- Caveat (likely): `checks.rs:220-223` looks up the check run before `check_access`. Both failures are 404 with the same body, so nothing visible leaks, but the order differs from legacy.

### 1.10 App JWTs (verified)

`crates/domain/gitvault-apps/src/jwt.rs:271-330`:
- RS256 only; `alg: none` and other algorithms are refused.
- 60 s leeway on `exp` and `nbf`; `exp` at most 600 s ahead.
- Suspended and attribution-only apps are refused.

Legacy quirks are kept deliberately: `iat` is not time-checked.

---

## 2. What the running server exposes

`crates/api/gitvault-server/src/main.rs` builds `AppState::new` (in-memory stores; only the git CLI is real) and serves `gitvault_api::app::app`. That calls `app_with(..., extra = Router::new())` (`crates/api/gitvault-api/src/app.rs:451-455`), and nothing in the workspace passes a non-empty `extra`. The server's `Cargo.toml` depends only on gitvault-api, gitvault-git, gitvault-core, gitvault-auth and gitvault-repos.

**Mounted (gitvault-api only):**

| Module | Routes | Backend | Notes |
|---|---|---|---|
| refs (`lib.rs:141-176`) | GET/POST `/repositories/{id}/git/refs`; GET/PATCH/POST/PUT/DELETE `/git/refs/{*name}`; GET `/git/ref/{*name}`; GET `/git/matching-refs/{*name}` and `/git/matching-refs/`; GET `/git/extract-ref/{*rest}` | git CLI, `MemDb` history/outbox, `MemReconcile`, `MemProtections`, `MemRulesets`, `FailClosedStatusChecks` | Writes are real git writes. History and outbox are lost on restart, and nothing drains the outbox. |
| auth | POST `/credentials/revoke` | `MemTokenStore` | |
| repos (`repos/mod.rs:71-90`) | GET/PATCH/POST/DELETE `/repositories/{id}`; POST `/user/repos`; GET `/user/{id}/repos`; GET/POST `/organizations/{id}/repos` | `MemRepoStore`, `MemAbilityStore`, `MemAccounts` | **1.1**. Create writes metadata only: no bare repository is made, so later git calls on that repository fail. |
| git_objects | blob/tree/commit/tag reads, commits, contents GET | git CLI | read-only |
| branches | list/get branch, compare | git CLI | read-only |
| releases | release CRUD | `MemReleases` | `author_json` defaults to `null` (`releases/mod.rs:203-205`), so release bodies carry `"author": null` instead of a user. That is a stub that answers wrongly. `[medium]` |

**Not mounted:**
- Every other endpoint crate: issues, pulls, checks, webhooks, apps, accounts, gists, contents writes, protection, actions, and the rest.
- gitvault-git-http (smart HTTP).

They are reachable only in their own tests.

**Other observations:**
- `[high]` **The endpoint crates can't be merged into one router as written** (verified from the route strings; not run). axum panics at startup on overlapping routes and on conflicting parameter names at the same position. Two examples:
  - `crates/api/gitvault-api-protection/src/lib.rs:343` registers `/repositories/{id}/branches/{*rest}` (`any`), and `crates/api/gitvault-api/src/branches/mod.rs:77` registers `/repositories/{id}/branches/{*name}` (`get`).
  - `crates/api/gitvault-api-accounts/src/lib.rs:140` registers `/repositories/{id}/collaborators/{user}`, and `crates/api/gitvault-api-repo-admin/src/lib.rs:184` registers `/repositories/{id}/collaborators/{username}`.
  - **Fix:** an assembly test that builds the full merged router (every crate) and serves one request. That catches every conflict at once. Then give each shared path one owner, with dispatchers.
- `[medium]` `README.md:62` says "**Writes are not safe to expose yet**", yet the shipped binary serves ref writes, repository create/update/delete and release writes, protected only by an in-memory token store.
  - Fix option 1: a `GITVAULT_READ_ONLY` default that refuses non-GET methods until MySQL is wired.
  - Fix option 2: at least refuse to bind a non-loopback address when no persistent stores are configured.
- Authentication: the only way to get a token is the dev seed. Rate limits are per process (`InMemoryRateLimiter`).

---

## 3. Parity spot checks

24 endpoints were compared on both sides. Paths, verbs, rewrite mapping, success codes, error key order and response key order matched almost everywhere. The full table follows; mismatches are ranked at the end of it.

Legacy paths are relative to `/work/decoded/app/api/` unless they start with `lib/` or `packages/`. Rust paths are relative to `/work/rust/crates/api/`. Every row marked "no" was checked on both sides.

### Systemic finding: per-operation `documentation_url`

When legacy registers a route with a documented `operation_id`, it sets `@documentation_url` to `developer_help_url` plus the path from the operation yaml's `externalDocs.url` (`app/open_api.rb:44-56, 132`). Any `deliver_error` that has no explicit URL then uses it (`app/error_dependency.rb:87-91`). Operations in `OpenApi::IGNORE_REASONS` (deprecated, internal and so on) and errors raised before the handler (such as auth) keep the default `/rest`. So do multi-operation routes where legacy cannot pick a single operation, for example GET /users/:u (`open_api.rb:155-176`).

The Rust crates disagree with each other on this:
- **Already per-operation:** repo-admin (`gitvault-api-repo-admin/src/handlers/mod.rs:36-54`), git_objects (`gitvault-api/src/git_objects/handlers.rs:33`), contents git_data (`gitvault-api-contents/src/git_data.rs:27-28`), and apps tokens (`gitvault-api-apps/src/handlers.rs:249,382`).
- **Always `{docs_base}/rest`:**
  - `gitvault-api/src/response.rs:57-62` (ApiError default), used by refs and repos
  - `gitvault-api-contents/src/common.rs:76`
  - `gitvault-api-issues/src/error.rs:71`
  - `gitvault-api-pulls/src/common.rs:272` (merge overrides this only for 405, `handlers.rs:668-670`)
  - `gitvault-api-checks/src/common.rs:57`
  - `gitvault-api-webhooks/src/serial.rs:115`
  - `gitvault-api-protection/src/serial.rs:145`
  - `gitvault-api-gists/src/lib.rs:150`

The Rust tests and docs encode the wrong value: `gitvault-api/tests/refs_api.rs:192` and `docs/parity/branch-protection.md:120`.

### Table

| endpoint | aspect | legacy (file:line) | rust (file:line) | match? | note |
|---|---|---|---|---|---|
| git/create-ref | path+verb (POST /repositories/:id/git/refs; rewrite /repos/o/r) | git_refs.rb:175; lib/github/routers/api.rb:2116 | gitvault-api/src/lib.rs:143-146; rewrite/rules.rs:361 | yes | |
| git/create-ref | 201 + ref_hash key order (ref,node_id,url,object{sha,type,url}) | git_refs.rb:197; serializer/git_data_dependency.rb:360-374 | refs.rs:250; response.rs:111-151 | yes | |
| git/create-ref | 422 messages and their order (sha_param!, invalid name, refs/, 3 components, refs/pull, merge-queue, __gh__, Object does not exist, Reference already exists, hook, Reference update failed) | git_refs.rb:176-211, 350-387; app/input_dependency.rb:415-423 | refs.rs:179-256, 512-548, 584-591 | yes | |
| git/create-ref, update-ref | schema validation of `sha` | schemas/v3/schemas/git-ref.json (`sha` minLength/maxLength 40) validated via receive_with_schema (app/input_dependency.rb:207-224) before sha_param! | refs.rs:194-196 checks only presence and type, then sha_param | **no** | A sha that is not 40 characters gets the legacy schema error "Invalid request.\n\n<json_schema msg>". Rust returns the sha_param! message. Already known as gap 7 in docs/parity/git-refs.md:39 |
| git/create/update/delete-ref | error documentation_url | operations/git/{create,update,delete}-ref.yaml:9-11 (`/rest/git/refs#create-a-reference` etc.) | refs.rs:150-153 sets a doc only on the deprecated list; the rest fall back to `/rest` (response.rs:61) | **no** | systemic |
| git/update-ref | verbs PATCH/POST/PUT, 200, force default false, NotFastForward / ComparisonMismatch / protected-branch (help_url/articles/about-protected-branches) / hook messages | git_refs.rb:217-283 | lib.rs:148-155; refs.rs:260-337, 392-415 | yes | |
| git/delete-ref | 204; 422 "Reference does not exist" (missing); 422 default branch; 404 on ComparisonMismatch; 429 | git_refs.rb:286-328 | refs.rs:340-389 | yes except 429 text | The 429 message is Rust's own (refs.rs:377-382 says so) because legacy passes through e.message |
| repos/get | path/verb/200, hidden repo 404 | repositories.rb:389-403 | gitvault-api/src/repos/mod.rs:74-80; repos/handlers.rs:77-96 | yes | |
| repos/get | repository_hash/full key order | serializer/repositories_dependency.rb:64-110,146-188,363-459,567-609 | repos/body.rs:224-337 | yes | |
| repos/get | `temp_clone_token` field | repositories.rb:407-413; serializer/repositories_dependency.rb:426-428 | absent in repos/body.rs (~:282) | **no** | |
| repos/get | `security_and_analysis` field | repositories.rb:417,2220-2224; serializer:592-594 | absent | **no** | conditional, so lower impact |
| repos/get | 404 doc url | operations/repos/get.yaml:14 | repos/mod.rs:137 (`/rest`) | **no** | systemic |
| repos/create-for-authenticated-user | path/201/messages/errors items | repositories.rb:442-538; serializer.rb:250-286 | repos/handlers.rs:163-206; repos/mod.rs:171-201 | yes | |
| repos/create-for-authenticated-user | 422 doc url | repositories.rb:536 | handlers.rs:169-171 (`/rest`) | **no** | systemic |
| repos/create-in-org | check order, 403, visibility message, errors | repositories.rb:548-720 | handlers.rs:223-268 | yes (doc url **no**) | |
| repos/update | PATCH+POST, body before access, default_branch error item order, Validation Failed | repositories.rb:885-1225 | handlers.rs:459-673 | yes (doc url **no**) | |
| repos/update | "You don't have permission to change the default branch." | repositories.rb:1166-1176 | missing from the handlers.rs:651-661 chain | **no** | |
| repos/get-content | paths, 302 trailing slash, empty repo / no-commit 404s with explicit /v3 docs, too-large 403, content_hash order | repository_contents.rb:102,529-545; app/repository_content_helpers.rb:17-34; serializer:1241-1405 | git_objects/mod.rs:90-92; git_objects/handlers.rs:510-592; git_objects/serial.rs:372-472 | yes | |
| repos/get-content | object-missing 404 doc url | repository_content_helpers.rb:35,53,103 | handlers.rs:532-533 (`/rest`) | **no** | systemic |
| repos/get-content | `html` media type | repository_contents.rb render path | handlers.rs:594-597 returns 415 | **no** | known gap (rendering not ported) |
| PUT contents | path, 201/200, {content,commit}, all messages | repository_contents.rb:126-256; serializer:1559-1574 | gitvault-api-contents/src/lib.rs:70; contents.rs:34-378 | yes (doc url **no**) | |
| PUT contents | when invalid-base64 is checked | repository_contents.rb:162,516-521 (decoded early only when `sha` is absent) | contents.rs:76 (always decoded first) | **no** | A stale sha plus bad base64 gives 409 in legacy and 422 in Rust |
| issues/create | path, 201 full, assignee+assignees 422, find_or_error errors, model errors | issues.rb:1040-1174,2571-2577 | gitvault-api-issues/src/lib.rs:100; issues.rs:179-248; error.rs:87-92 | yes | |
| issues/create, update, list | doc url | operation yaml; explicit at issues.rb:1835,1856,2576 | error.rs:71 (`/rest`) | **no** | systemic |
| issues/list | invalid `state` doc url | issues.rb:886-889 (`/v3/issues/#list-issues`) | issues.rs:58 (`/rest`) | **no** | |
| issues/update | PATCH+POST, state_reason messages | issues.rb:1229,1835,1855-1857 | lib.rs:101; issues.rs:311,318 | yes (doc url **no**) | |
| issue JSON | key order (incl. pull_request sub-object) | serializer/issues_dependency.rb:956-1085 | gitvault-api-issues/src/body.rs:131-203 | yes | `comments` is always 0 and timestamps are null (body.rs:301-304): values, not order |
| pulls/create | path, 201, issue+title 422, base/head errors | pulls.rb:221-413 | gitvault-api-pulls/src/lib.rs:169; handlers.rs:332-430 | yes | |
| pulls/create | `issue` param | pulls.rb:281,328-330 (used only when to_i > 0; error item carries `value`) | handlers.rs:336-341 (rejects any `issue`; no `value`) | **no** | |
| pulls/merge | PUT, already-merged 200 body, 405/409/403 statuses, protected-branch doc | pulls.rb:652-743 | lib.rs:176-179; handlers.rs:583-693 | yes | |
| pulls/merge | doc url for non-405 errors | operations/pulls/merge.yaml | handlers.rs:668-670 (only for 405) | **no** | |
| pull JSON | key order | serializer/pulls_dependency.rb:59-165 | gitvault-api-pulls/src/serial.rs:136-194 | yes | |
| checks/create | path, 201, 403 app-auth vs 404, max-runs 422, model errors, check_run key order | check_runs.rb:207-290; serializer/checks_dependency.rb:74-166 | gitvault-api-checks/src/lib.rs:124; checks.rs:31-384; serial.rs:171-204 | yes | |
| checks/create | validation order | check_runs.rb:217 (whole body) → :219 (commit) → :261 (find or create suite) | checks.rs:350 commit lookup before status/conclusion (351-352); started_at etc. parsed after suite creation (359,376-381) | **no** | A bad started_at still creates a check suite, then returns 422 |
| checks/create | "No commit found for SHA" doc | finders_dependency.rb:110-127 (`/rest/checks/runs#create-a-check-run`) | common.rs:57,258-264 (`/rest`) | **no** | |
| repos/create-webhook | path, 201, check order, invalid-name item order, errors array, repo_hook_hash order | repository_hooks.rb:103-144; serializer/hooks_dependency.rb:16-83 | gitvault-api-webhooks/src/lib.rs:180; handlers.rs:96-312; serial.rs:124-222 | yes | |
| repos/create-webhook | doc url | repository_hooks.rb:117,144 (`/rest/repos/webhooks#create-a-repository-webhook`) | serial.rs:115 (hard-coded `/rest`) | **no** | |
| repos/create-webhook | `config` key order | packages/webhooks/app/models/hook.rb:292-307 (insertion order) | serial.rs:173 (`sort_by` alphabetical) | **no** | |
| apps/create-installation-access-token | path, body validated before lookup, suspended 403, explicit doc, 201 key order | integrations.rb:161-217,976-988; serializer/integrations_dependency.rb:12-44 | gitvault-api-apps/src/lib.rs:178; handlers.rs:245-382 | yes | |
| users/get-by-username | rewrite to /user/:id, 404 doc `/rest`, user_hash order | users.rb:230; serializer/user_dependency.rb:17-249 | rewrite/rules.rs:443; gitvault-api-accounts/src/lib.rs:96; body.rs:69-160 | yes | |
| gists/create | path, 201, model 422 with `/v3/gists/#create-a-gist`, gist_hash order | gists.rb:105-143; serializer/gists_dependency.rb:41-90 | gitvault-api-gists/src/lib.rs:81; handlers.rs:464-469; body.rs:204-235 | yes | |
| gists/create | access check before body | gists.rb:114-121 | handlers.rs:452-453 (parse_body first) | **no** | anonymous caller with bad JSON: legacy 401, Rust 400 |
| gists/create | OpenAPI request validation | gists.rb:121 (receive_with_openapi); operations/gists/create.yaml:20-55 | none | **no** | `{}`: legacy 422 "Invalid request.\n\n…", Rust 422 "Validation Failed" + errors |
| repos/update-branch-protection | path, guard order and messages, 200 protected_branch_hash order, 422 string errors | repository_branches.rb:277-303,1355-1395 | gitvault-api-protection/src/handlers.rs:216-506; views.rs:137-238 | yes | |
| repos/update-branch-protection | doc url | operations/.../update-branch-protection.yaml:18 | serial.rs:145 (`/rest`) | **no** | systemic |

### Confirmed mismatches, ranked by user impact

1. **Per-operation `documentation_url` missing (systemic).** Affected: refs, repos get/create/update, contents get/PUT, issues, pulls create (merge for non-405 errors), checks, webhooks, protection, gists. Almost every handler error body is affected.
   **Fix:** add a per-route default doc path, for example a layer that puts `OperationDoc(&'static str)` into request extensions. Every crate's error renderer (ApiError::render, RError, Fail, webhooks/protection/gists/issues/checks/pulls renderers) uses it when `documentation_path` is None, and an explicit path still wins. Keep `/rest` for IGNORE_REASONS operations, for ambiguous multi-op routes (users/get) and for errors raised before the handler (auth). Fix `tests/refs_api.rs:192` and `docs/parity/branch-protection.md:120` to match.
2. **checks/create validation order causes a side effect.** A bad body can still create a check suite. **Fix:** parse and validate every field first, then look up the commit, then find or create the suite (checks.rs:350-381).
3. **repos/get omits `temp_clone_token`.** **Fix:** emit it after `permissions` in repos/body.rs: `""` for public repos, a token for private repos the caller can read, null for anonymous callers.
4. **gists/create lacks OpenAPI body validation.** **Fix:** validate against operations/gists/create.yaml (`files` required object, `content` string, `public` bool or "true"/"false"). On failure return 422 `Invalid request.\n\n<lines>`.
5. **gists/create parses the body before checking access.** **Fix:** call `authz::writer` before `parse_body` (handlers.rs:452-453), as update does at :486-487.
6. **refs create/update skip the schema's sha length check.** **Fix:** port the `git-ref.json` minLength/maxLength 40 check as an `invalid_request(...)` with the json_schema gem's message, before sha_param.
7. **PUT contents decodes base64 too early.** **Fix:** decode at contents.rs:76 only when `sha` is absent. Otherwise decode just before building the tree change.
8. **pulls/create mishandles the `issue` param.** **Fix:** act on it only when Ruby to_i > 0, otherwise ignore it. Add `value` before `resource` in the error item.
9. **pulls/merge sets its doc only for 405.** Covered by fix 1.
10. **issues/list invalid `state` doc.** **Fix:** use `/v3/issues/#list-issues`.
11. **repos/update is missing the "You don't have permission to change the default branch." 422.** **Fix:** add the can_switch_default_branch check to the handlers.rs:651-661 chain.
12. **Webhook `config` keys come out sorted.** **Fix:** keep insertion order (IndexMap) and drop the sort at serial.rs:173.
13. **repos/get omits `security_and_analysis`.** Record it as a known gap until security features are modelled.
14. **delete-ref 429 text.** The legacy message passes through from the replication layer and cannot be reproduced exactly. Already documented in refs.rs.

### Fully matching
- **Everything matches:** apps/create-installation-access-token, users/get-by-username.
- **Everything except the doc url (fix 1) matches:** git/update-ref (also has the sha schema item, fix 6), git/delete-ref, repos/create-in-org, issues/create, issues/update, pulls/merge, repos/update-branch-protection.
- **Every endpoint:** paths, verbs and rewrite mapping, success codes, error-body key order (message, errors?, documentation_url, status-as-string), `errors` item shapes and the response key order of each serializer that was checked.

---

## 4. Tests

- **Runs** (verified on `fa730cb`, `CARGO_TARGET_DIR` isolated):
  - `cargo test --workspace --no-fail-fast`: exit 0. 1,617 passed, 0 failed, 52 ignored, across 221 test binaries.
  - `cargo clippy --workspace --all-targets -- -D warnings`: exit 0, no warnings.

- **Ignored suites:** all 49 MySQL tests across the `gitvault-store-mysql*` crates, plus `crates/core/gitvault-setup/tests/mysql_integration.rs`. They need `GITVAULT_TEST_MYSQL_URL`.
  - No MySQL or docker is installed on this host, and the repo has no CI, so these tests have never run.
  - 34 of them are a bare `#[ignore]` with no reason.
  - Fix: a CI job with a MySQL 8 service, and `#[ignore = "..."]` everywhere.
- **Tests without assertions:** a scan of test bodies for assert/unwrap/matches found 20 candidates. All are false positives:
  - helper-asserting tests (`gitvault-git/src/rev.rs:56-125`);
  - compile-time trait checks (`gitvault-api-timeline/tests/api.rs:500`);
  - `.unwrap()`-as-assertion (`gitvault-core/src/tests_service.rs:311,331`);
  - `route_parity.rs:293`, which asserts inside `check()`.
- **Gaps in error-path coverage:**
  - Repos has no test with a narrowing credential (1.1).
  - No crate tests the fine-grained/app permission mapping beyond refs (1.2).
  - These crates have the fewest tests: gitvault-server (3), gitvault-git-write (5), gitvault-api-wikis (5), gitvault-api-billing/-discussions/-admin (6), gitvault-api-webhooks/-projects/-search (8).
- `[medium]` **The route parity test is weaker than its name** (`crates/api/gitvault-api/tests/route_parity.rs`; verified by an independent extraction):
  - It scans only `crates/api/gitvault-api/src` (`:18`). That is 40 verb-routes, so the 464 routes in the other 27 crates are never checked.
  - It checks one direction only, Rust ⊆ legacy (`:276-284`). The 1,461 missing legacy routes pass.
  - Splat sample values (`{*x}` becomes `a/b`) combined with legacy greedy `*` (`:258-264`) let any GET under `branches/...` or `commits/...` match.
  - Routes built with `any()`/`on()`, or from method routers held in variables, are skipped silently (`:238-250`).
  - What it cannot see: the mounted get-commit handler answers 404 for `commits/*/{pulls,branches-where-head,check-runs,check-suites,comments}` (`crates/api/gitvault-api/src/git_objects/handlers.rs:426-427`), and the test still passes.
  - `assert!(!ours.is_empty())` (`:274`) does stop a run with zero routes from passing.
  - **Fix:**
    - Scan every endpoint crate.
    - Add a coverage report (legacy → Rust), with a checked-in allow-list of known gaps that may only shrink.
    - Make the splat sample values distinctive, and fail on routes that can't be parsed.
- **Legacy route fixture** (`tools/legacy-routes/legacy_routes.tsv`): an independent extractor reproduced all 2,244 rows exactly, including the 12 rows from the 8 `%r{}` definitions and the subdirectories. The only gap is that the 221 Twirp services mounted in `internal/twirp.rb:77+` are not expanded, which the tool's README already documents.

---

## 5. Duplication and drift

| What | Copies | Fix |
|---|---|---|
| Dev seeding | `crates/api/gitvault-server/src/dev_seed.rs` (user `dev`, repo `dev/hello`, `repo` scope, no expiry) and `crates/core/gitvault-setup/src/dev.rs` (legacy `monalisa`/`octo-org`/`hello-world`, all grantable scopes, 1-year expiry). They create different users, scopes and expiries. | Keep `gitvault-setup::dev` and have the server call it. |
| `placeholders(n)` | 7 crates: store-mysql `protection.rs:151`, -repos `ruleset.rs:427`, -checks `lib.rs:91`, -issues `lib.rs:38` (joins with `","`), -webhooks `hooks.rs:188`, -notify, -jobs | One helper in a shared `gitvault-store-mysql-common`. |
| Path component validation (`.git`, NTFS/HFS aliases) | `gitvault-api-contents/src/common.rs:225-250` and `gitvault-gists/src/validation.rs:232-241` | Move it into `gitvault-core` or `gitvault-git`. |
| `link_header` | 4 copies: `gitvault-api/src/refs.rs:602`, `git_objects/handlers.rs:190`, `repos/mod.rs:378`, `gitvault-api-packages/src/query.rs:114` | Use the platform pagination helper. |
| Error rendering and `documentation_url` | At least 8 per-crate error types with different defaults (section 3, systemic finding) | One `ApiError` with a per-route operation-doc extension. |
| `deliver_authorization_error!` (401/403/404 choice) | issues `access.rs:52-77`, pulls `common.rs:55-75`, checks `common.rs:220-240`, repos `handlers.rs:115-121` | Use one shared function. |
| Branch protection DDL | `crates/adapters/gitvault-store-mysql/schemas/branch_protections/` duplicates `schemas/repositories` and `schemas/iam_abilities`. `required_deployments` exists only in the crate-local copy. | Delete the copy and move `required_deployments` into `schemas/repositories`. |
| SSH key parsing | `gitvault-repo-admin/src/ssh_key.rs` and `deploy_key.rs` each compute fingerprints (`ssh_key.rs:91`, `deploy_key.rs:57`) | Have deploy keys reuse `ssh_key`. |
| Stale comments | `dev_seed.rs:10-11` ("no object-write API yet") | Update. |

License detection: only one implementation exists (`gitvault-api-archives/src/memory.rs`, in-memory only), so there is nothing duplicated.
