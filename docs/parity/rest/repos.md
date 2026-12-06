# REST gap inventory: repos

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **97**
- ported+mounted: 17
- partial (mounted): 2
- ported-unmounted: 27
- partial (unmounted): 0
- missing: 51

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/announcement` | `/repositories/:repository_id/announcement` | announcement_banners.rb:9 | missing | - |
| PATCH | `/repos/{owner}/{repo}/announcement` | `/repositories/:repository_id/announcement` | announcement_banners.rb:24 | missing | - |
| DELETE | `/repos/{owner}/{repo}/announcement` | `/repositories/:repository_id/announcement` | announcement_banners.rb:39 | missing | - |
| GET | `/repos/{owner}/{repo}/codeowners/errors` | `/repositories/:repository_id/codeowners/errors` | codeowners.rb:6 | missing | - |
| GET | `/repos/{owner}/{repo}/discussions/:discussion_number` | `/repositories/:repository_id/discussions/:discussion_number` | discussions.rb:6 | ported-unmounted | crates/api/gitvault-api-discussions/src/lib.rs:98 |
| GET | `/repos/{owner}/{repo}/discussions` | `/repositories/:repository_id/discussions` | discussions.rb:23 | ported-unmounted | crates/api/gitvault-api-discussions/src/lib.rs:97 |
| GET | `/repos/{owner}/{repo}/discussions/:discussion_number/comments` | `/repositories/:repository_id/discussions/:discussion_number/comments` | discussions.rb:41 | ported-unmounted | crates/api/gitvault-api-discussions/src/lib.rs:99 |
| GET | `same` | `/languages` | languages.rb:5 | missing | - |
| PUT | `/repos/{owner}/{repo}/import` | `/repositories/:repository_id/import` | porter.rb:40 | missing | - |
| DELETE | `/repos/{owner}/{repo}/import` | `/repositories/:repository_id/import` | porter.rb:70 | missing | - |
| GET | `/repos/{owner}/{repo}/import` | `/repositories/:repository_id/import` | porter.rb:85 | missing | - |
| GET | `/repos/{owner}/{repo}/import/authors` | `/repositories/:repository_id/import/authors` | porter.rb:95 | missing | - |
| PATCH | `/repos/{owner}/{repo}/import/authors/:author_id` | `/repositories/:repository_id/import/authors/:author_id` | porter.rb:105 | missing | - |
| PATCH | `/repos/{owner}/{repo}/import` | `/repositories/:repository_id/import` | porter.rb:146 | missing | - |
| GET | `/repos/{owner}/{repo}/import/large_files` | `/repositories/:repository_id/import/large_files` | porter.rb:161 | missing | - |
| GET | `same` | `/user/repos` | repositories.rb:43 | missing | - |
| GET | `/users/{username}/repos` | `/user/:user_id/repos` | repositories.rb:180 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:84 |
| GET | `/orgs/{org}/repos` | `/organizations/:organization_id/repos` | repositories.rb:229 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:86 |
| GET | `/repos/{owner}/{repo}` | `/repositories/:repository_id` | repositories.rb:389 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:74 |
| POST | `same` | `/user/repos` | repositories.rb:442 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:82 |
| POST | `/orgs/{org}/repos` | `/organizations/:organization_id/repos` | repositories.rb:548 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:86 |
| POST | `/repos/{owner}/{repo}/generate` | `/repositories/:template_repository_id/generate` | repositories.rb:725 | missing | - |
| POST | `/repos/{owner}/{repo}/transfer` | `/repositories/:repository_id/transfer` | repositories.rb:835 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:207 |
| PATCH | `/repos/{owner}/{repo}` | `/repositories/:repository_id` | repositories.rb:885 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:74 |
| POST | `/repos/{owner}/{repo}` | `/repositories/:repository_id` | repositories.rb:885 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:74 |
| DELETE | `/repos/{owner}/{repo}` | `/repositories/:repository_id` | repositories.rb:1228 | ported+mounted | crates/api/gitvault-api/src/repos/mod.rs:74 |
| GET | `/repos/{owner}/{repo}/contributors` | `/repositories/:repository_id/contributors` | repositories.rb:1268 | missing | - |
| GET | `/repos/{owner}/{repo}/teams` | `/repositories/:repository_id/teams` | repositories.rb:1291 | missing | - |
| GET | `/repos/{owner}/{repo}/languages` | `/repositories/:repository_id/languages` | repositories.rb:1306 | missing | - |
| GET | `/repos/{owner}/{repo}/tags` | `/repositories/:repository_id/tags` | repositories.rb:1316 | missing | - |
| GET | `/repos/{owner}/{repo}/replicas/caches` | `/repositories/:repository_id/replicas/caches` | repositories.rb:1347 | missing | - |
| GET | `/repos/{owner}/{repo}/forks` | `/repositories/:repository_id/forks` | repositories.rb:1382 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:205 |
| POST | `/repos/{owner}/{repo}/forks` | `/repositories/:repository_id/forks` | repositories.rb:1428 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:205 |
| GET | `/repos/{owner}/{repo}/compare/*` | `/repositories/:repository_id/compare/*` | repositories.rb:1564 | ported+mounted | crates/api/gitvault-api/src/branches/mod.rs:79 |
| GET | `same` | `/repositories` | repositories.rb:1630 | missing | - |
| GET | `/repos/{owner}/{repo}/mentionables/users` | `/repositories/:repository_id/mentionables/users` | repositories.rb:1663 | missing | - |
| GET | `/repos/{owner}/{repo}/autolinks` | `/repositories/:repository_id/autolinks` | repository_autolinks.rb:8 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:171 |
| GET | `/repos/{owner}/{repo}/autolinks/:autolink_id` | `/repositories/:repository_id/autolinks/:autolink_id` | repository_autolinks.rb:17 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:173 |
| POST | `/repos/{owner}/{repo}/autolinks` | `/repositories/:repository_id/autolinks` | repository_autolinks.rb:25 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:171 |
| DELETE | `/repos/{owner}/{repo}/autolinks/:autolink_id` | `/repositories/:repository_id/autolinks/:autolink_id` | repository_autolinks.rb:47 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:173 |
| PUT | `/repos/{owner}/{repo}/code-coverage/action/status` | `/repositories/:repository_id/code-coverage/action/status` | repository_code_coverage_action_status.rb:10 | missing | - |
| PUT | `/repos/{owner}/{repo}/code-coverage/report` | `/repositories/:repository_id/code-coverage/report` | repository_code_coverage_upload.rb:15 | missing | - |
| GET | `/repos/{owner}/{repo}/code-coverage/reports/:coverage_report_id` | `/repositories/:repository_id/code-coverage/reports/:coverage_report_id` | repository_code_coverage_upload.rb:47 | missing | - |
| GET | `/repos/{owner}/{repo}/code-coverage` | `/repositories/:repository_id/code-coverage` | repository_code_coverage_upload.rb:99 | missing | - |
| GET | `/repos/{owner}/{repo}/collaborators` | `/repositories/:repository_id/collaborators` | repository_collaborators.rb:12 | missing | - |
| GET | `/repos/{owner}/{repo}/collaborators/:username` | `/repositories/:repository_id/collaborators/:username` | repository_collaborators.rb:112 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:140 |
| GET | `/repos/{owner}/{repo}/collaborators/:username/permission` | `/repositories/:repository_id/collaborators/:username/permission` | repository_collaborators.rb:147 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:142 |
| PUT | `/repos/{owner}/{repo}/collaborators/:username` | `/repositories/:repository_id/collaborators/:username` | repository_collaborators.rb:173 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:184 |
| DELETE | `/repos/{owner}/{repo}/collaborators/:username` | `/repositories/:repository_id/collaborators/:username` | repository_collaborators.rb:292 | missing | - |
| GET | `/repos/{owner}/{repo}/comments` | `/repositories/:repository_id/comments` | repository_commit_comments.rb:10 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:158 |
| GET | `/repos/{owner}/{repo}/commits/*/comments` | `/repositories/:repository_id/commits/*/comments` | repository_commit_comments.rb:54 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:140 |
| POST | `/repos/{owner}/{repo}/comments` | `/repositories/:repository_id/comments` | repository_commit_comments.rb:74 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:158 |
| POST | `/repos/{owner}/{repo}/commits/*/comments` | `/repositories/:repository_id/commits/*/comments` | repository_commit_comments.rb:96 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:140 |
| GET | `/repos/{owner}/{repo}/comments/:comment_id` | `/repositories/:repository_id/comments/:comment_id` | repository_commit_comments.rb:123 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:161 |
| PATCH | `/repos/{owner}/{repo}/comments/:comment_id` | `/repositories/:repository_id/comments/:comment_id` | repository_commit_comments.rb:137 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:161 |
| POST | `/repos/{owner}/{repo}/comments/:comment_id` | `/repositories/:repository_id/comments/:comment_id` | repository_commit_comments.rb:137 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:161 |
| DELETE | `/repos/{owner}/{repo}/comments/:comment_id` | `/repositories/:repository_id/comments/:comment_id` | repository_commit_comments.rb:166 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:161 |
| GET | `/repos/{owner}/{repo}/commits` | `/repositories/:repository_id/commits` | repository_commits.rb:15 | ported+mounted | crates/api/gitvault-api/src/git_objects/mod.rs:88 |
| GET | `/repos/{owner}/{repo}/commits/*/branches-where-head` | `/repositories/:repository_id/commits/*/branches-where-head` | repository_commits.rb:125 | missing | - |
| GET | `/repos/{owner}/{repo}/commits/*/pulls` | `/repositories/:repository_id/commits/*/pulls` | repository_commits.rb:149 | missing | - |
| GET | `/repos/{owner}/{repo}/commits/*` | `/repositories/:repository_id/commits/*` | repository_commits.rb:178 | partial (mounted) | crates/api/gitvault-api/src/git_objects/mod.rs:72 |
| GET | `/repos/{owner}/{repo}/community/profile` | `/repositories/:repository_id/community/profile` | repository_community.rb:12 | missing | - |
| POST | `/repos/{owner}/{repo}/dispatches` | `/repositories/:repository_id/dispatches` | repository_event_dispatches.rb:8 | missing | - |
| GET | `/repos/{owner}/{repo}/hash-algorithm` | `/repositories/:repository_id/hash-algorithm` | repository_hash_algorithm.rb:8 | missing | - |
| GET | `/repos/{owner}/{repo}/immutable-releases` | `/repositories/:repository_id/immutable-releases` | repository_immutable_releases.rb:9 | missing | - |
| PUT | `/repos/{owner}/{repo}/immutable-releases` | `/repositories/:repository_id/immutable-releases` | repository_immutable_releases.rb:27 | missing | - |
| DELETE | `/repos/{owner}/{repo}/immutable-releases` | `/repositories/:repository_id/immutable-releases` | repository_immutable_releases.rb:53 | missing | - |
| POST | `/repos/{owner}/{repo}/immutable-releases/migrations` | `/repositories/:repository_id/immutable-releases/migrations` | repository_immutable_releases.rb:79 | missing | - |
| GET | `/repos/{owner}/{repo}/immutable-releases/migration-status` | `/repositories/:repository_id/immutable-releases/migration-status` | repository_immutable_releases.rb:118 | missing | - |
| GET | `/repos/{owner}/{repo}/keys` | `/repositories/:repository_id/keys` | repository_keys.rb:9 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:167 |
| GET | `/repos/{owner}/{repo}/keys/:key_id` | `/repositories/:repository_id/keys/:key_id` | repository_keys.rb:22 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:169 |
| POST | `/repos/{owner}/{repo}/keys` | `/repositories/:repository_id/keys` | repository_keys.rb:33 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:167 |
| DELETE | `/repos/{owner}/{repo}/keys/:key_id` | `/repositories/:repository_id/keys/:key_id` | repository_keys.rb:67 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:169 |
| GET | `/repos/{owner}/{repo}/releases` | `/repositories/:repository_id/releases` | repository_releases.rb:18 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:304 |
| GET | `/repos/{owner}/{repo}/releases/latest` | `/repositories/:repository_id/releases/latest` | repository_releases.rb:48 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:309 |
| GET | `/repos/{owner}/{repo}/releases/tags/*` | `/repositories/:repository_id/releases/tags/*` | repository_releases.rb:65 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:311 |
| GET | `/repos/{owner}/{repo}/releases/:release_id` | `/repositories/:repository_id/releases/:release_id` | repository_releases.rb:83 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:313 |
| DELETE | `/repos/{owner}/{repo}/releases/:release_id` | `/repositories/:repository_id/releases/:release_id` | repository_releases.rb:101 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:313 |
| POST | `/repos/{owner}/{repo}/releases/generate-notes` | `/repositories/:repository_id/releases/generate-notes` | repository_releases.rb:125 | missing | - |
| PATCH | `/repos/{owner}/{repo}/releases/:release_id` | `/repositories/:repository_id/releases/:release_id` | repository_releases.rb:185 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:313 |
| POST | `/repos/{owner}/{repo}/releases/:release_id` | `/repositories/:repository_id/releases/:release_id` | repository_releases.rb:185 | ported+mounted | crates/api/gitvault-api/src/releases/mod.rs:313 |
| POST | `/repos/{owner}/{repo}/releases` | `/repositories/:repository_id/releases` | repository_releases.rb:244 | partial (mounted) | crates/api/gitvault-api/src/releases/mod.rs:304 |
| GET | `/repos/{owner}/{repo}/releases/:release_id/assets` | `/repositories/:repository_id/releases/:release_id/assets` | repository_releases.rb:303 | missing | - |
| GET | `/repos/{owner}/{repo}/releases/assets/:asset_id` | `/repositories/:repository_id/releases/assets/:asset_id` | repository_releases.rb:321 | missing | - |
| PATCH | `/repos/{owner}/{repo}/releases/assets/:asset_id` | `/repositories/:repository_id/releases/assets/:asset_id` | repository_releases.rb:348 | missing | - |
| DELETE | `/repos/{owner}/{repo}/releases/assets/:asset_id` | `/repositories/:repository_id/releases/assets/:asset_id` | repository_releases.rb:401 | missing | - |
| GET | `/repos/{owner}/{repo}/stats/contributors` | `/repositories/:repository_id/stats/contributors` | repository_stats.rb:6 | missing | - |
| GET | `/repos/{owner}/{repo}/stats/commit_activity` | `/repositories/:repository_id/stats/commit_activity` | repository_stats.rb:30 | missing | - |
| GET | `/repos/{owner}/{repo}/stats/code_frequency` | `/repositories/:repository_id/stats/code_frequency` | repository_stats.rb:54 | missing | - |
| GET | `/repos/{owner}/{repo}/stats/punch_card` | `/repositories/:repository_id/stats/punch_card` | repository_stats.rb:80 | missing | - |
| GET | `/repos/{owner}/{repo}/stats/participation` | `/repositories/:repository_id/stats/participation` | repository_stats.rb:103 | missing | - |
| GET | `/repos/{owner}/{repo}/topics` | `/repositories/:repository_id/topics` | topics.rb:24 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:175 |
| PUT | `/repos/{owner}/{repo}/topics` | `/repositories/:repository_id/topics` | topics.rb:61 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:175 |
| GET | `/repos/{owner}/{repo}/traffic/popular/referrers` | `/repositories/:repository_id/traffic/popular/referrers` | traffic.rb:13 | missing | - |
| GET | `/repos/{owner}/{repo}/traffic/popular/paths` | `/repositories/:repository_id/traffic/popular/paths` | traffic.rb:21 | missing | - |
| GET | `/repos/{owner}/{repo}/traffic/clones` | `/repositories/:repository_id/traffic/clones` | traffic.rb:29 | missing | - |
| GET | `/repos/{owner}/{repo}/traffic/views` | `/repositories/:repository_id/traffic/views` | traffic.rb:43 | missing | - |

## Partial routes: what is missing

- **GET /repositories/:repository_id/commits/*** (partial (mounted)). Rust gap: diff/patch media types answer 415 (crates/api/gitvault-api/src/git_objects/handlers.rs:437-438); the commits/*/branches-where-head and commits/*/pulls suffixes are 404 (crates/api/gitvault-api/src/git_objects/handlers.rs:426-427). Legacy handler: op `repos/get-commit`; access `get_commit`; looks up `find_repo!`, `find_commit!`; guards `ensure_repo_content!`; statuses 200/404/422; errors 422 "Git object is in an invalid state"; writes `diff.add_delta_indexes((delta_index_from...delta_index_to).to_a)`; no instrumentation/webhook/job call in the handler body; flags/conditions `show_pusher_on_commit_detail` (`app/api/repository_commits.rb:178-249`)
- **POST /repositories/:repository_id/releases** (partial (mounted)). Rust gap: assets, release-notes generation, discussions and reactions are not ported (crates/api/gitvault-api/src/releases/mod.rs:1-3). Legacy handler: op `repos/create-release`; access `create_release`; looks up `find_repo!`; guards `ensure_repo_writable!`; validation `receive_with_schema`; statuses 201/404/422; errors 404 "Discussions are not enabled on this repository."; 404 "Discussion could not be created. Make sure you passed a valid category name."; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:244-300`)

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### repositories.rb (9 missing)

- **GET /user/repos**: op `repos/list-for-authenticated-user`; access `list_repos`; statuses 200/422; errors 422 "If you specify visibility or affiliation, you cannot specify type."; writes `type = params.delete("type")`; side effects metric `GitVault.dogstats.time` (`app/api/repositories.rb:43-177`)
- **POST /repositories/:template_repository_id/generate**: op `repos/create-using-template`; access `get_repo`, `create_repo_from_template`, `create_repo_for_org_from_template`; looks up `find_template_repo!`; validation `receive_with_schema`; statuses 201/403/404/422; errors 404 "Invalid owner"; 422 "Invalid owner. Owner must be a user or organization."; 422 "Public repositories are not permitted for Enterprise Managed Users."; 422 "Public repositories are not permitted for Enterprise Managed Organizations."; no instrumentation/webhook/job call in the handler body (`app/api/repositories.rb:725-832`)
- **GET /repositories/:repository_id/contributors**: op `repos/list-contributors`; access `list_contributors`; looks up `find_repo!`; statuses 200/204/403; errors 403 "The history or contributor list is too large to "; side effects metric `GitVault.dogstats.time` (`app/api/repositories.rb:1268-1288`)
- **GET /repositories/:repository_id/teams**: op `repos/list-teams`; access `list_repo_teams`; looks up `find_repo!`; statuses 200; writes `BusinessTeam.set_organization_context_for_business_teams(teams, repo.organization) if repo.organization.presen`; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/repositories.rb:1291-1303`)
- **GET /repositories/:repository_id/languages**: op `repos/list-languages`; access `list_languages`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/repositories.rb:1306-1313`)
- **GET /repositories/:repository_id/tags**: op `repos/list-tags`; access `list_tags`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/repositories.rb:1316-1344`)
- **GET /repositories/:repository_id/replicas/caches**: op `repos/list-cache-info`; access `list_repo_cache_info`; looks up `find_repo!`; statuses 404; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise_only_api_enabled?` (`app/api/repositories.rb:1347-1379`)
- **GET /repositories**: op `repos/list-public`; access `public_site_information`; statuses 200; writes `@links.add_dump_pagination(repos.last)`; no instrumentation/webhook/job call in the handler body (`app/api/repositories.rb:1630-1661`)
- **GET /repositories/:repository_id/mentionables/users**: op `:unreleased`; access `get_repo`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repositories.rb:1663-1672`)

### porter.rb (7 missing)

- **PUT /repositories/:repository_id/import**: op `migrations/start-import`; access `manage_import_writer`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200/403/422; errors 403 "User must have workflow scope in order to import a repository."; side effects instrument `porter.import_created`, hydro event `porter.import_created` (`app/api/porter.rb:40-67`)
- **DELETE /repositories/:repository_id/import**: op `migrations/cancel-import`; access `manage_import_writer`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:70-82`)
- **GET /repositories/:repository_id/import**: op `migrations/get-import-status`; access `manage_import_reader`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:85-92`)
- **GET /repositories/:repository_id/import/authors**: op `migrations/get-commit-authors`; access `manage_import_reader`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:95-102`)
- **PATCH /repositories/:repository_id/import/authors/:author_id**: op `migrations/map-commit-author`; access `manage_import_writer`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:105-115`)
- **PATCH /repositories/:repository_id/import**: op `migrations/update-import`; access `manage_import_writer`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:146-158`)
- **GET /repositories/:repository_id/import/large_files**: op `migrations/get-large-files`; access `manage_import_reader`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/porter.rb:161-168`)

### repository_immutable_releases.rb (5 missing)

- **GET /repositories/:repository_id/immutable-releases**: op `repos/check-immutable-releases`; access `read_repo_immutable_releases`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_immutable_releases.rb:9-24`)
- **PUT /repositories/:repository_id/immutable-releases**: op `repos/enable-immutable-releases`; access `edit_repo`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204/409; errors 409 "Immutable releases are enforced by the repository owner."; no instrumentation/webhook/job call in the handler body (`app/api/repository_immutable_releases.rb:27-50`)
- **DELETE /repositories/:repository_id/immutable-releases**: op `repos/disable-immutable-releases`; access `edit_repo`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204/409; errors 409 "Immutable releases are enforced by the repository owner."; no instrumentation/webhook/job call in the handler body (`app/api/repository_immutable_releases.rb:53-76`)
- **POST /repositories/:repository_id/immutable-releases/migrations**: op `repos/create-immutable-releases-migration`; access `edit_repo`; looks up `find_repo!`; statuses 202/404/409/422; errors 422 "Immutable releases must be enabled for the repository before starting a migration."; 409 "A migration is already in progress for this repository."; no instrumentation/webhook/job call in the handler body (`app/api/repository_immutable_releases.rb:79-115`)
- **GET /repositories/:repository_id/immutable-releases/migration-status**: op `repos/get-immutable-releases-migration-status`; access `read_repo_immutable_releases`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_immutable_releases.rb:118-131`)

### repository_releases.rb (5 missing)

- **POST /repositories/:repository_id/releases/generate-notes**: op `repos/generate-release-notes`; access `create_release`; statuses 200/400/500; errors 400 "Missing tag_name parameter"; 400 "Invalid release notes configuration: #{e.errors.join("; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:125-182`)
- **GET /repositories/:repository_id/releases/:release_id/assets**: op `repos/list-release-assets`; access `get_release`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:303-318`)
- **GET /repositories/:repository_id/releases/assets/:asset_id**: op `repos/get-release-asset`; access `get_release`; statuses 200/302/401; errors 401 "Must authenticate to access this API."; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:321-345`)
- **PATCH /repositories/:repository_id/releases/assets/:asset_id**: op `repos/update-release-asset`; access `edit_release`; guards `ensure_repo_writable!`; validation `receive_with_schema`, `verify_digest_hmac`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:348-398`)
- **DELETE /repositories/:repository_id/releases/assets/:asset_id**: op `repos/delete-release-asset`; access `delete_release`; guards `ensure_repo_writable!`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_releases.rb:401-423`)

### repository_stats.rb (5 missing)

- **GET /repositories/:repository_id/stats/contributors**: op `repos/get-contributors-stats`; access `get_repo_stats`; looks up `find_repo!`; statuses 200/202/204; no instrumentation/webhook/job call in the handler body (`app/api/repository_stats.rb:6-27`)
- **GET /repositories/:repository_id/stats/commit_activity**: op `repos/get-commit-activity-stats`; access `get_repo_stats`; looks up `find_repo!`; statuses 202/204; no instrumentation/webhook/job call in the handler body (`app/api/repository_stats.rb:30-51`)
- **GET /repositories/:repository_id/stats/code_frequency**: op `repos/get-code-frequency-stats`; access `get_repo_stats`; looks up `find_repo!`; statuses 202/204/403; no instrumentation/webhook/job call in the handler body (`app/api/repository_stats.rb:54-77`)
- **GET /repositories/:repository_id/stats/punch_card**: op `repos/get-punch-card-stats`; access `get_repo_stats`; looks up `find_repo!`; statuses 202/204; no instrumentation/webhook/job call in the handler body (`app/api/repository_stats.rb:80-100`)
- **GET /repositories/:repository_id/stats/participation**: op `repos/get-participation-stats`; access `get_repo_stats`; looks up `find_repo!`; statuses 202/204; no instrumentation/webhook/job call in the handler body (`app/api/repository_stats.rb:103-126`)

### traffic.rb (4 missing)

- **GET /repositories/:repository_id/traffic/popular/referrers**: op `repos/get-top-referrers`; access `repo_traffic`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/traffic.rb:13-19`)
- **GET /repositories/:repository_id/traffic/popular/paths**: op `repos/get-top-paths`; access `repo_traffic`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/traffic.rb:21-27`)
- **GET /repositories/:repository_id/traffic/clones**: op `repos/get-clones`; access `repo_traffic`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/traffic.rb:29-41`)
- **GET /repositories/:repository_id/traffic/views**: op `repos/get-views`; access `repo_traffic`; looks up `find_repo!`; no instrumentation/webhook/job call in the handler body (`app/api/traffic.rb:43-55`)

### announcement_banners.rb (3 missing)

- **GET /repositories/:repository_id/announcement**: op `announcement-banners/get-announcement-banner-for-repo`; access `read_announcement_banner`; looks up `find_repo!`; guards `ensure_repo_level_feature_flag_enabled`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:9-22`)
- **PATCH /repositories/:repository_id/announcement**: op `announcement-banners/set-announcement-banner-for-repo`; access `write_announcement_banner`; looks up `find_repo!`; guards `ensure_repo_level_feature_flag_enabled`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:24-37`)
- **DELETE /repositories/:repository_id/announcement**: op `announcement-banners/remove-announcement-banner-for-repo`; access `write_announcement_banner`; looks up `find_repo!`; guards `ensure_repo_level_feature_flag_enabled`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:39-52`)

### repository_code_coverage_upload.rb (3 missing)

- **PUT /repositories/:repository_id/code-coverage/report**: op `code-coverage/upload-code-coverage-report`; access `write_code_quality`; looks up `find_repo!`; guards `ensure_read_access!`, `ensure_commit_oid_format!`, `forbid_message`, `deliver_error_if_archived!`; statuses 201/403/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_code_coverage_upload.rb:15-45`)
- **GET /repositories/:repository_id/code-coverage/reports/:coverage_report_id**: op `code-coverage/get-coverage-upload-status`; access `read_code_quality`; looks up `find_repo!`; guards `ensure_read_access!`, `forbid_message`; statuses 400/404; errors 400 "Invalid coverage_report_id format"; 404 "Upload not found."; no instrumentation/webhook/job call in the handler body (`app/api/repository_code_coverage_upload.rb:47-97`)
- **GET /repositories/:repository_id/code-coverage**: op `code-coverage/get-code-coverage`; access `read_code_quality`; looks up `find_repo!`; guards `ensure_read_access!`, `forbid_message`; statuses 200/404; errors 404 "Branch '#{branch_name}' not found."; 404 "Code coverage was not found for branch '#{branch_name}'."; no instrumentation/webhook/job call in the handler body (`app/api/repository_code_coverage_upload.rb:99-153`)

### repository_collaborators.rb (2 missing)

- **GET /repositories/:repository_id/collaborators**: op `repos/list-collaborators`; access `list_collaborators`; looks up `find_repo!`; statuses 200/503; errors 503 "Collaborators for this repository are temporarily unavailable"; side effects metric `GitVault.dogstats.increment`; flags/conditions `repo_list_collaborators_redis_cache` (`app/api/repository_collaborators.rb:12-109`)
- **DELETE /repositories/:repository_id/collaborators/:username**: op `repos/remove-collaborator`; access `remove_collaborator`; looks up `find_repo!`; guards `ensure_repo_writable!`; validation `receive_with_schema`; statuses 204; writes `repo.remove_member(collab, current_user)`; no instrumentation/webhook/job call in the handler body (`app/api/repository_collaborators.rb:292-315`)

### repository_commits.rb (2 missing)

- **GET /repositories/:repository_id/commits/*/branches-where-head**: op `repos/list-branches-for-head-commit`; access `get_commit`; looks up `find_repo!`, `find_commit!`; guards `ensure_repo_content!`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/repository_commits.rb:125-146`)
- **GET /repositories/:repository_id/commits/*/pulls**: op `repos/list-pull-requests-associated-with-commit`; access `list_pull_requests`; looks up `find_repo!`, `find_commit!`; guards `ensure_repo_content!`; statuses 200/404; side effects metric `GitVault.dogstats.time` (`app/api/repository_commits.rb:149-175`)

### codeowners.rb (1 missing)

- **GET /repositories/:repository_id/codeowners/errors**: op `repos/codeowners-errors`; access `get_codeowners_errors`; looks up `find_repo!`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/codeowners.rb:6-28`)

### languages.rb (1 missing)

- **GET /languages**: op `:unreleased`; access `apps_audited`; no instrumentation/webhook/job call in the handler body (`app/api/languages.rb:5-16`)

### repository_code_coverage_action_status.rb (1 missing)

- **PUT /repositories/:repository_id/code-coverage/action/status**: op `:internal`; access `read_code_quality`; looks up `find_repo!`; guards `ensure_read_access!`, `forbid_message`, `ensure_commit_oid_format!`; statuses 200/400/404/422; errors 422 "Missing required fields: #{missing.join(', ')}"; 400 "#{timestamp_field} is not a valid date"; no instrumentation/webhook/job call in the handler body (`app/api/repository_code_coverage_action_status.rb:10-42`)

### repository_community.rb (1 missing)

- **GET /repositories/:repository_id/community/profile**: op `repos/get-community-profile-metrics`; access `view_community_profile`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_community.rb:12-26`)

### repository_event_dispatches.rb (1 missing)

- **POST /repositories/:repository_id/dispatches**: op `repos/create-dispatch-event`; access `create_repo_dispatch`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204/422; errors 422 "client_payload is invalid JSON."; 422 "client_payload is too large."; no instrumentation/webhook/job call in the handler body (`app/api/repository_event_dispatches.rb:8-58`)

### repository_hash_algorithm.rb (1 missing)

- **GET /repositories/:repository_id/hash-algorithm**: op `repos/get-hash-algorithm`; access `get_repo`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_hash_algorithm.rb:8-21`)

