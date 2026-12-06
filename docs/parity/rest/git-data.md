# REST gap inventory: git-data

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **35**
- ported+mounted: 14
- partial (mounted): 0
- ported-unmounted: 4
- partial (unmounted): 0
- missing: 17

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/git` | `/repositories/:repository_id/git` | git.rb:7 | missing | - |
| GET | `/repos/{owner}/{repo}/git/blobs/:sha` | `/repositories/:repository_id/git/blobs/:sha` | git_blobs.rb:11 | ported+mounted | crates/api/gitvault-api/src/git_objects/mod.rs:84 |
| POST | `/repos/{owner}/{repo}/git/blobs` | `/repositories/:repository_id/git/blobs` | git_blobs.rb:37 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:72 |
| GET | `/repos/{owner}/{repo}/git/commits/:commit_id` | `/repositories/:repository_id/git/commits/:commit_id` | git_commits.rb:9 | ported+mounted | crates/api/gitvault-api/src/git_objects/mod.rs:80 |
| POST | `/repos/{owner}/{repo}/git/commits` | `/repositories/:repository_id/git/commits` | git_commits.rb:28 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:76 |
| GET | `/repos/{owner}/{repo}/git/refs/*` | `/repositories/:repository_id/git/refs/*` | git_refs.rb:76 | ported+mounted | crates/api/gitvault-api/src/lib.rs:148 |
| GET | `/repos/{owner}/{repo}/git/ref/*` | `/repositories/:repository_id/git/ref/*` | git_refs.rb:101 | ported+mounted | crates/api/gitvault-api/src/lib.rs:157 |
| GET | `/repos/{owner}/{repo}/git/matching-refs/*` | `/repositories/:repository_id/git/matching-refs/*` | git_refs.rb:119 | ported+mounted | crates/api/gitvault-api/src/lib.rs:162 |
| GET | `/repos/{owner}/{repo}/git/refs` | `/repositories/:repository_id/git/refs` | git_refs.rb:135 | ported+mounted | crates/api/gitvault-api/src/lib.rs:143 |
| GET | `/repos/{owner}/{repo}/git/extract-ref/*` | `/repositories/:repository_id/git/extract-ref/*` | git_refs.rb:155 | ported+mounted | crates/api/gitvault-api/src/lib.rs:171 |
| POST | `/repos/{owner}/{repo}/git/refs` | `/repositories/:repository_id/git/refs` | git_refs.rb:175 | ported+mounted | crates/api/gitvault-api/src/lib.rs:143 |
| PATCH | `/repos/{owner}/{repo}/git/refs/*` | `/repositories/:repository_id/git/refs/*` | git_refs.rb:217 | ported+mounted | crates/api/gitvault-api/src/lib.rs:148 |
| POST | `/repos/{owner}/{repo}/git/refs/*` | `/repositories/:repository_id/git/refs/*` | git_refs.rb:217 | ported+mounted | crates/api/gitvault-api/src/lib.rs:148 |
| PUT | `/repos/{owner}/{repo}/git/refs/*` | `/repositories/:repository_id/git/refs/*` | git_refs.rb:217 | ported+mounted | crates/api/gitvault-api/src/lib.rs:148 |
| DELETE | `/repos/{owner}/{repo}/git/refs/*` | `/repositories/:repository_id/git/refs/*` | git_refs.rb:286 | ported+mounted | crates/api/gitvault-api/src/lib.rs:148 |
| GET | `/repos/{owner}/{repo}/git/tags/:tag_id` | `/repositories/:repository_id/git/tags/:tag_id` | git_tags.rb:9 | ported+mounted | crates/api/gitvault-api/src/git_objects/mod.rs:86 |
| POST | `/repos/{owner}/{repo}/git/tags` | `/repositories/:repository_id/git/tags` | git_tags.rb:27 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:78 |
| GET | `/repos/{owner}/{repo}/git/trees/*` | `/repositories/:repository_id/git/trees/*` | git_trees.rb:37 | ported+mounted | crates/api/gitvault-api/src/git_objects/mod.rs:82 |
| GET | `/repos/{owner}/{repo}/git/tree-file-list/*` | `/repositories/:repository_id/git/tree-file-list/*` | git_trees.rb:96 | missing | - |
| POST | `/repos/{owner}/{repo}/git/trees` | `/repositories/:repository_id/git/trees` | git_trees.rb:130 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:74 |
| POST | `same` | `/internal/lfs/auth` | internal/lfs.rb:47 | missing | - |
| POST | `same` | `/internal/lfs/users` | internal/lfs.rb:83 | missing | - |
| POST | `same` | `/internal/lfs/verify` | internal/lfs.rb:114 | missing | - |
| POST | `same` | `/internal/lfs/download-urls` | internal/lfs.rb:155 | missing | - |
| GET | `same` | `/internal/storage/lfs/:repository_id/objects/:oid` | internal/storage_lfs.rb:11 | missing | - |
| POST | `same` | `/internal/storage/lfs/:repository_id/objects/:oid` | internal/storage_lfs.rb:29 | missing | - |
| POST | `same` | `/internal/storage/lfs/:repository_id/objects/:oid/verify` | internal/storage_lfs.rb:42 | missing | - |
| GET | `same` | `/internal/storage/raw_lfs/:user/:repo/?*` | internal/storage_raw_lfs.rb:16 | missing | - |
| POST | `same` | `/lfs/:owner/:repo/objects/batch` | lfs.rb:75 | missing | - |
| GET | `same` | `/lfs/:owner/:repo/objects/:oid/verify_url` | lfs.rb:228 | missing | - |
| POST | `same` | `/lfs/:owner/:repo/objects/:oid/confirm` | lfs.rb:265 | missing | - |
| GET | `same` | `/lfs/:owner/:repo/_ping` | lfs.rb:304 | missing | - |
| PATCH | `/repos/{owner}/{repo}/import/lfs` | `/repositories/:repository_id/import/lfs` | porter.rb:120 | missing | - |
| PUT | `/repos/{owner}/{repo}/lfs` | `/repositories/:repository_id/lfs` | repository_lfs.rb:8 | missing | - |
| DELETE | `/repos/{owner}/{repo}/lfs` | `/repositories/:repository_id/lfs` | repository_lfs.rb:28 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### internal/lfs.rb (4 missing)

- **POST /internal/lfs/auth**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/lfs.rb:47-69`)
- **POST /internal/lfs/users**: op `:internal`; statuses 400; errors 400 "Too many ids: #{user_ids.size}/#{key_ids.size}"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/internal/lfs.rb:83-112`)
- **POST /internal/lfs/verify**: op `:internal`; statuses 400; errors 400 "No valid repository"; 400 "No valid LFS object IDs"; writes `log_data.update(`; no instrumentation/webhook/job call in the handler body (`app/api/internal/lfs.rb:114-153`)
- **POST /internal/lfs/download-urls**: op `:internal`; access `get_media_blob`; statuses 400/404; errors 404 "No valid repository"; 400 "No valid LFS object IDs"; 404 "No LFS objects found"; no instrumentation/webhook/job call in the handler body (`app/api/internal/lfs.rb:155-191`)

### lfs.rb (4 missing)

- **POST /lfs/:owner/:repo/objects/batch**: op `:ignored`; access `create_media_blob`, `get_media_blob`; guards `ensure_budget_remaining!`; statuses 413/422; errors 422 "Invalid operation: #{@json_body["; 422 "No objects specified."; 413 "More than #{Media::Blob::BATCH_LIMIT} objects specified."; no instrumentation/webhook/job call in the handler body (`app/api/lfs.rb:75-114`)
- **GET /lfs/:owner/:repo/objects/:oid/verify_url**: op `:ignored`; access `create_media_blob`; validation `verify_url`, `verify_token`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/lfs.rb:228-262`)
- **POST /lfs/:owner/:repo/objects/:oid/confirm**: op `:ignored`; access `create_media_blob`; statuses 204/404/422; side effects metric `GitVault.dogstats.histogram` (`app/api/lfs.rb:265-301`)
- **GET /lfs/:owner/:repo/_ping**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/lfs.rb:304-307`)

### internal/storage_lfs.rb (3 missing)

- **GET /internal/storage/lfs/:repository_id/objects/:oid**: op `:internal`; access `get_media_blob`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_lfs.rb:11-27`)
- **POST /internal/storage/lfs/:repository_id/objects/:oid**: op `:internal`; access `create_media_blob`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_lfs.rb:29-40`)
- **POST /internal/storage/lfs/:repository_id/objects/:oid/verify**: op `:internal`; access `create_media_blob`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_lfs.rb:42-51`)

### repository_lfs.rb (2 missing)

- **PUT /repositories/:repository_id/lfs**: op `repos/enable-lfs-for-repo`; access `manage_lfs_for_repo`; looks up `find_repo!`; statuses 202/403; errors 403 "Git LFS support not enabled because Git LFS is globally disabled."; 403 "Git LFS support not enabled because Git LFS is disabled for #{repo.owner.login_for_api}."; no instrumentation/webhook/job call in the handler body; flags/conditions `git_lfs_config_enabled?` (`app/api/repository_lfs.rb:8-25`)
- **DELETE /repositories/:repository_id/lfs**: op `repos/disable-lfs-for-repo`; access `manage_lfs_for_repo`; looks up `find_repo!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/repository_lfs.rb:28-37`)

### git.rb (1 missing)

- **GET /repositories/:repository_id/git**: op `:internal`; access `git_poll`; looks up `find_repo!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/git.rb:7-17`)

### git_trees.rb (1 missing)

- **GET /repositories/:repository_id/git/tree-file-list/***: op `:internal`; access `get_tree`; looks up `find_repo!`; guards `ensure_repo_content!`; statuses 404/422; errors 422 "Invalid object requested. SHA must identify a commit or a tree."; no instrumentation/webhook/job call in the handler body (`app/api/git_trees.rb:96-127`)

### internal/storage_raw_lfs.rb (1 missing)

- **GET /internal/storage/raw_lfs/:user/:repo/?***: op `:internal`; access `get_media_blob`; statuses 200/404; errors 404 "invalid ref from #{GitVault::JSON.encode @raw_full_path}"; 404 "blob: #{blob.inspect}"; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_raw_lfs.rb:16-39`)

### porter.rb (1 missing)

- **PATCH /repositories/:repository_id/import/lfs**: op `migrations/set-lfs-preference`; access `manage_import_writer`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200; writes `response = porter.set_lfs_preference(data)`; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:120-143`)

