# REST gap inventory: misc

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **151**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 0
- partial (unmounted): 0
- missing: 151
- Out of scope (Copilot / AI / Codespaces / Spark), not listed: 259

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/alive_internal/websocket-url` | alive.rb:6 | missing | - |
| POST | `same` | `/_private/browser/stats` | browser_reporting.rb:70 | missing | - |
| POST | `same` | `/_private/browser/errors` | browser_reporting.rb:110 | missing | - |
| GET | `same` | `/_private/browser/rum` | browser_reporting.rb:153 | missing | - |
| POST | `same` | `/_private/browser/rum` | browser_reporting.rb:153 | missing | - |
| GET | `same` | `/classrooms` | classroom.rb:11 | missing | - |
| GET | `same` | `/classrooms/:classroom_id` | classroom.rb:39 | missing | - |
| GET | `same` | `/classrooms/:classroom_id/assignments` | classroom.rb:74 | missing | - |
| GET | `same` | `/assignments/:assignment_id` | classroom.rb:115 | missing | - |
| GET | `same` | `/assignments/:assignment_id/accepted_assignments` | classroom.rb:151 | missing | - |
| GET | `same` | `/assignments/:assignment_id/grades` | classroom.rb:188 | missing | - |
| GET | `same` | `/classroom/user/assignments` | classroom/assignments.rb:14 | missing | - |
| GET | `same` | `/codes_of_conduct` | codes_of_conduct.rb:13 | missing | - |
| GET | `same` | `/codes_of_conduct/:key` | codes_of_conduct.rb:32 | missing | - |
| GET | `same` | `/desktop_internal/alive-channel` | desktop.rb:9 | missing | - |
| GET | `same` | `/desktop_internal/features` | desktop.rb:24 | missing | - |
| GET | `same` | `/desktop/avatar-token` | desktop.rb:42 | missing | - |
| POST | `same` | `/exports/dsr/user/:username` | dsr_operations.rb:6 | missing | - |
| GET | `same` | `/exports/dsr/user/:username` | dsr_operations.rb:44 | missing | - |
| PUT | `same` | `/personal_schedule_reminders/:organization_id` | github_chatops.rb:17 | missing | - |
| GET | `same` | `/personal_schedule_reminders` | github_chatops.rb:41 | missing | - |
| GET | `same` | `/personal_schedule_reminders/:organization_id` | github_chatops.rb:53 | missing | - |
| DELETE | `same` | `/personal_schedule_reminders/:organization_id` | github_chatops.rb:66 | missing | - |
| GET | `same` | `/schedule_reminders/:organization_id/reminders` | github_chatops.rb:87 | missing | - |
| GET | `same` | `/schedule_reminders/reminders` | github_chatops.rb:110 | missing | - |
| GET | `same` | `/schedule_reminders/:organization_id/reminder/:reminder_id` | github_chatops.rb:134 | missing | - |
| POST | `same` | `/schedule_reminders/:organization_id/reminders` | github_chatops.rb:157 | missing | - |
| PUT | `same` | `/schedule_reminders/:organization_id/reminder/:reminder_id` | github_chatops.rb:189 | missing | - |
| DELETE | `same` | `/schedule_reminders/:organization_id/reminder/:reminder_id` | github_chatops.rb:223 | missing | - |
| GET | `same` | `/schedule_reminders/:organization_id/workspaces` | github_chatops.rb:256 | missing | - |
| PUT | `same` | `/schedule_reminders/:organization_id/workspaces` | github_chatops.rb:281 | missing | - |
| DELETE | `same` | `/schedule_reminders/:organization_id/workspace/:workspace_id` | github_chatops.rb:319 | missing | - |
| GET | `same` | `/gitignore/templates` | gitignore_templates.rb:5 | missing | - |
| GET | `same` | `/gitignore/templates/:key` | gitignore_templates.rb:11 | missing | - |
| POST | `same` | `/graphql` | graph_ql.rb:27 | missing | - |
| GET | `same` | `/graphql` | graph_ql.rb:70 | missing | - |
| POST | `same` | `/hub` | hub.rb:33 | missing | - |
| POST | `same` | `/internal/assets/archives` | internal/assets.rb:7 | missing | - |
| GET | `same` | `/internal/assets/user/auth/:user_id/:guid` | internal/assets_auth.rb:10 | missing | - |
| GET | `same` | `/internal/assets/user/:user_id/avatars/:id` | internal/assets_avatars.rb:11 | missing | - |
| GET | `same` | `/internal/assets/avatars/:id` | internal/assets_avatars.rb:29 | missing | - |
| POST | `same` | `/internal/assets/avatars` | internal/assets_avatars.rb:48 | missing | - |
| POST | `same` | `/internal/assets/avatars/verify` | internal/assets_avatars.rb:66 | missing | - |
| GET | `same` | `/internal/assets/media/:user/:repo/?*` | internal/assets_media.rb:12 | missing | - |
| GET | `same` | `/internal/code-coverage-agent/integration` | internal/code_coverage_agent.rb:10 | missing | - |
| POST | `same` | `/internal/email_bounce` | internal/email_bounce.rb:28 | missing | - |
| POST | `same` | `/internal/has_ghe_license_by_entra_id` | internal/entra_user_licensed_for_ghe.rb:40 | missing | - |
| GET | `same` | `/internal/global_flags` | internal/global_flags.rb:24 | missing | - |
| POST | `same` | `/internal/graphql/operations` | internal/graph_ql_operations.rb:7 | missing | - |
| POST | `same` | `/internal/marketplace/traffic_analytics_ready` | internal/marketplace_analytics.rb:15 | missing | - |
| POST | `same` | `/internal/media/transitions` | internal/media_app.rb:7 | missing | - |
| POST | `same` | `/internal/migrations/:migration_id/archive/multi-part/start/policies` | internal/multi_part_policies.rb:21 | missing | - |
| POST | `same` | `/internal/migrations/:migration_id/archive/multi-part/continue/policies` | internal/multi_part_policies.rb:42 | missing | - |
| GET | `same` | `/internal/migrations/:migration_id/archive/multi-part/:guid/:multi_part_upload_id/list/policies` | internal/multi_part_policies.rb:61 | missing | - |
| POST | `same` | `/internal/migrations/:migration_id/archive/multi-part/complete/policies` | internal/multi_part_policies.rb:78 | missing | - |
| POST | `/internal/orgs/{org}/gei/archive/multi-part/start/policies` | `/internal/organizations/:organization_id/gei/archive/multi-part/start/policies` | internal/multi_part_policies.rb:99 | missing | - |
| POST | `/internal/orgs/{org}/gei/archive/multi-part/continue/policies` | `/internal/organizations/:organization_id/gei/archive/multi-part/continue/policies` | internal/multi_part_policies.rb:122 | missing | - |
| GET | `/internal/orgs/{org}/gei/archive/multi-part/:guid/:multi_part_upload_id/list/policies` | `/internal/organizations/:organization_id/gei/archive/multi-part/:guid/:multi_part_upload_id/list/policies` | internal/multi_part_policies.rb:147 | missing | - |
| POST | `/internal/orgs/{org}/gei/archive/multi-part/complete/policies` | `/internal/organizations/:organization_id/gei/archive/multi-part/complete/policies` | internal/multi_part_policies.rb:170 | missing | - |
| GET | `same` | `/internal/multi_tenant_provisioning_requests/:region/:subdomain` | internal/multi_tenant_provisioning_requests.rb:22 | missing | - |
| DELETE | `same` | `/internal/multi_tenant_provisioning_requests/:region/:subdomain` | internal/multi_tenant_provisioning_requests.rb:46 | missing | - |
| PUT | `same` | `/internal/porter/repositories/:repository_id/importing` | internal/porter_callbacks.rb:8 | missing | - |
| PATCH | `same` | `/internal/porter/repositories/:repository_id/importing` | internal/porter_callbacks.rb:17 | missing | - |
| DELETE | `same` | `/internal/porter/repositories/:repository_id/importing` | internal/porter_callbacks.rb:37 | missing | - |
| POST | `same` | `/internal/porter/repositories/:repository_id/messages` | internal/porter_callbacks.rb:53 | missing | - |
| POST | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas` | internal/replicas.rb:11 | missing | - |
| POST | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas/:host/repair` | internal/replicas.rb:41 | missing | - |
| POST | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas/repair-doa` | internal/replicas.rb:75 | missing | - |
| PATCH | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas/:src_host` | internal/replicas.rb:92 | missing | - |
| DELETE | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas/:host` | internal/replicas.rb:128 | missing | - |
| POST | `same` | `/internal/spokes/entities/:entity_type/:entity_id/replicas/:host/sync-cache-replicas` | internal/replicas.rb:158 | missing | - |
| POST | `same` | `/internal/repositories/audits` | internal/repositories.rb:8 | missing | - |
| GET | `/internal/repos/{owner}/{repo}` | `/internal/repositories/:repository_id` | internal/repositories.rb:41 | missing | - |
| POST | `same` | `/internal/networks/audits` | internal/repositories.rb:53 | missing | - |
| POST | `same` | `/internal/networks/resolve` | internal/repositories.rb:86 | missing | - |
| DELETE | `same` | `/internal/networks/:network_id` | internal/repositories.rb:130 | missing | - |
| GET | `same` | `/internal/storage/avatars/:id` | internal/storage_avatars.rb:15 | missing | - |
| POST | `same` | `/internal/storage/avatars` | internal/storage_avatars.rb:31 | missing | - |
| POST | `same` | `/internal/storage/avatars/verify` | internal/storage_avatars.rb:37 | missing | - |
| GET | `same` | `/internal/storage/businesses/:slug/user-accounts-uploads/:guid` | internal/storage_enterprise_installation_user_accounts_uploads.rb:14 | missing | - |
| POST | `same` | `/internal/storage/businesses/:slug/user-accounts-uploads` | internal/storage_enterprise_installation_user_accounts_uploads.rb:25 | missing | - |
| POST | `same` | `/internal/storage/businesses/:slug/user-accounts-uploads/verify` | internal/storage_enterprise_installation_user_accounts_uploads.rb:35 | missing | - |
| GET | `same` | `/internal/storage/marketplace-listing-images/:id/files/:guid` | internal/storage_marketplace_listing_images.rb:15 | missing | - |
| POST | `same` | `/internal/storage/marketplace-listing-images/:id/files` | internal/storage_marketplace_listing_images.rb:24 | missing | - |
| POST | `same` | `/internal/storage/marketplace-listing-images/:id/files/verify` | internal/storage_marketplace_listing_images.rb:32 | missing | - |
| GET | `same` | `/internal/storage/marketplace-listing-screenshots/:id/files/:guid` | internal/storage_marketplace_listing_screenshots.rb:15 | missing | - |
| POST | `same` | `/internal/storage/marketplace-listing-screenshots/:id/files` | internal/storage_marketplace_listing_screenshots.rb:24 | missing | - |
| POST | `same` | `/internal/storage/marketplace-listing-screenshots/:id/files/verify` | internal/storage_marketplace_listing_screenshots.rb:32 | missing | - |
| GET | `same` | `/internal/storage/migrations/:id/archive/:guid` | internal/storage_migration_archives.rb:15 | missing | - |
| POST | `same` | `/internal/storage/migrations/:id/archive` | internal/storage_migration_archives.rb:24 | missing | - |
| POST | `same` | `/internal/storage/migrations/:id/archive/verify` | internal/storage_migration_archives.rb:32 | missing | - |
| GET | `same` | `/internal/storage/oauth_logos/:guid` | internal/storage_oauth_application_logos.rb:15 | missing | - |
| POST | `same` | `/internal/storage/oauth_logos` | internal/storage_oauth_application_logos.rb:22 | missing | - |
| POST | `same` | `/internal/storage/oauth_logos/verify` | internal/storage_oauth_application_logos.rb:28 | missing | - |
| GET | `same` | `/internal/storage/organizations/:organization_id/gei/archive/:guid` | internal/storage_octoshift_migration_archives.rb:15 | missing | - |
| POST | `same` | `/internal/storage/organizations/:organization_id/gei/archive` | internal/storage_octoshift_migration_archives.rb:25 | missing | - |
| POST | `same` | `/internal/storage/organizations/:organization_id/gei/archive/verify` | internal/storage_octoshift_migration_archives.rb:34 | missing | - |
| GET | `same` | `/internal/storage/releases/:release_id/files/:id` | internal/storage_release_files.rb:11 | missing | - |
| GET | `same` | `/internal/storage/gitvault-enterprise-releases/:release_id_1/:release_id_2/:guid` | internal/storage_release_files.rb:25 | missing | - |
| POST | `same` | `/internal/storage/releases/:release_id/files` | internal/storage_release_files.rb:40 | missing | - |
| POST | `same` | `/internal/storage/releases/:release_id/files/verify` | internal/storage_release_files.rb:52 | missing | - |
| GET | `same` | `/internal/storage/repositories/:repository_id/files/:id` | internal/storage_repository_files.rb:11 | missing | - |
| POST | `same` | `/internal/storage/repositories/:repository_id/files` | internal/storage_repository_files.rb:20 | missing | - |
| POST | `same` | `/internal/storage/repositories/:repository_id/files/verify` | internal/storage_repository_files.rb:35 | missing | - |
| GET | `same` | `/internal/storage/repository/:id/images/:guid` | internal/storage_repository_images.rb:15 | missing | - |
| POST | `same` | `/internal/storage/repository/:id/images` | internal/storage_repository_images.rb:37 | missing | - |
| POST | `same` | `/internal/storage/repository/:id/images/verify` | internal/storage_repository_images.rb:55 | missing | - |
| GET | `same` | `/internal/storage/upload-manifest-files/:upload_manifest_id/files/:id` | internal/storage_upload_manifest_files.rb:12 | missing | - |
| POST | `same` | `/internal/storage/upload-manifest-files/:upload_manifest_id/files` | internal/storage_upload_manifest_files.rb:21 | missing | - |
| POST | `same` | `/internal/storage/upload-manifest-files/:upload_manifest_id/files/verify` | internal/storage_upload_manifest_files.rb:30 | missing | - |
| POST | `same` | `/internal/storage/user/:user_id/repository/:repository_id/files` | internal/storage_user_files.rb:22 | missing | - |
| POST | `same` | `/internal/storage/user/:user_id/repository/:repository_id/files/verify` | internal/storage_user_files.rb:39 | missing | - |
| GET | `same` | `/internal/storage/user/:user_id/repository/:repository_id/files/:guid` | internal/storage_user_files.rb:55 | missing | - |
| GET | `same` | `/internal/storage/gitvault-enterprise-assets/:a/:b/:c/:d/:guid` | internal/storage_user_files.rb:67 | missing | - |
| GET | `same` | `/internal/storage/user/:user_id/files/:guid` | internal/storage_user_files.rb:81 | missing | - |
| POST | `same` | `/internal/storage/user/:user_id/files` | internal/storage_user_files.rb:101 | missing | - |
| POST | `same` | `/internal/storage/user/:user_id/files/verify` | internal/storage_user_files.rb:108 | missing | - |
| POST | `same` | `/internal/ui_manifests/update` | internal/ui_manifests.rb:5 | missing | - |
| GET | `same` | `/licenses` | licenses.rb:12 | missing | - |
| GET | `same` | `/licenses/:key` | licenses.rb:21 | missing | - |
| POST | `same` | `/markdown/raw` | markdown.rb:15 | missing | - |
| POST | `same` | `/markdown` | markdown.rb:36 | missing | - |
| GET | `same` | `/marketplace_listing/plans` | marketplace_listing.rb:23 | missing | - |
| GET | `same` | `/marketplace_listing/accounts/:account_id` | marketplace_listing.rb:60 | missing | - |
| GET | `same` | `/marketplace_listing/plans/:plan_id/accounts` | marketplace_listing.rb:100 | missing | - |
| GET | `same` | `/marketplace_listing/stubbed/plans` | marketplace_listing/stubbed.rb:7 | missing | - |
| GET | `same` | `/marketplace_listing/stubbed/accounts/:account_id` | marketplace_listing/stubbed.rb:16 | missing | - |
| GET | `same` | `/marketplace_listing/stubbed/plans/:plan_id/accounts` | marketplace_listing/stubbed.rb:25 | missing | - |
| GET | `same` | `/meta` | meta.rb:11 | missing | - |
| GET | `same` | `/meta/public_keys/webhooks` | meta.rb:60 | missing | - |
| GET | `same` | `/meta/public_keys/token_scanning` | meta.rb:71 | missing | - |
| GET | `same` | `/meta/public_keys/secret_scanning` | meta.rb:81 | missing | - |
| POST | `same` | `/mobile/support-token` | mobile/support.rb:6 | missing | - |
| GET | `same` | `/mobile/support-token` | mobile/support.rb:23 | missing | - |
| POST | `same` | `/mobile/upload/policy` | mobile/uploads.rb:19 | missing | - |
| PUT | `same` | `/mobile/upload/assets/:asset_id` | mobile/uploads.rb:72 | missing | - |
| PUT | `same` | `/mobile/upload/repository-files/:file_id` | mobile/uploads.rb:89 | missing | - |
| GET | `same` | `/octocat` | mona_lisa_octocat.rb:5 | missing | - |
| GET | `same` | `/zen` | mona_lisa_octocat.rb:19 | missing | - |
| GET | `same` | `/` | root.rb:6 | missing | - |
| GET | `same` | `/emojis` | root.rb:62 | missing | - |
| GET | `same` | `/rate_limit` | root.rb:77 | missing | - |
| GET | `same` | `/boomtown` | root.rb:91 | missing | - |
| GET | `same` | `/deprecated` | root.rb:97 | missing | - |
| GET | `same` | `/sleeptown` | root.rb:113 | missing | - |
| GET | `same` | `/status` | status.rb:5 | missing | - |
| GET | `same` | `/third-party/mailchimp/webhook` | third_party/mailchimp.rb:13 | missing | - |
| POST | `same` | `/third-party/mailchimp/webhook` | third_party/mailchimp.rb:24 | missing | - |
| GET | `same` | `/versions` | versions.rb:7 | missing | - |
| GET | `same` | `/versions/latest` | versions.rb:23 | missing | - |
| GET | `same` | `/versions/:version` | versions.rb:33 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### github_chatops.rb (13 missing)

- **PUT /personal_schedule_reminders/:organization_id**: op `:internal`; access `read_user_reminders`; looks up `find_org!`; validation `receive_with_schema`; statuses 400; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:17-37`)
- **GET /personal_schedule_reminders**: op `:internal`; access `read_user_reminders`; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:41-49`)
- **GET /personal_schedule_reminders/:organization_id**: op `:internal`; access `read_user_reminders`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:53-62`)
- **DELETE /personal_schedule_reminders/:organization_id**: op `:internal`; access `read_user_reminders`; looks up `find_org!`; statuses 400; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:66-82`)
- **GET /schedule_reminders/:organization_id/reminders**: op `:internal`; access `read_user_reminders`, `access_org_reminders`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:87-107`)
- **GET /schedule_reminders/reminders**: op `:internal`; access `access_reminders_cross_org`; statuses 422; errors 422 "Both of client_id and channel_id are required to fetch reminders"; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:110-131`)
- **GET /schedule_reminders/:organization_id/reminder/:reminder_id**: op `:internal`; access `read_user_reminders`, `access_org_reminders`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:134-155`)
- **POST /schedule_reminders/:organization_id/reminders**: op `:internal`; access `read_user_reminders`, `access_org_reminders`; looks up `find_org!`; validation `receive_with_schema`; statuses 422; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:157-186`)
- **PUT /schedule_reminders/:organization_id/reminder/:reminder_id**: op `:internal`; access `read_user_reminders`, `access_org_reminders`; looks up `find_org!`; validation `receive_with_schema`; statuses 422; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:189-220`)
- **DELETE /schedule_reminders/:organization_id/reminder/:reminder_id**: op `:internal`; access `read_user_reminders`, `access_org_reminders`; looks up `find_org!`; statuses 422; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:223-251`)
- **GET /schedule_reminders/:organization_id/workspaces**: op `:internal`; access `reader_reminder_workspace`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:256-278`)
- **PUT /schedule_reminders/:organization_id/workspaces**: op `:internal`; access `reader_reminder_workspace`, `modify_reminder_workspace`; looks up `find_org!`; validation `receive_with_schema`; statuses 422; errors 422 "Both of client_id and client_name are required to create a new workspace"; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:281-316`)
- **DELETE /schedule_reminders/:organization_id/workspace/:workspace_id**: op `:internal`; access `modify_reminder_workspace`; looks up `find_org!`; statuses 404/422; errors 404 "No Workspace found with workspace_id: #{params[:workspace_id]}"; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:319-347`)

### internal/multi_part_policies.rb (8 missing)

- **POST /internal/migrations/:migration_id/archive/multi-part/start/policies**: op `:internal`; access `write_migration`; validation `receive_with_schema`; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:21-40`)
- **POST /internal/migrations/:migration_id/archive/multi-part/continue/policies**: op `:internal`; access `write_migration`; validation `receive_with_schema`; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:42-59`)
- **GET /internal/migrations/:migration_id/archive/multi-part/:guid/:multi_part_upload_id/list/policies**: op `:internal`; access `write_migration`; writes `migration_file.set_multi_part_attributes(`; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:61-76`)
- **POST /internal/migrations/:migration_id/archive/multi-part/complete/policies**: op `:internal`; access `write_migration`; validation `receive_with_schema`; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:78-95`)
- **POST /internal/organizations/:organization_id/gei/archive/multi-part/start/policies**: op `:internal`; guards `forbid_message`; validation `receive_with_schema`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:99-120`)
- **POST /internal/organizations/:organization_id/gei/archive/multi-part/continue/policies**: op `:internal`; looks up `find_octoshift_migration_archive!`; guards `forbid_message`; validation `receive_with_schema`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:122-145`)
- **GET /internal/organizations/:organization_id/gei/archive/multi-part/:guid/:multi_part_upload_id/list/policies**: op `:internal`; looks up `find_octoshift_migration_archive!`; guards `forbid_message`; statuses 404; writes `octoshift_migration_archive.set_multi_part_attributes(state: :multipart_upload_list_parts, attributes: params)`; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:147-168`)
- **POST /internal/organizations/:organization_id/gei/archive/multi-part/complete/policies**: op `:internal`; looks up `find_octoshift_migration_archive!`; guards `forbid_message`; validation `receive_with_schema`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_part_policies.rb:170-193`)

### internal/storage_user_files.rb (7 missing)

- **POST /internal/storage/user/:user_id/repository/:repository_id/files**: op `:internal`; access `write_user_files`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_user_files.rb:22-35`)
- **POST /internal/storage/user/:user_id/repository/:repository_id/files/verify**: op `:internal`; access `write_user_files`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_user_files.rb:39-52`)
- **GET /internal/storage/user/:user_id/repository/:repository_id/files/:guid**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_user_files.rb:55-59`)
- **GET /internal/storage/gitvault-enterprise-assets/:a/:b/:c/:d/:guid**: op `:internal`; statuses 404; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/internal/storage_user_files.rb:67-79`)
- **GET /internal/storage/user/:user_id/files/:guid**: op `:internal`; access `read_upload_container_user_assets`; statuses 200/404; no instrumentation/webhook/job call in the handler body; flags/conditions `storage_cluster_enabled?`, `storage_cluster_private_assets_enabled?` (`app/api/internal/storage_user_files.rb:81-99`)
- **POST /internal/storage/user/:user_id/files**: op `:internal`; access `write_user_files`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_user_files.rb:101-106`)
- **POST /internal/storage/user/:user_id/files/verify**: op `:internal`; access `write_user_files`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_user_files.rb:108-113`)

### classroom.rb (6 missing)

- **GET /classrooms**: op `classroom/list-classrooms`; access `authenticated_user`; statuses 500; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:11-37`)
- **GET /classrooms/:classroom_id**: op `classroom/get-a-classroom`; access `authenticated_user`; statuses 500; writes `classroom_id = params.delete(:classroom_id)`; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:39-72`)
- **GET /classrooms/:classroom_id/assignments**: access `authenticated_user`; statuses 422/500; errors 422 "Invalid classroom_id parameter"; writes `classroom_id = params.delete("classroom_id")`; `assignment_id = params.delete("assignment_id")`; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:74-234`)
- **GET /assignments/:assignment_id**: access `authenticated_user`; statuses 500; writes `assignment_id = params.delete("assignment_id")`; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:115-234`)
- **GET /assignments/:assignment_id/accepted_assignments**: access `authenticated_user`; statuses 500; writes `assignment_id = params.delete("assignment_id")`; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:151-234`)
- **GET /assignments/:assignment_id/grades**: access `authenticated_user`; statuses 500; writes `assignment_id = params.delete("assignment_id")`; no instrumentation/webhook/job call in the handler body (`app/api/classroom.rb:188-234`)

### internal/replicas.rb (6 missing)

- **POST /internal/spokes/entities/:entity_type/:entity_id/replicas**: op `:internal`; statuses 202/409/422/429; no instrumentation/webhook/job call in the handler body (`app/api/internal/replicas.rb:11-39`)
- **POST /internal/spokes/entities/:entity_type/:entity_id/replicas/:host/repair**: op `:internal`; statuses 200/404/422/429; no instrumentation/webhook/job call in the handler body (`app/api/internal/replicas.rb:41-73`)
- **POST /internal/spokes/entities/:entity_type/:entity_id/replicas/repair-doa**: op `:internal`; statuses 200/422; side effects job `SpokesRepairDoaRepoJob` (`app/api/internal/replicas.rb:75-90`)
- **PATCH /internal/spokes/entities/:entity_type/:entity_id/replicas/:src_host**: op `:internal`; statuses 202/404/409/422/429; no instrumentation/webhook/job call in the handler body (`app/api/internal/replicas.rb:92-126`)
- **DELETE /internal/spokes/entities/:entity_type/:entity_id/replicas/:host**: op `:internal`; statuses 202/404/422/429; no instrumentation/webhook/job call in the handler body (`app/api/internal/replicas.rb:128-156`)
- **POST /internal/spokes/entities/:entity_type/:entity_id/replicas/:host/sync-cache-replicas**: op `:internal`; statuses 200/404/422/429; errors 404 "Network not found"; side effects job `SpokesSyncCacheReplicaJob` (`app/api/internal/replicas.rb:158-211`)

### root.rb (6 missing)

- **GET /**: op `meta/root`; access `public_site_information`; writes `hash.delete(:authorizations_url) if changeset_active?(:remove_authorizations_url_from_api_root)`; `hash.delete(:hub_url) if changeset_active?(:remove_hub_url_from_api_root)`; no instrumentation/webhook/job call in the handler body (`app/api/root.rb:6-60`)
- **GET /emojis**: op `emojis/get`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/root.rb:62-75`)
- **GET /rate_limit**: op `rate-limit/get`; access `public_site_information`; statuses 200/404; errors 404 "Rate limiting is not enabled."; no instrumentation/webhook/job call in the handler body; flags/conditions `rate_limiting_enabled?` (`app/api/root.rb:77-89`)
- **GET /boomtown**: op `:internal`; access `staff_api`; no instrumentation/webhook/job call in the handler body (`app/api/root.rb:91-95`)
- **GET /deprecated**: op `:internal`; access `staff_api`; no instrumentation/webhook/job call in the handler body (`app/api/root.rb:97-111`)
- **GET /sleeptown**: op `:internal`; access `staff_api`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/root.rb:113-119`)

### internal/repositories.rb (5 missing)

- **POST /internal/repositories/audits**: op `:internal`; validation `receive_with_schema`; statuses 200; writes `ids.delete(repo_id)`; side effects audit `audit.not_found`, metric `GitVault.dogstats.increment` (`app/api/internal/repositories.rb:8-38`)
- **GET /internal/repositories/:repository_id**: op `:internal`; looks up `find_repo_include_hidden!`, `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/repositories.rb:41-50`)
- **POST /internal/networks/audits**: op `:internal`; validation `receive_with_schema`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/repositories.rb:53-81`)
- **POST /internal/networks/resolve**: op `:internal`; validation `receive_with_schema`; statuses 200; writes `network_ids.delete(network.id)`; no instrumentation/webhook/job call in the handler body (`app/api/internal/repositories.rb:86-127`)
- **DELETE /internal/networks/:network_id**: op `:internal`; statuses 204/404/405; errors 404 "Network not found"; no instrumentation/webhook/job call in the handler body (`app/api/internal/repositories.rb:130-150`)

### browser_reporting.rb (4 missing)

- **POST /_private/browser/stats**: op `:internal`; statuses 200/400; side effects metric `GitVault.dogstats.increment` (`app/api/browser_reporting.rb:70-108`)
- **POST /_private/browser/errors**: op `:internal`; statuses 200/400; side effects metric `GitVault.dogstats.increment` (`app/api/browser_reporting.rb:110-150`)
- **GET /_private/browser/rum**: op `:internal`; statuses 400/404/503; side effects metric `GitVault.dogstats.increment`; flags/conditions `single_or_multi_tenant_enterprise?` (`app/api/browser_reporting.rb:153-194`)
- **POST /_private/browser/rum**: op `:internal`; statuses 400/404/503; side effects metric `GitVault.dogstats.increment`; flags/conditions `single_or_multi_tenant_enterprise?` (`app/api/browser_reporting.rb:153-194`)

### internal/assets_avatars.rb (4 missing)

- **GET /internal/assets/user/:user_id/avatars/:id**: op `:internal`; access `read_avatar`; statuses 200/403; errors 403 "Avatar is quarantined"; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_avatars.rb:11-27`)
- **GET /internal/assets/avatars/:id**: op `:internal`; access `personal_avatar_reader`; statuses 200/403; errors 403 "Avatar is quarantined"; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_avatars.rb:29-46`)
- **POST /internal/assets/avatars**: op `:internal`; access `create_avatar`; statuses 202/422; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_avatars.rb:48-64`)
- **POST /internal/assets/avatars/verify**: op `:internal`; access `create_avatar`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_avatars.rb:66-77`)

### internal/porter_callbacks.rb (4 missing)

- **PUT /internal/porter/repositories/:repository_id/importing**: op `:internal`; access `set_import_state`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/internal/porter_callbacks.rb:8-15`)
- **PATCH /internal/porter/repositories/:repository_id/importing**: op `:internal`; access `receive_import_status`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/internal/porter_callbacks.rb:17-35`)
- **DELETE /internal/porter/repositories/:repository_id/importing**: op `:internal`; access `set_import_state`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/internal/porter_callbacks.rb:37-51`)
- **POST /internal/porter/repositories/:repository_id/messages**: op `:internal`; access `send_message`; statuses 204/422; side effects instrument `repository.import_completed`, hydro event `repository.import_completed` (`app/api/internal/porter_callbacks.rb:53-74`)

### internal/storage_release_files.rb (4 missing)

- **GET /internal/storage/releases/:release_id/files/:id**: op `:internal`; access `get_release`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_release_files.rb:11-21`)
- **GET /internal/storage/gitvault-enterprise-releases/:release_id_1/:release_id_2/:guid**: op `:internal`; statuses 200/404; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/internal/storage_release_files.rb:25-38`)
- **POST /internal/storage/releases/:release_id/files**: op `:internal`; access `edit_release`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_release_files.rb:40-50`)
- **POST /internal/storage/releases/:release_id/files/verify**: op `:internal`; access `edit_release`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_release_files.rb:52-61`)

### meta.rb (4 missing)

- **GET /meta**: op `meta/get`; access `public_site_information`; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/meta.rb:11-56`)
- **GET /meta/public_keys/webhooks**: op `:unreleased`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/meta.rb:60-68`)
- **GET /meta/public_keys/token_scanning**: op `:unreleased`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/meta.rb:71-79`)
- **GET /meta/public_keys/secret_scanning**: op `:unreleased`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/meta.rb:81-89`)

### desktop.rb (3 missing)

- **GET /desktop_internal/alive-channel**: op `:internal`; access `desktop_user`; no instrumentation/webhook/job call in the handler body (`app/api/desktop.rb:9-21`)
- **GET /desktop_internal/features**: op `:internal`; access `desktop_user`; no instrumentation/webhook/job call in the handler body (`app/api/desktop.rb:24-40`)
- **GET /desktop/avatar-token**: op `desktop/avatar-token`; access `check_enterprise_managed_business_access`; guards `check_enterprise_managed_business_access`; statuses 200/400/404; errors 404 "Not Found"; 400 "request is missing required tenant data"; 404 "Not found"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/desktop.rb:42-61`)

### internal/storage_avatars.rb (3 missing)

- **GET /internal/storage/avatars/:id**: op `:internal`; access `personal_avatar_reader`; statuses 200/403; errors 403 "Avatar is quarantined"; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_avatars.rb:15-29`)
- **POST /internal/storage/avatars**: op `:internal`; access `create_avatar`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_avatars.rb:31-35`)
- **POST /internal/storage/avatars/verify**: op `:internal`; access `create_avatar`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_avatars.rb:37-43`)

### internal/storage_enterprise_installation_user_accounts_uploads.rb (3 missing)

- **GET /internal/storage/businesses/:slug/user-accounts-uploads/:guid**: op `:internal`; access `write_business_enterprise_installation_user_accounts`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_enterprise_installation_user_accounts_uploads.rb:14-23`)
- **POST /internal/storage/businesses/:slug/user-accounts-uploads**: op `:internal`; access `write_business_enterprise_installation_user_accounts`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_enterprise_installation_user_accounts_uploads.rb:25-33`)
- **POST /internal/storage/businesses/:slug/user-accounts-uploads/verify**: op `:internal`; access `write_business_enterprise_installation_user_accounts`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_enterprise_installation_user_accounts_uploads.rb:35-43`)

### internal/storage_marketplace_listing_images.rb (3 missing)

- **GET /internal/storage/marketplace-listing-images/:id/files/:guid**: op `:internal`; access `read_marketplace_listing`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_images.rb:15-22`)
- **POST /internal/storage/marketplace-listing-images/:id/files**: op `:internal`; access `write_marketplace_listing`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_images.rb:24-30`)
- **POST /internal/storage/marketplace-listing-images/:id/files/verify**: op `:internal`; access `write_marketplace_listing`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_images.rb:32-38`)

### internal/storage_marketplace_listing_screenshots.rb (3 missing)

- **GET /internal/storage/marketplace-listing-screenshots/:id/files/:guid**: op `:internal`; access `read_marketplace_listing`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_screenshots.rb:15-22`)
- **POST /internal/storage/marketplace-listing-screenshots/:id/files**: op `:internal`; access `write_marketplace_listing`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_screenshots.rb:24-30`)
- **POST /internal/storage/marketplace-listing-screenshots/:id/files/verify**: op `:internal`; access `write_marketplace_listing`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_marketplace_listing_screenshots.rb:32-38`)

### internal/storage_migration_archives.rb (3 missing)

- **GET /internal/storage/migrations/:id/archive/:guid**: op `:internal`; access `write_migration`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_migration_archives.rb:15-22`)
- **POST /internal/storage/migrations/:id/archive**: op `:internal`; access `write_migration`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_migration_archives.rb:24-30`)
- **POST /internal/storage/migrations/:id/archive/verify**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_migration_archives.rb:32-39`)

### internal/storage_oauth_application_logos.rb (3 missing)

- **GET /internal/storage/oauth_logos/:guid**: op `:internal`; access `read_user_files`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_oauth_application_logos.rb:15-20`)
- **POST /internal/storage/oauth_logos**: op `:internal`; access `write_oauth_app_logo`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_oauth_application_logos.rb:22-26`)
- **POST /internal/storage/oauth_logos/verify**: op `:internal`; access `write_oauth_app_logo`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_oauth_application_logos.rb:28-32`)

### internal/storage_octoshift_migration_archives.rb (3 missing)

- **GET /internal/storage/organizations/:organization_id/gei/archive/:guid**: op `:internal`; access `octoshift_admin`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_octoshift_migration_archives.rb:15-23`)
- **POST /internal/storage/organizations/:organization_id/gei/archive**: op `:internal`; access `octoshift_admin`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_octoshift_migration_archives.rb:25-32`)
- **POST /internal/storage/organizations/:organization_id/gei/archive/verify**: op `:internal`; access `octoshift_admin`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_octoshift_migration_archives.rb:34-41`)

### internal/storage_repository_files.rb (3 missing)

- **GET /internal/storage/repositories/:repository_id/files/:id**: op `:internal`; access `read_repo_file`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_files.rb:11-18`)
- **POST /internal/storage/repositories/:repository_id/files**: op `:internal`; access `pull_storage`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_files.rb:20-33`)
- **POST /internal/storage/repositories/:repository_id/files/verify**: op `:internal`; access `pull_storage`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_files.rb:35-47`)

### internal/storage_repository_images.rb (3 missing)

- **GET /internal/storage/repository/:id/images/:guid**: op `:internal`; access `read_repo_file`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_images.rb:15-35`)
- **POST /internal/storage/repository/:id/images**: op `:internal`; access `create_repo_image`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_images.rb:37-53`)
- **POST /internal/storage/repository/:id/images/verify**: op `:internal`; access `create_repo_image`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_repository_images.rb:55-71`)

### internal/storage_upload_manifest_files.rb (3 missing)

- **GET /internal/storage/upload-manifest-files/:upload_manifest_id/files/:id**: op `:internal`; access `pull_storage`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_upload_manifest_files.rb:12-19`)
- **POST /internal/storage/upload-manifest-files/:upload_manifest_id/files**: op `:internal`; access `pull_storage`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_upload_manifest_files.rb:21-28`)
- **POST /internal/storage/upload-manifest-files/:upload_manifest_id/files/verify**: op `:internal`; access `pull_storage`; no instrumentation/webhook/job call in the handler body (`app/api/internal/storage_upload_manifest_files.rb:30-36`)

### marketplace_listing.rb (3 missing)

- **GET /marketplace_listing/plans**: op `apps/list-plans`; access `apps_audited`; guards `require_marketplace_listing!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/marketplace_listing.rb:23-48`)
- **GET /marketplace_listing/accounts/:account_id**: op `apps/get-subscription-plan-for-account`; access `apps_audited`; looks up `find_account!`; guards `require_marketplace_listing!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/marketplace_listing.rb:60-80`)
- **GET /marketplace_listing/plans/:plan_id/accounts**: op `apps/list-accounts-for-plan`; access `apps_audited`; looks up `find_plan!`; guards `require_marketplace_listing!`; statuses 200/422; errors 422 "Invalid sort: #{params[:sort].inspect}."; side effects metric `GitVault.dogstats.count` (`app/api/marketplace_listing.rb:100-163`)

### marketplace_listing/stubbed.rb (3 missing)

- **GET /marketplace_listing/stubbed/plans**: op `apps/list-plans-stubbed`; access `apps_audited`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/marketplace_listing/stubbed.rb:7-14`)
- **GET /marketplace_listing/stubbed/accounts/:account_id**: op `apps/get-subscription-plan-for-account-stubbed`; access `apps_audited`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/marketplace_listing/stubbed.rb:16-23`)
- **GET /marketplace_listing/stubbed/plans/:plan_id/accounts**: op `apps/list-accounts-for-plan-stubbed`; access `apps_audited`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/marketplace_listing/stubbed.rb:25-32`)

### mobile/uploads.rb (3 missing)

- **POST /mobile/upload/policy**: op `:unreleased`; access `mobile_assets_write_asset`; validation `receive_with_schema`; statuses 404/422; errors 404 "Not Found"; 422 "Invalid content type"; 422 "Upload size is too large"; writes `uploader.create(current_user, data)`; no instrumentation/webhook/job call in the handler body; flags/conditions `storage_cluster_enabled?` (`app/api/mobile/uploads.rb:19-70`)
- **PUT /mobile/upload/assets/:asset_id**: op `:unreleased`; access `mobile_assets_write_asset`; validation `receive_with_schema`; statuses 404; errors 404 "Invalid asset"; no instrumentation/webhook/job call in the handler body (`app/api/mobile/uploads.rb:72-87`)
- **PUT /mobile/upload/repository-files/:file_id**: op `:unreleased`; access `mobile_assets_write_asset`; validation `receive_with_schema`; statuses 404; errors 404 "Invalid repository file"; 404 "Access not allowed"; no instrumentation/webhook/job call in the handler body (`app/api/mobile/uploads.rb:89-108`)

### versions.rb (3 missing)

- **GET /versions**: op `meta/get-all-versions`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/versions.rb:7-20`)
- **GET /versions/latest**: op `meta/get-latest-version`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/versions.rb:23-30`)
- **GET /versions/:version**: op `meta/get-version`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/versions.rb:33-40`)

### codes_of_conduct.rb (2 missing)

- **GET /codes_of_conduct**: op `codes-of-conduct/get-all-codes-of-conduct`; access `public_site_information`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/codes_of_conduct.rb:13-22`)
- **GET /codes_of_conduct/:key**: op `codes-of-conduct/get-conduct-code`; access `public_site_information`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/codes_of_conduct.rb:32-44`)

### dsr_operations.rb (2 missing)

- **POST /exports/dsr/user/:username**: op `dsr/request-export`; access `dsr_export`; guards `forbid_message`; statuses 200/404/409/500; errors 409 "Data export already in progress"; 500 "Something went wrong."; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/dsr_operations.rb:6-42`)
- **GET /exports/dsr/user/:username**: op `dsr/request-status`; access `dsr_export`; guards `forbid_message`; statuses 404; errors 404 "No export exists"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/dsr_operations.rb:44-84`)

### gitignore_templates.rb (2 missing)

- **GET /gitignore/templates**: op `gitignore/get-all-templates`; access `public_site_information`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/gitignore_templates.rb:5-9`)
- **GET /gitignore/templates/:key**: op `gitignore/get-template`; access `public_site_information`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/gitignore_templates.rb:11-23`)

### graph_ql.rb (2 missing)

- **POST /graphql**: op `:ignored`; side effects instrument `in`, instrument `response`, metric `GitVault.dogstats.distribution` (`app/api/graph_ql.rb:27-68`)
- **GET /graphql**: op `:ignored`; no instrumentation/webhook/job call in the handler body (`app/api/graph_ql.rb:70-89`)

### internal/multi_tenant_provisioning_requests.rb (2 missing)

- **GET /internal/multi_tenant_provisioning_requests/:region/:subdomain**: op `:internal`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_tenant_provisioning_requests.rb:22-44`)
- **DELETE /internal/multi_tenant_provisioning_requests/:region/:subdomain**: op `:internal`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/multi_tenant_provisioning_requests.rb:46-76`)

### licenses.rb (2 missing)

- **GET /licenses**: op `licenses/get-all-commonly-used`; access `public_site_information`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/licenses.rb:12-19`)
- **GET /licenses/:key**: op `licenses/get`; access `public_site_information`; looks up `find_license!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/licenses.rb:21-27`)

### markdown.rb (2 missing)

- **POST /markdown/raw**: op `markdown/render-raw`; access `apps_audited`; statuses 403/415; errors 415 "Invalid request media type (expecting 'text/plain')"; no instrumentation/webhook/job call in the handler body (`app/api/markdown.rb:15-34`)
- **POST /markdown**: op `markdown/render`; access `apps_audited`; validation `receive_with_schema`; statuses 403/422; errors 422 "Missing or invalid 'text' attribute in JSON request"; no instrumentation/webhook/job call in the handler body (`app/api/markdown.rb:36-67`)

### mobile/support.rb (2 missing)

- **POST /mobile/support-token**: op `:internal`; access `mobile_support_token`; statuses 404; errors 404 "Not enabled for Enterprise"; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/mobile/support.rb:6-19`)
- **GET /mobile/support-token**: op `:internal`; validation `verify_signed_auth_token`; statuses 404; errors 404 "Not enabled for Enterprise"; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/mobile/support.rb:23-40`)

### mona_lisa_octocat.rb (2 missing)

- **GET /octocat**: op `meta/get-octocat`; access `apps_audited`; no instrumentation/webhook/job call in the handler body (`app/api/mona_lisa_octocat.rb:5-17`)
- **GET /zen**: op `meta/get-zen`; access `apps_audited`; no instrumentation/webhook/job call in the handler body (`app/api/mona_lisa_octocat.rb:19-27`)

### third_party/mailchimp.rb (2 missing)

- **GET /third-party/mailchimp/webhook**: op `:internal`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/third_party/mailchimp.rb:13-18`)
- **POST /third-party/mailchimp/webhook**: op `:internal`; statuses 202; side effects job `MailchimpWebhookJob` (`app/api/third_party/mailchimp.rb:24-36`)

### alive.rb (1 missing)

- **GET /alive_internal/websocket-url**: op `:internal`; access `alive_events_subscriber`; no instrumentation/webhook/job call in the handler body (`app/api/alive.rb:6-17`)

### classroom/assignments.rb (1 missing)

- **GET /classroom/user/assignments**: op `classroom/list-user-assignments`; access `list_repos`; statuses 200; side effects metric `GitVault.dogstats.time` (`app/api/classroom/assignments.rb:14-67`)

### hub.rb (1 missing)

- **POST /hub**: op `:deprecated`; access `authenticated_user`; guards `reject_invalid_host!`, `reject_invalid_hub_parameter!`, `reject_invalid_event!`, `reject_repository_not_found!`; statuses 204/404/422; writes `hook.add_events(event)`; `hook.remove_events(event)`; no instrumentation/webhook/job call in the handler body (`app/api/hub.rb:33-122`)

### internal/assets.rb (1 missing)

- **POST /internal/assets/archives**: op `:internal`; validation `verify_and_receive`; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets.rb:7-21`)

### internal/assets_auth.rb (1 missing)

- **GET /internal/assets/user/auth/:user_id/:guid**: op `:internal`; access `read_user_assets`; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_auth.rb:10-15`)

### internal/assets_media.rb (1 missing)

- **GET /internal/assets/media/:user/:repo/?***: op `:internal`; access `get_media_blob`; validation `verify_auth_token`; statuses 200/404; errors 404 "invalid ref from #{GitVault::JSON.encode content_path}"; no instrumentation/webhook/job call in the handler body (`app/api/internal/assets_media.rb:12-41`)

### internal/code_coverage_agent.rb (1 missing)

- **GET /internal/code-coverage-agent/integration**: op `:internal`; statuses 404; errors 404 "The Code Coverage Agent integration could not be found."; no instrumentation/webhook/job call in the handler body (`app/api/internal/code_coverage_agent.rb:10-15`)

### internal/email_bounce.rb (1 missing)

- **POST /internal/email_bounce**: op `:internal`; statuses 202/400/404; errors 400 "Parameter #{param} is required"; 404 "No user with that email was found"; side effects metric `GitVault.dogstats.increment` (`app/api/internal/email_bounce.rb:28-59`)

### internal/entra_user_licensed_for_ghe.rb (1 missing)

- **POST /internal/has_ghe_license_by_entra_id**: op `:internal`; statuses 200/400/500; errors 400 "Invalid entra_object_id parameter"; no instrumentation/webhook/job call in the handler body (`app/api/internal/entra_user_licensed_for_ghe.rb:40-76`)

### internal/global_flags.rb (1 missing)

- **GET /internal/global_flags**: op `:internal`; access `list_global_flags`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/global_flags.rb:24-36`)

### internal/graph_ql_operations.rb (1 missing)

- **POST /internal/graphql/operations**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/graph_ql_operations.rb:7-15`)

### internal/marketplace_analytics.rb (1 missing)

- **POST /internal/marketplace/traffic_analytics_ready**: op `:internal`; statuses 202/400; errors 400 "Parameter 'date' is required"; side effects job `UpdateMarketplaceInsightsJob`, metric `GitVault.dogstats.increment` (`app/api/internal/marketplace_analytics.rb:15-24`)

### internal/media_app.rb (1 missing)

- **POST /internal/media/transitions**: op `:internal`; validation `verify_and_receive`, `verify_blob`; statuses 400; errors 400 "Media Transition #{transition_id.inspect} does not exist"; 400 "Media Transition #{transition_id.inspect} was not #{op.inspect}"; 400 "Media Transition #{transition_id.inspect} does not match blob #{blob_id.inspect}"; no instrumentation/webhook/job call in the handler body (`app/api/internal/media_app.rb:7-37`)

### internal/ui_manifests.rb (1 missing)

- **POST /internal/ui_manifests/update**: op `:internal`; validation `receive(Hash, required: true`; statuses 200/400/404; errors 404 "Not enabled for Enterprise"; 400 "Missing target"; 400 "Missing Git SHA"; 400 "Missing manifest"; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/internal/ui_manifests.rb:5-30`)

### status.rb (1 missing)

- **GET /status**: op `:internal`; access `public_site_information`; no instrumentation/webhook/job call in the handler body (`app/api/status.rb:5-14`)

## Out of scope (counted only)

259 legacy routes are out of scope and excluded from every area file:

- Copilot / AI (incl. agents, models, embeddings, ai-scan): 170
- Codespaces / cloud environments: 76
- Spark (runtime/*): 13

Rule: file path matches copilot|codespace|github_models|runtime/|vscode|agent_ secrets/variables|code_scanning_ai_scan, or the route path contains copilot|codespaces|cloud-environments|vscs_internal|vsc_internal|codespaces_internal|/runtime/|/agents/, or a `service_proxy.rb` chunks/embeddings/agents route. All are missing in Rust.
