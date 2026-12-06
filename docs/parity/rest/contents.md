# REST gap inventory: contents

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **16**
- ported+mounted: 0
- partial (mounted): 2
- ported-unmounted: 6
- partial (unmounted): 0
- missing: 8

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/internal/archive` | internal/archive.rb:15 | missing | - |
| GET | `same` | `/internal/raw/gitvault` | internal/raw.rb:20 | missing | - |
| GET | `same` | `/internal/raw/wiki` | internal/raw.rb:90 | missing | - |
| GET | `same` | `/internal/raw/gist` | internal/raw.rb:109 | missing | - |
| GET | `same` | `/legacy/issues/search/:owner/:repo/:state/:q` | legacy.rb:8 | missing | - |
| GET | `same` | `/legacy/repos/search/:q` | legacy.rb:39 | missing | - |
| GET | `same` | `/legacy/user/search/:q` | legacy.rb:74 | missing | - |
| GET | `same` | `/legacy/user/email/:email` | legacy.rb:107 | missing | - |
| GET | `/repos/{owner}/{repo}/contents(/*)?` | `/repositories/:repository_id/contents(/*)?` | reposd_proxy.rb:133 | partial (mounted) | crates/api/gitvault-api/src/git_objects/mod.rs:90<br>crates/api/gitvault-api/src/git_objects/mod.rs:92 |
| GET | `/repos/{owner}/{repo}/readme(/{path})` | `/repositories/(\d+)/readme(?:/(.*))?` | repository_contents.rb:18 | ported-unmounted | crates/api/gitvault-api-archives/src/lib.rs:195<br>crates/api/gitvault-api-archives/src/lib.rs:197 |
| GET | `/repos/{owner}/{repo}/license` | `/repositories/:repository_id/license` | repository_contents.rb:74 | ported-unmounted | crates/api/gitvault-api-archives/src/lib.rs:199 |
| GET | `/repos/{owner}/{repo}/contents(/*)?` | `/repositories/:repository_id/contents(/*)?` | repository_contents.rb:102 | partial (mounted) | crates/api/gitvault-api/src/git_objects/mod.rs:90<br>crates/api/gitvault-api/src/git_objects/mod.rs:92 |
| PUT | `/repos/{owner}/{repo}/contents/{path}` | `/repositories/(\d+)/contents/(.+)` | repository_contents.rb:126 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:70 |
| DELETE | `/repos/{owner}/{repo}/contents/{path}` | `/repositories/(\d+)/contents/(.+)` | repository_contents.rb:259 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:70 |
| GET | `/repos/{owner}/{repo}/tarball(/{path})` | `/repositories/(\d+)/tarball(?:/(.*))?` | repository_contents.rb:343 | ported-unmounted | crates/api/gitvault-api-archives/src/lib.rs:187<br>crates/api/gitvault-api-archives/src/lib.rs:189 |
| GET | `/repos/{owner}/{repo}/zipball(/{path})` | `/repositories/(\d+)/zipball(?:/(.*))?` | repository_contents.rb:355 | ported-unmounted | crates/api/gitvault-api-archives/src/lib.rs:191<br>crates/api/gitvault-api-archives/src/lib.rs:193 |

## Partial routes: what is missing

- **GET /repositories/:repository_id/contents(/*)?** (partial (mounted)). Rust gap: the html (markup) media type answers 415 (crates/api/gitvault-api/src/git_objects/handlers.rs:593-595). Legacy handler: no instrumentation/webhook/job call in the handler body (`app/api/reposd_proxy.rb:133-135`)
- **GET /repositories/:repository_id/contents(/*)?** (partial (mounted)). Rust gap: the html (markup) media type answers 415 (crates/api/gitvault-api/src/git_objects/handlers.rs:593-595). Legacy handler: op `repos/get-content`; access `get_contents`; no instrumentation/webhook/job call in the handler body (`app/api/repository_contents.rb:102-110`)

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### legacy.rb (4 missing)

- **GET /legacy/issues/search/:owner/:repo/:state/:q**: op `:deprecated`; access `search_issues`; no instrumentation/webhook/job call in the handler body (`app/api/legacy.rb:8-36`)
- **GET /legacy/repos/search/:q**: op `:deprecated`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/legacy.rb:39-71`)
- **GET /legacy/user/search/:q**: op `:deprecated`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/legacy.rb:74-104`)
- **GET /legacy/user/email/:email**: op `:deprecated`; access `public_site_information`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/legacy.rb:107-124`)

### internal/raw.rb (3 missing)

- **GET /internal/raw/gitvault**: op `:internal`; access `get_contents`; validation `verify_not_spammy`; statuses 404/422; errors 404 "Not Found"; 422 "Cannot serve raw content for #{current_repository.name_with_display_owner}"; no instrumentation/webhook/job call in the handler body (`app/api/internal/raw.rb:20-66`)
- **GET /internal/raw/wiki**: op `:internal`; access `get_contents`; validation `verify_wiki_access_allowed`, `verify_not_spammy`; no instrumentation/webhook/job call in the handler body (`app/api/internal/raw.rb:90-104`)
- **GET /internal/raw/gist**: op `:internal`; looks up `find_gist!`; validation `verify_not_spammy`; no instrumentation/webhook/job call in the handler body (`app/api/internal/raw.rb:109-141`)

### internal/archive.rb (1 missing)

- **GET /internal/archive**: op `:internal`; access `get_gist_contents`, `get_contents`; validation `verify_not_spammy`; statuses 404/422; errors 404 "Missing path parameter"; 404 "Bogus path"; 404 "Not Found"; 422 "Cannot create archives for #{repo_or_gist.name_with_display_owner}"; no instrumentation/webhook/job call in the handler body (`app/api/internal/archive.rb:15-60`)

