# Git transports (SSH, smart HTTP, git-daemon, gitauth, hooks, LFS)

Coverage in Rust: **partial**. Smart HTTP (clone/fetch/push) exists as a library crate with a careful push path, but it is not mounted by any binary. SSH, `git://`, LFS, SSH key auth, legacy custom pre-receive environments and post-push processing are absent.

## Legacy architecture

Most of the git front end is **not Ruby**. The Rails repo holds the authorization service and the push hooks that the front-end proxies call. The proxies and daemons are vendored binaries started from `Procfile`:

| Process (`Procfile`) | Launcher | What it is |
|---|---|---|
| `babeld` (`Procfile:18`) | `script/babeld-server` (runs `vendor/babeld/babeld`, `:172`) | Front-door proxy for **SSH, smart HTTP and git://**. Flags `--ssh-port`, `--http-port`, `--git-port`, `--ssh-host-key-file`, `--gitauth-port`, `--git-daemon-port`, `--git-http-daemon-port` (`script/babeld-server:22-47`, `:73-104`). Authenticates and authorizes each request by calling gitauth, then routes to the git daemons. |
| `git-daemon` (`Procfile:10`) | `script/git-daemon-server` (port 9418, runs `script/launch-git-daemon` with `vendor/git-core`, `:28-48`) | Back-end git daemon. Configures the `librarian` filter process (`:42`). |
| `gitrpcd1..5` (`Procfile:11-15`) | `script/gitrpcd-server` → `script/launch-gitrpcd` | Storage-node daemons (DGit/Spokes replicas), with git, HTTP and ernicorn ports. Refs live here (`/work/rust/docs/fundamentals/01-ref-update-transaction.md:10`). Ruby client: `vendor/gitrpc` (199 `.rb` files). |
| `spokesd` (`Procfile`) | `script/spokesd-server` | Replica placement and routing service (own MySQL DB). |
| `gitauth` (`Procfile:16`) | `script/gitauth-server` → `script/unicorn-server ./gitauth.ru` | Rails-booted Rack app that answers babeld. |
| `lfs-server` (`Procfile:21`) | `script/lfs-server` (vendored Go server, own `gitvault_lfs` MySQL DB, migrations in `vendor/lfs-server/migrations`) | Git LFS object storage. Calls the monolith's internal LFS API. |
| `codeload` (`Procfile:17`) | `script/codeload-server` | Archive downloads (tarball/zipball); see `gitvault-api-archives` for the REST side. |

### gitauth (`gitauth.ru`, 124 lines)

- Boots Rails with `ENV["GITAUTH"]="1"` (`gitauth.ru:6`), adds stats, request id, Pinglish `/_ping`, tenant selection, `PermissionCache`, and runs `GitVault::RepoPermissions` (`gitauth.ru:104-106`). Warmup posts to `/_gitauth` (`:111`).
- `lib/github/repo_permissions.rb` (1,676 lines), dispatch in `self.call` (`:82`) by path:
  - `/_gitauth` (`:135`) → `handle_request` (`:496`). Params `action` (read/write or a special action), `proto` (`ssh` if no password, else `http`, `:509`). Special actions (`:575-640`):
    - `verify-key`: map an SSH public key to an actor (also cached by babeld).
    - `verification-token`: `ssh git@host verify`.
    - `git-lfs-authenticate`: issue an LFS token over SSH (`lib/git_auth/git_lfs.rb`, 80 lines; upload tokens last 6 hours, download tokens 10 minutes, `git_lfs.rb:15-18`).
    - default: `GitAuth::Access.new(...).verify` (`lib/git_auth/access.rb`, 536 lines), with a result cache (`fetch_cached_result`, `:647`). Returns routes to the replicas, stats, audit-log kvs, `commit_refs_pack_ctx`, `postrx_hook_ctx`, `object_format`.
  - `/_password_auth` (`:140`, enterprise password auth, `:209`).
  - `/_commit_refs` (`:149`, `:332`) → `GitAuth::CommitRefs` (`lib/git_auth/commit_refs.rb`, 569 lines): the server-side push decision (policies, protections, rulesets, custom hooks) run from the babeld/spokes push pipeline.
  - `/_commit_refs_rules`, `/_commit_refs_update_refs`, `/_commit_refs_post_push` (`:165`; `commit_refs_rules.rb` 459, `commit_refs_update_refs.rb` 145, `commit_refs_post_push.rb` 151 lines): split phases of the same pipeline. Post-push publishes the push event and enqueues `RepositoryPushJobTrigger` (`commit_refs_post_push.rb:107`, `:130-139`), which fans out to push jobs, webhooks, notifications, etc.
  - `/_hello_world` (`:188`).
- `lib/git_auth/` has 42 `.rb` files (5,647 lines), including `pipeline/` (12 files: authentication methods: password/token/SSH key/SSH certificate), `ssh_key.rb` + `ssh_key/` (deploy keys, OAuth-authorized keys), `ssh_certificate_authority.rb` (471 lines, org SSH CAs), `ssh_login_parser.rb`, `conditional_access_dependency.rb` (SAML/OAP/IP allow-list checks, feature-flagged), `gist.rb` (gist remotes), `push_notices.rb`, `hydro_publisher.rb`.
- Request timeout for gitauth is 130 s vs 15 s for web (fundamentals 05, line 4/10).

### Hooks

- `git-hooks/` contains only `testenv/demo-script.rb`. Hooks are not installed as git hook files; the push pipeline calls back into gitauth instead.
- Custom pre-receive hooks (GHES feature): models `packages/enterprise/app/models/pre_receive_hook.rb`, `pre_receive_hook_target.rb`, `pre_receive_environment.rb`, `pre_receive_hook/repository_filter.rb`; runner `lib/github/githooks/` (`pre_receive_custom_hooks.rb`, `pre_receive_env_cli.rb`, `hook_context.rb`, `push_context.rb`); `lib/github/pre_receive_hook_entry.rb`; REST `app/api/admin/pre_receive_hooks.rb`, `app/api/organization_pre_receive_hooks.rb`, `app/api/repository_pre_receive_hooks.rb`, `app/api/internal/pre_receive_hooks.rb` (`POST /internal/pre-receive-hooks/:id/errors`). Repository-level check: `Repository#check_custom_hooks` (`packages/refs/app/models/repository/refs_dependency.rb`, as cited by Rust `hooks.rs:3`).
- `packages/repository_hooks/app/jobs/hydro_repository_hooks_on_push_job.rb`: push-time event publication.

### git-bin (`git-bin/`, 17 commands + README)

Server-side git extensions run via `Repository#git_command` (`git-bin/README.md`): `git-condense-diff`, `git-best-merge-base`, `git-bare-merge-helper`, `git-distinct-commits`, `git-fetch-commits`, `git-network-fetch`, `git-find-lfs-objects`, `git-find-object`, `git-language-project-stats`, `git-last-fsck`, `git-prune-refs`, `git-repair`, `git-size--lib`, `git-size-forks`, `git-analyze-pr-history`, `git-branch-base-old`, `git-fake-signature`. These are maintenance and helper tools, not transports.

### LFS

- Public batch API in the monolith: `app/api/lfs.rb` (617 lines): `POST /lfs/:owner/:repo/objects/batch` (`:75`), `GET .../objects/:oid/verify_url` (`:228`), `POST .../objects/:oid/confirm` (`:265`), `GET .../_ping` (`:304`).
- Internal API for the Go lfs-server: `app/api/internal/lfs.rb` (351 lines): `/internal/lfs/auth` (`:47`), `/internal/lfs/users` (`:83`), `/internal/lfs/verify` (`:114`), `/internal/lfs/download-urls` (`:155`); `app/api/internal/storage_lfs.rb` (`/internal/storage/lfs/:repository_id/objects/:oid` GET/POST/verify, `:11-42`); `app/api/internal/storage_raw_lfs.rb`.
- Enable/disable: `app/api/repository_lfs.rb` (`PUT/DELETE /repositories/:id/lfs`, `:8`, `:28`).
- SSH auth: `git-lfs-authenticate` action above.

## Rust

### `crates/adapters/gitvault-git` (3,816 lines incl. tests)

Git CLI adapter. `runner.rs` (`GitRunner`, scrubbed environment), `refs.rs` (CAS `update-ref`), `objects/`, `compare.rs`, `merge.rs`, `rev.rs`, and `hooks.rs`:
- `ScriptHooks` (`hooks.rs:41`, `new` at `:48`): implements the core `PreReceiveHooks` port by running executables in `<root>/<repo_id>/` with `"<old> <new> <ref>\n"` on stdin, a timeout, 64 KiB output cap (`:37`), minimal env. Deliberate differences documented at `hooks.rs:11-19` (exit 127 rejects; legacy treats it as pass). This replaces `check_custom_hooks`, not the GHES pre-receive environment/target model.

### `crates/adapters/gitvault-git-transport` (1,253 lines)

- `pkt.rs`: pkt-line read/write, side-band (`write_sideband` `:60`, `PktReader` `:71`).
- `receive.rs`: receive-pack request parsing (commands, capabilities, pack; `ReceiveRequest` `:41`, `atomic` `:142`, `report_status` `:147`, `sideband` `:151`) and report-status encoding (`Report::encode` `:197`).
- `transport.rs`: `GitTransport` (`:65`): `advertise` (`:82`) for upload-pack/receive-pack via `--stateless-rpc --advertise-refs`, `upload_pack` (`:107`) with protocol v0 and v2 (`wants_v2` `:60`, `valid_protocol_header` `:53`), `quarantine` (`:128`).
- `quarantine.rs`: `Quarantine` (`:37`): `unpack` (`:89`), connectivity check `missing` (`:101`), `migrate` (`:120`). Refs never move here; updates go through `gitvault_core::service::UpdateRefService`.

### `crates/api/gitvault-git-http` (1,776 lines incl. 545 lines of tests)

Smart HTTP routes (`routes.rs:30-36`): `GET /{owner}/{repo}/info/refs`, `POST .../git-upload-pack`, `POST .../git-receive-pack` (`.git` optional). Gzip request bodies (`routes.rs:153-165`), body size cap (default 512 MiB, `lib.rs:76-86`), buffered in memory.
- `access.rs`: Basic credentials with token as password or as login (`parse_credentials` `:85`), `authenticate` (`:171`), `check` (`:186`), legacy messages and status codes (`:12-23`, constants `:40-46`). Explicitly not ported (`access.rs:25-28`): private mode, suspended users, email verification, spammy/disabled/DMCA/country-blocked repos, IP allow lists, SAML, OAuth app policies, deploy keys, fork maintainers, temporary clone tokens.
- `policy.rs`: `precheck` (`:61`, name policies from `RefUpdatesPolicy#check_normal_repo`) and `rejection` (`:118`, maps `ServiceError` to legacy `ng` reasons and `remote:` text). Not ported (`policy.rs:11-13`): private email policy GH007, branch-rename-in-progress, svn, fork maintainer access.
- `push.rs`: quarantine → precheck → dry run through `UpdateRefService` → atomic handling → migrate → apply each update with history + outbox (`push.rs:1-25`), under an in-process per-repo lock (`routes.rs:25`, `:220-223`). Each update emits `OutboxPayload::RefUpdated` (`crates/core/gitvault-core/src/service.rs:129`, `outbox.rs:70`).
- `GitHttpBackend` trait (`lib.rs:91-123`) abstracts locator, refs, transaction, reconcile queue, authn/authz, protections, hooks, rulesets, status checks.

**Not wired**: no crate depends on `gitvault-git-http` except itself (grep for `gitvault_git_http` outside the crate returns nothing), and `crates/api/gitvault-server/Cargo.toml` depends only on `gitvault-api`, `gitvault-git`, `gitvault-core`, `gitvault-auth`, `gitvault-repos`. It is exercised only by `tests/git_http.rs`.

### `crates/adapters/gitvault-git-write` (465 lines)

Object writes for the REST git-data endpoints (blobs, trees, commits, tags, merges). Not a transport, listed for completeness.

### Absent

- SSH: no SSH server or crate (`grep -i 'russh|\bssh\b'` hits only key parsing/validation in `crates/domain/gitvault-repo-admin/src/ssh_key.rs` and `deploy_key.rs`).
- `git://` daemon: nothing (`git-daemon|9418` no hits).
- LFS: no batch API, no internal LFS API, no storage. `lfs` appears only in billing plan/usage code (`gitvault-billing/src/plan.rs`, `gitvault-billing-usage`).
- gitauth-compatible endpoints (`/_gitauth`, `/_commit_refs*`), if babeld were kept: nothing.
- Post-push fan-out equal to `RepositoryPushJobTrigger` (push event, webhooks `push`, notifications, PR synchronize, Actions triggers): only the `RefUpdated` outbox row exists; consumers beyond webhooks are not built (see `jobs.md`, `webhook-delivery.md`).
- Replication/DGit three-phase commit: README "Not yet built" says `gitvault-git` is single-host.

## What is needed

1. **Decide the front door**: keep babeld (then implement `/_gitauth` + `/_commit_refs*` compatible endpoints in Rust over the same `UpdateRefService`) or replace it (then Rust must serve SSH, HTTP and git:// directly). The current smart HTTP crate assumes the second option.
2. **Mount smart HTTP** in a binary (`gitvault-server` or a separate git host) with production adapters for every `GitHttpBackend` associated type (MySQL `Transactional`, `MysqlReconcileQueue`, credential store, rulesets store, a real `StatusCheckOracle`).
3. **Streaming**: requests and responses are fully buffered (`lib.rs:75-76`); large clones/pushes need streaming pack I/O and backpressure.
4. **Multi-process locking**: the per-repo push lock is in-process (`routes.rs:25`); with more than one replica a distributed lock (or relying solely on CAS) is needed.
5. **Port the missing access checks** listed in `access.rs:25-28` and `policy.rs:11-13`, especially deploy keys, suspended users, disabled/DMCA repos, IP allow lists, SAML/OAP, fine-grained and installation tokens.
6. **SSH transport**: SSH server (e.g. `russh`), host keys from config/secret store, public-key lookup (user keys, deploy keys, OAuth-authorized keys, SSH certificate authorities: `lib/git_auth/ssh_key*`, `ssh_certificate_authority.rb`), `git-upload-pack`/`git-receive-pack`/`git-upload-archive` command parsing, `verify` and `git-lfs-authenticate` commands.
7. **git:// read-only daemon** for public repos (or a decision to drop it).
8. **LFS**: batch API (`app/api/lfs.rb`), verify/confirm, token issuance (HTTP and SSH; 6 h upload / 10 min download), object storage (S3-like) and the `gitvault_lfs` schema, LFS enable/disable REST endpoints, LFS billing/quotas (bandwidth and storage in `gitvault-billing`).
9. **Post-push processing**: outbox consumers for push events (webhooks `push`/`create`/`delete`, PR synchronize, Actions `push` triggers, notifications, search indexing, code scanning).
10. **Custom pre-receive environments** (GHES: per-hook environment images, targets by org/repo, enforcement) if enterprise parity is required; `ScriptHooks` only covers a local executable directory.
11. **Gist and wiki remotes** (`lib/git_auth/gist.rb`, `*.wiki.git`): routing for non-repository git paths.
12. **git-bin equivalents** where the API needs them (most already exist in `gitvault-git` `compare.rs` / `merge.rs`; maintenance tools like `git-repair`, `git-last-fsck`, `git-prune-refs` belong to an ops/maintenance job set).

## Dependencies

- Persistent stores and production auth wiring (README "Not yet built").
- Replication/storage topology decision (fundamentals 01, 02): single-host `gitvault-git` vs DGit replicas.
- Outbox consumers and job runtime (`jobs.md`) for post-push work.
- Rate limiting for git operations (legacy throttles in babeld/gitauth; see `rate-limiting.md`).
- Configuration for host keys, ports and LFS storage credentials (`configuration.md`).
