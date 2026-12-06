# REST gap inventory: search

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **15**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 3
- partial (unmounted): 0
- missing: 12

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| POST | `same` | `/internal/blackbird/user_info` | internal/blackbird.rb:148 | missing | - |
| POST | `same` | `/internal/blackbird/accessible_resources` | internal/blackbird.rb:206 | missing | - |
| GET | `/internal/blackbird/repos/{owner}/{repo}` | `/internal/blackbird/repositories/:repository_id` | internal/blackbird.rb:347 | missing | - |
| POST | `/internal/blackbird/repos/{owner}/{repo}/embeddings_index` | `/internal/blackbird/repositories/:repository_id/embeddings_index` | internal/blackbird.rb:431 | missing | - |
| POST | `same` | `/internal/blackbird/repositories` | internal/blackbird.rb:465 | missing | - |
| GET | `/internal/blackbird/users/{username}` | `/internal/blackbird/user/:user_id` | internal/blackbird.rb:543 | missing | - |
| GET | `same` | `/search/users` | search.rb:175 | ported-unmounted | crates/api/gitvault-api-search/src/lib.rs:71 |
| GET | `same` | `/search/topics` | search.rb:196 | missing | - |
| GET | `same` | `/search/labels` | search.rb:214 | missing | - |
| GET | `same` | `/search/repositories` | search.rb:238 | ported-unmounted | crates/api/gitvault-api-search/src/lib.rs:67 |
| GET | `same` | `/search/issues` | search.rb:289 | ported-unmounted | crates/api/gitvault-api-search/src/lib.rs:69 |
| GET | `same` | `/search/code` | search.rb:482 | missing | - |
| GET | `same` | `/search/commits` | search.rb:598 | missing | - |
| GET | `same` | `/code/search_legacy` | service_proxy.rb:141 | missing | - |
| POST | `same` | `/code/search` | service_proxy.rb:156 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### internal/blackbird.rb (6 missing)

- **POST /internal/blackbird/user_info**: op `:internal`; statuses 400/401; errors 400 "property 'exchange_token' cannot be blank"; 400 "property 'request_user_ip' is required in request body"; no instrumentation/webhook/job call in the handler body; flags/conditions `blackbird_clientside_indexing` (`app/api/internal/blackbird.rb:148-188`)
- **POST /internal/blackbird/accessible_resources**: op `blackbird/list-accessible-resources`; guards `ensure_tenant_context`; statuses 202/204/400/401/500; errors 400 "property 'actor_id' is required in request body"; 400 "property 'key_prefix' is required in request body"; 400 "property 'session_id' is required in request body"; 400 "property 'token' is required in request body"; side effects job `BlackbirdAccessibleResourcesJob` (`app/api/internal/blackbird.rb:206-343`)
- **GET /internal/blackbird/repositories/:repository_id**: op `:internal`; looks up `find_repo!`; guards `ensure_repo_is_accessible`; statuses 503; errors 503 "database replication not ready, retry later"; side effects metric `GitVault.dogstats.distribution` (`app/api/internal/blackbird.rb:347-419`)
- **POST /internal/blackbird/repositories/:repository_id/embeddings_index**: op `blackbird/create-embeddings-index`; looks up `find_repo!`; guards `ensure_repo_is_accessible`; statuses 400/503; errors 400 "actor_id required"; 400 "user not found for this actor_id"; 503 "auto embeddings indexing is not enabled right now"; no instrumentation/webhook/job call in the handler body; flags/conditions `blackbird_auto_embeddings_indexing` (`app/api/internal/blackbird.rb:431-460`)
- **POST /internal/blackbird/repositories**: op `:internal`; statuses 400; errors 400 "cursor query param is not supported in this environment"; 400 "repository_ids query param is required if cursor query param is not provided"; 400 "repository_ids exceeds allowed limit (#{REPO_LIMIT})"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/internal/blackbird.rb:465-540`)
- **GET /internal/blackbird/user/:user_id**: op `:internal`; looks up `find_user!`; no instrumentation/webhook/job call in the handler body (`app/api/internal/blackbird.rb:543-552`)

### search.rb (4 missing)

- **GET /search/topics**: op `search/topics`; access `public_site_information`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/search.rb:196-212`)
- **GET /search/labels**: op `search/labels`; access `get_repo`; looks up `find_repo!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/search.rb:214-236`)
- **GET /search/code**: op `search/code`; access `public_site_information`; guards `ensure_codesearch_is_enabled!`; statuses 200/408/422/500; errors 422 "Cannot access beyond the first #{result_limit} results"; 408 "This query timed out. Try a simpler query, or try again later"; 500 "internal server error"; side effects metric `GitVault.dogstats.increment`; flags/conditions `use_elastomer_code_search?` (`app/api/search.rb:482-596`)
- **GET /search/commits**: op `search/commits`; access `public_site_information`; guards `check_spammy_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/search.rb:598-629`)

### service_proxy.rb (2 missing)

- **GET /code/search_legacy**: op `:ignored`; access `authenticated_user`; no instrumentation/webhook/job call in the handler body (`app/api/service_proxy.rb:141-153`)
- **POST /code/search**: op `:ignored`; access `authenticated_user`; statuses 404; no instrumentation/webhook/job call in the handler body; flags/conditions `blackbird_code_search_api_preview` (`app/api/service_proxy.rb:156-169`)

