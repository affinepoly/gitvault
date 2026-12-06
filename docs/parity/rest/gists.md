# REST gap inventory: gists

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **24**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 22
- partial (unmounted): 0
- missing: 2

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/gists/:gist_id/comments` | gist_comments.rb:14 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:96 |
| GET | `same` | `/gists/:gist_id/comments/:comment_id` | gist_comments.rb:29 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:98 |
| POST | `same` | `/gists/:gist_id/comments` | gist_comments.rb:36 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:96 |
| PATCH | `same` | `/gists/:gist_id/comments/:comment_id` | gist_comments.rb:62 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:98 |
| POST | `same` | `/gists/:gist_id/comments/:comment_id` | gist_comments.rb:62 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:98 |
| DELETE | `same` | `/gists/:gist_id/comments/:comment_id` | gist_comments.rb:79 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:98 |
| GET | `/users/{username}/gists` | `/user/:user_id/gists` | gists.rb:12 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:77 |
| GET | `same` | `/gists/public` | gists.rb:44 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:79 |
| GET | `same` | `/gists` | gists.rb:61 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:81 |
| GET | `same` | `/gists/starred` | gists.rb:80 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:83 |
| GET | `same` | `/gists/:gist_id` | gists.rb:95 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:85 |
| POST | `same` | `/gists` | gists.rb:105 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:81 |
| PATCH | `same` | `/gists/:gist_id` | gists.rb:148 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:85 |
| POST | `same` | `/gists/:gist_id` | gists.rb:148 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:85 |
| DELETE | `same` | `/gists/:gist_id` | gists.rb:182 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:85 |
| POST | `same` | `/gists/:gist_id/forks` | gists.rb:202 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:90 |
| GET | `same` | `/gists/:gist_id/forks` | gists.rb:224 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:90 |
| GET | `same` | `/gists/:gist_id/star` | gists.rb:238 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:92 |
| PUT | `same` | `/gists/:gist_id/star` | gists.rb:253 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:92 |
| DELETE | `same` | `/gists/:gist_id/star` | gists.rb:270 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:92 |
| GET | `same` | `/gists/:gist_id/commits` | gists.rb:287 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:94 |
| GET | `same` | `/gists/:gist_id/:version` | gists.rb:308 | ported-unmounted | crates/api/gitvault-api-gists/src/lib.rs:106 |
| GET | `same` | `/internal/gists/:id` | internal/gists.rb:6 | missing | - |
| POST | `same` | `/internal/gists/audits` | internal/gists.rb:21 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### internal/gists.rb (2 missing)

- **GET /internal/gists/:id**: op `:internal`; looks up `find_gist!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/gists.rb:6-16`)
- **POST /internal/gists/audits**: op `:internal`; validation `receive_with_schema`; statuses 200/422; errors 422 "Too many ids, at most #{max_gist_audit_ids_count} ids can be audited in one request."; writes `ids.delete(gist_id)`; side effects audit `audit.not_found`, metric `GitVault.dogstats.increment` (`app/api/internal/gists.rb:21-58`)

