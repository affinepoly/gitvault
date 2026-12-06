# REST gap inventory: packages

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **30**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 24
- partial (unmounted): 0
- missing: 6

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/internal/registry/package_enabled_status` | internal/package_registry.rb:7 | missing | - |
| GET | `same` | `/internal/registry/:registry_type/@:owner/:pkg` | internal/package_registry.rb:29 | missing | - |
| GET | `same` | `/packages/container-registry-url` | packages.rb:13 | missing | - |
| GET | `same` | `/user/packages/:package_type/:package` | packages.rb:23 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| GET | `/orgs/{org}/packages/:package_type/:package` | `/organizations/:organization_id/packages/:package_type/:package` | packages.rb:37 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| GET | `/users/{username}/packages/:package_type/:package` | `/user/:user_id/packages/:package_type/:package` | packages.rb:53 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| GET | `same` | `/user/packages` | packages.rb:69 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:109 |
| GET | `/users/{username}/packages` | `/user/:user_id/packages` | packages.rb:83 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:109 |
| GET | `/orgs/{org}/packages` | `/organizations/:organization_id/packages` | packages.rb:99 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:109 |
| GET | `same` | `/user/docker/conflicts` | packages.rb:122 | missing | - |
| GET | `/users/{username}/docker/conflicts` | `/user/:user_id/docker/conflicts` | packages.rb:135 | missing | - |
| GET | `/orgs/{org}/docker/conflicts` | `/organizations/:organization_id/docker/conflicts` | packages.rb:149 | missing | - |
| DELETE | `same` | `/user/packages/:package_type/:package` | packages.rb:163 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| DELETE | `/users/{username}/packages/:package_type/:package` | `/user/:user_id/packages/:package_type/:package` | packages.rb:178 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| DELETE | `/orgs/{org}/packages/:package_type/:package` | `/organizations/:organization_id/packages/:package_type/:package` | packages.rb:195 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:111 |
| GET | `same` | `/user/packages/:package_type/:package/versions` | packages.rb:212 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:115 |
| GET | `/orgs/{org}/packages/:package_type/:package/versions` | `/organizations/:organization_id/packages/:package_type/:package/versions` | packages.rb:226 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:115 |
| GET | `/users/{username}/packages/:package_type/:package/versions` | `/user/:user_id/packages/:package_type/:package/versions` | packages.rb:248 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:115 |
| GET | `same` | `/user/packages/:package_type/:package/versions/:version_id` | packages.rb:264 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| GET | `/users/{username}/packages/:package_type/:package/versions/:version_id` | `/user/:user_id/packages/:package_type/:package/versions/:version_id` | packages.rb:278 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| GET | `/orgs/{org}/packages/:package_type/:package/versions/:version_id` | `/organizations/:organization_id/packages/:package_type/:package/versions/:version_id` | packages.rb:294 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| DELETE | `same` | `/user/packages/:package_type/:package/versions/:version_id` | packages.rb:310 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| DELETE | `/users/{username}/packages/:package_type/:package/versions/:version_id` | `/user/:user_id/packages/:package_type/:package/versions/:version_id` | packages.rb:325 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| DELETE | `/orgs/{org}/packages/:package_type/:package/versions/:version_id` | `/organizations/:organization_id/packages/:package_type/:package/versions/:version_id` | packages.rb:342 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:117 |
| POST | `same` | `/user/packages/:package_type/:package/restore` | packages.rb:359 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:113 |
| POST | `/users/{username}/packages/:package_type/:package/restore` | `/user/:user_id/packages/:package_type/:package/restore` | packages.rb:374 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:113 |
| POST | `/orgs/{org}/packages/:package_type/:package/restore` | `/organizations/:organization_id/packages/:package_type/:package/restore` | packages.rb:391 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:113 |
| POST | `same` | `/user/packages/:package_type/:package/versions/:version_id/restore` | packages.rb:408 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:122 |
| POST | `/users/{username}/packages/:package_type/:package/versions/:version_id/restore` | `/user/:user_id/packages/:package_type/:package/versions/:version_id/restore` | packages.rb:423 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:122 |
| POST | `/orgs/{org}/packages/:package_type/:package/versions/:version_id/restore` | `/organizations/:organization_id/packages/:package_type/:package/versions/:version_id/restore` | packages.rb:440 | ported-unmounted | crates/api/gitvault-api-packages/src/lib.rs:122 |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### packages.rb (4 missing)

- **GET /packages/container-registry-url**: op `packages/get-container-registry-url`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/packages.rb:13-20`)
- **GET /user/docker/conflicts**: op `packages/list-docker-migration-conflicting-packages-for-authenticated-user`; access `authenticated_user`; no instrumentation/webhook/job call in the handler body (`app/api/packages.rb:122-132`)
- **GET /user/:user_id/docker/conflicts**: op `packages/list-docker-migration-conflicting-packages-for-user`; access `authenticated_user`; looks up `find_user!`; no instrumentation/webhook/job call in the handler body (`app/api/packages.rb:135-146`)
- **GET /organizations/:organization_id/docker/conflicts**: op `packages/list-docker-migration-conflicting-packages-for-organization`; access `authenticated_user`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/packages.rb:149-160`)

### internal/package_registry.rb (2 missing)

- **GET /internal/registry/package_enabled_status**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/package_registry.rb:7-25`)
- **GET /internal/registry/:registry_type/@:owner/:pkg**: op `:internal`; statuses 200/500; no instrumentation/webhook/job call in the handler body (`app/api/internal/package_registry.rb:29-44`)

