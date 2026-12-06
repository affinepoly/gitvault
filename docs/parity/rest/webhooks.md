# REST gap inventory: webhooks

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **39**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 28
- partial (unmounted): 0
- missing: 11

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| POST | `same` | `/internal/pre-receive-hooks/:pre_receive_hook_id/errors` | internal/pre_receive_hooks.rb:11 | missing | - |
| GET | `/orgs/{org}/hooks` | `/organizations/:organization_id/hooks` | organization_hooks.rb:8 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:211 |
| GET | `/orgs/{org}/hooks/:hook_id` | `/organizations/:organization_id/hooks/:hook_id` | organization_hooks.rb:19 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:213 |
| POST | `/orgs/{org}/hooks/:hook_id/pings` | `/organizations/:organization_id/hooks/:hook_id/pings` | organization_hooks.rb:30 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:223 |
| POST | `/orgs/{org}/hooks` | `/organizations/:organization_id/hooks` | organization_hooks.rb:44 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:211 |
| PATCH | `/orgs/{org}/hooks/:hook_id` | `/organizations/:organization_id/hooks/:hook_id` | organization_hooks.rb:88 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:213 |
| PATCH | `/orgs/{org}/hooks/:hook_id/config` | `/organizations/:organization_id/hooks/:hook_id/config` | organization_hooks.rb:120 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:218 |
| POST | `/orgs/{org}/hooks/:hook_id/config` | `/organizations/:organization_id/hooks/:hook_id/config` | organization_hooks.rb:120 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:218 |
| GET | `/orgs/{org}/hooks/:hook_id/config` | `/organizations/:organization_id/hooks/:hook_id/config` | organization_hooks.rb:140 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:218 |
| DELETE | `/orgs/{org}/hooks/:hook_id` | `/organizations/:organization_id/hooks/:hook_id` | organization_hooks.rb:152 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:213 |
| GET | `/orgs/{org}/hooks/:hook_id/deliveries` | `/organizations/:organization_id/hooks/:hook_id/deliveries` | organization_hooks.rb:176 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:225 |
| GET | `/orgs/{org}/hooks/:hook_id/deliveries/:delivery_id` | `/organizations/:organization_id/hooks/:hook_id/deliveries/:delivery_id` | organization_hooks.rb:224 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:227 |
| POST | `/orgs/{org}/hooks/:hook_id/deliveries/:delivery_id/attempts` | `/organizations/:organization_id/hooks/:hook_id/deliveries/:delivery_id/attempts` | organization_hooks.rb:254 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:229 |
| GET | `/orgs/{org}/pre-receive-hooks` | `/organizations/:organization_id/pre-receive-hooks` | organization_pre_receive_hooks.rb:10 | missing | - |
| GET | `/orgs/{org}/pre-receive-hooks/:pre_receive_hook_id` | `/organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id` | organization_pre_receive_hooks.rb:17 | missing | - |
| PATCH | `/orgs/{org}/pre-receive-hooks/:pre_receive_hook_id` | `/organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id` | organization_pre_receive_hooks.rb:23 | missing | - |
| POST | `/orgs/{org}/pre-receive-hooks/:pre_receive_hook_id` | `/organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id` | organization_pre_receive_hooks.rb:31 | missing | - |
| DELETE | `/orgs/{org}/pre-receive-hooks/:pre_receive_hook_id` | `/organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id` | organization_pre_receive_hooks.rb:41 | missing | - |
| GET | `/repos/{owner}/{repo}/hooks` | `/repositories/:repository_id/hooks` | repository_hooks.rb:9 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:180 |
| GET | `/repos/{owner}/{repo}/hooks/:hook_id` | `/repositories/:repository_id/hooks/:hook_id` | repository_hooks.rb:24 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:182 |
| GET | `/repos/{owner}/{repo}/hooks/:hook_id/config` | `/repositories/:repository_id/hooks/:hook_id/config` | repository_hooks.rb:35 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:188 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id/test` | `/repositories/:repository_id/hooks/:hook_id/test` | repository_hooks.rb:51 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:196 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id/tests` | `/repositories/:repository_id/hooks/:hook_id/tests` | repository_hooks.rb:67 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:198 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id/pings` | `/repositories/:repository_id/hooks/:hook_id/pings` | repository_hooks.rb:84 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:200 |
| POST | `/repos/{owner}/{repo}/hooks` | `/repositories/:repository_id/hooks` | repository_hooks.rb:103 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:180 |
| PATCH | `/repos/{owner}/{repo}/hooks/:hook_id` | `/repositories/:repository_id/hooks/:hook_id` | repository_hooks.rb:149 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:182 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id` | `/repositories/:repository_id/hooks/:hook_id` | repository_hooks.rb:149 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:182 |
| PUT | `/repos/{owner}/{repo}/hooks/:hook_id/config` | `/repositories/:repository_id/hooks/:hook_id/config` | repository_hooks.rb:190 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:188 |
| PATCH | `/repos/{owner}/{repo}/hooks/:hook_id/config` | `/repositories/:repository_id/hooks/:hook_id/config` | repository_hooks.rb:214 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:188 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id/config` | `/repositories/:repository_id/hooks/:hook_id/config` | repository_hooks.rb:214 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:188 |
| DELETE | `/repos/{owner}/{repo}/hooks/:hook_id` | `/repositories/:repository_id/hooks/:hook_id` | repository_hooks.rb:237 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:182 |
| GET | `/repos/{owner}/{repo}/hooks/:hook_id/deliveries` | `/repositories/:repository_id/hooks/:hook_id/deliveries` | repository_hooks.rb:262 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:202 |
| GET | `/repos/{owner}/{repo}/hooks/:hook_id/deliveries/:delivery_id` | `/repositories/:repository_id/hooks/:hook_id/deliveries/:delivery_id` | repository_hooks.rb:310 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:204 |
| POST | `/repos/{owner}/{repo}/hooks/:hook_id/deliveries/:delivery_id/attempts` | `/repositories/:repository_id/hooks/:hook_id/deliveries/:delivery_id/attempts` | repository_hooks.rb:340 | ported-unmounted | crates/api/gitvault-api-webhooks/src/lib.rs:206 |
| GET | `/repos/{owner}/{repo}/pre-receive-hooks` | `/repositories/:repository_id/pre-receive-hooks` | repository_pre_receive_hooks.rb:11 | missing | - |
| GET | `/repos/{owner}/{repo}/pre-receive-hooks/:pre_receive_hook_id` | `/repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id` | repository_pre_receive_hooks.rb:22 | missing | - |
| PATCH | `/repos/{owner}/{repo}/pre-receive-hooks/:pre_receive_hook_id` | `/repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id` | repository_pre_receive_hooks.rb:32 | missing | - |
| POST | `/repos/{owner}/{repo}/pre-receive-hooks/:pre_receive_hook_id` | `/repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id` | repository_pre_receive_hooks.rb:40 | missing | - |
| DELETE | `/repos/{owner}/{repo}/pre-receive-hooks/:pre_receive_hook_id` | `/repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id` | repository_pre_receive_hooks.rb:48 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### organization_pre_receive_hooks.rb (5 missing)

- **GET /organizations/:organization_id/pre-receive-hooks**: op `enterprise-admin/list-pre-receive-hooks-for-org`; access `list_org_pre_receive_hooks`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_pre_receive_hooks.rb:10-15`)
- **GET /organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/get-pre-receive-hook-for-org`; access `read_org_pre_receive_hooks`; looks up `find_org!`, `find_pre_receive_hook_target!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_pre_receive_hooks.rb:17-21`)
- **PATCH /organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/update-pre-receive-hook-enforcement-for-org`; access `update_org_pre_receive_hooks`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_pre_receive_hooks.rb:23-29`)
- **POST /organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id**: op `:deprecated`; access `update_org_pre_receive_hooks`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_pre_receive_hooks.rb:31-37`)
- **DELETE /organizations/:organization_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/remove-pre-receive-hook-enforcement-for-org`; access `delete_org_pre_receive_hooks`; looks up `find_org!`, `find_pre_receive_hook_target!`; statuses 200/422; errors 422 "There is no enforcement override to destroy"; no instrumentation/webhook/job call in the handler body (`app/api/organization_pre_receive_hooks.rb:41-51`)

### repository_pre_receive_hooks.rb (5 missing)

- **GET /repositories/:repository_id/pre-receive-hooks**: op `enterprise-admin/list-pre-receive-hooks-for-repo`; access `list_repo_pre_receive_hooks`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_pre_receive_hooks.rb:11-20`)
- **GET /repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/get-pre-receive-hook-for-repo`; access `read_repo_pre_receive_hooks`; looks up `find_repo!`, `find_pre_receive_hook_target!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_pre_receive_hooks.rb:22-30`)
- **PATCH /repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/update-pre-receive-hook-enforcement-for-repo`; access `update_repo_pre_receive_hooks`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/repository_pre_receive_hooks.rb:32-38`)
- **POST /repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id**: op `:deprecated`; access `update_repo_pre_receive_hooks`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/repository_pre_receive_hooks.rb:40-46`)
- **DELETE /repositories/:repository_id/pre-receive-hooks/:pre_receive_hook_id**: op `enterprise-admin/remove-pre-receive-hook-enforcement-for-repo`; access `delete_repo_pre_receive_hooks`; looks up `find_repo!`, `find_pre_receive_hook_target!`; statuses 200/422; errors 422 "There is no enforcement override to destroy"; no instrumentation/webhook/job call in the handler body (`app/api/repository_pre_receive_hooks.rb:48-62`)

### internal/pre_receive_hooks.rb (1 missing)

- **POST /internal/pre-receive-hooks/:pre_receive_hook_id/errors**: op `:internal`; looks up `find_pre_receive_hook!`; validation `receive_with_schema`; statuses 202; no instrumentation/webhook/job call in the handler body (`app/api/internal/pre_receive_hooks.rb:11-21`)

