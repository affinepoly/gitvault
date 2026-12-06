# REST gap inventory: pages-wikis

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **19**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 16
- partial (unmounted): 0
- missing: 3

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| POST | `same` | `/internal/pages/auth` | internal/pages.rb:7 | missing | - |
| POST | `same` | `/internal/pages/build` | internal/pages.rb:86 | missing | - |
| POST | `same` | `/internal/wikis/audits` | internal/wikis.rb:8 | ported-unmounted | crates/api/gitvault-api-wikis/src/lib.rs:49 |
| GET | `/repos/{owner}/{repo}/pages` | `/repositories/:repository_id/pages` | repository_pages.rb:179 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:85 |
| POST | `/repos/{owner}/{repo}/pages` | `/repositories/:repository_id/pages` | repository_pages.rb:195 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:85 |
| DELETE | `/repos/{owner}/{repo}/pages` | `/repositories/:repository_id/pages` | repository_pages.rb:270 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:85 |
| PUT | `/repos/{owner}/{repo}/pages` | `/repositories/:repository_id/pages` | repository_pages.rb:291 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:85 |
| POST | `/repos/{owner}/{repo}/pages/builds` | `/repositories/:repository_id/pages/builds` | repository_pages.rb:415 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:90 |
| GET | `/repos/{owner}/{repo}/pages/builds` | `/repositories/:repository_id/pages/builds` | repository_pages.rb:435 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:90 |
| GET | `/repos/{owner}/{repo}/pages/builds/latest` | `/repositories/:repository_id/pages/builds/latest` | repository_pages.rb:459 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:92 |
| GET | `/repos/{owner}/{repo}/pages/builds/:build_id` | `/repositories/:repository_id/pages/builds/:build_id` | repository_pages.rb:472 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:94 |
| GET | `/repos/{owner}/{repo}/pages/health` | `/repositories/:repository_id/pages/health` | repository_pages.rb:485 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:96 |
| POST | `/repos/{owner}/{repo}/pages/deployment` | `/repositories/:repository_id/pages/deployment` | repository_pages.rb:807 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:98 |
| POST | `/repos/{owner}/{repo}/pages/deployments` | `/repositories/:repository_id/pages/deployments` | repository_pages.rb:822 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:99 |
| GET | `/repos/{owner}/{repo}/pages/deployment/status/:deployment_id` | `/repositories/:repository_id/pages/deployment/status/:deployment_id` | repository_pages.rb:869 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:101 |
| GET | `/repos/{owner}/{repo}/pages/deployments/:deployment_id` | `/repositories/:repository_id/pages/deployments/:deployment_id` | repository_pages.rb:880 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:102 |
| PUT | `/repos/{owner}/{repo}/pages/deployment/cancel/:deployment_id` | `/repositories/:repository_id/pages/deployment/cancel/:deployment_id` | repository_pages.rb:948 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:104 |
| POST | `/repos/{owner}/{repo}/pages/deployments/:deployment_id/cancel` | `/repositories/:repository_id/pages/deployments/:deployment_id/cancel` | repository_pages.rb:963 | ported-unmounted | crates/api/gitvault-api-pages/src/lib.rs:105 |
| POST | `/repos/{owner}/{repo}/pages/telemetry` | `/repositories/:repository_id/pages/telemetry` | repository_pages.rb:980 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### internal/pages.rb (2 missing)

- **POST /internal/pages/auth**: op `:internal`; guards `ensure_app_token_is_valid!`, `ensure_session_is_valid!`; statuses 200/400/403/404; errors 400 "property 'token' is required in request body"; 404 "page does not exist"; writes `log_data.update({`; side effects metric `GitVault.dogstats.increment`, metric `GitVault.dogstats.distribution` (`app/api/internal/pages.rb:7-84`)
- **POST /internal/pages/build**: op `:internal`; validation `receive_with_schema`; statuses 202/404; errors 404 "Page was not found."; side effects job `PageLazyBuildJob`; flags/conditions `pages_lazy_builds_enabled?` (`app/api/internal/pages.rb:86-111`)

### repository_pages.rb (1 missing)

- **POST /repositories/:repository_id/pages/telemetry**: op `repos/telemetry`; access `write_pages`; looks up `find_repo!`; statuses 200/404/422; errors 404 "failed to resolve repository to a page"; 404 "page is disabled"; 404 "failed to find requested workflow run"; 422 "failed to resolve workflow run to requested repository"; side effects metric `GitVault.dogstats.increment`, metric `GitVault.dogstats.distribution` (`app/api/repository_pages.rb:980-1064`)

