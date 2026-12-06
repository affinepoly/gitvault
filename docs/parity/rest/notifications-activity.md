# REST gap inventory: notifications-activity

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **60**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 41
- partial (unmounted): 0
- missing: 19

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/events` | events.rb:14 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:93 |
| GET | `/repos/{owner}/{repo}/events` | `/repositories/:repository_id/events` | events.rb:52 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:95 |
| GET | `/repos/{owner}/{repo}/events/issues` | `/repositories/:repository_id/events/issues` | events.rb:92 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:97 |
| GET | `same` | `/networks/:owner/:repo/events` | events.rb:135 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:99 |
| GET | `/orgs/{org}/events` | `/organizations/:organization_id/events` | events.rb:179 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:101 |
| GET | `/users/{username}/received_events` | `/user/:user_id/received_events` | events.rb:221 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:103 |
| GET | `/users/{username}/events` | `/user/:user_id/events` | events.rb:305 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:107 |
| GET | `/users/{username}/events/orgs/:org` | `/user/:user_id/events/orgs/:org` | events.rb:370 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:111 |
| GET | `/users/{username}/received_events/public` | `/user/:user_id/received_events/public` | events.rb:418 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:105 |
| GET | `/users/{username}/events/public` | `/user/:user_id/events/public` | events.rb:466 | ported-unmounted | crates/api/gitvault-api-activity/src/lib.rs:109 |
| GET | `same` | `/feeds` | feeds.rb:6 | missing | - |
| GET | `same` | `/notifications` | notifications.rb:27 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:80 |
| PUT | `same` | `/notifications` | notifications.rb:55 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:80 |
| GET | `same` | `/notifications/repositories` | notifications.rb:92 | missing | - |
| GET | `same` | `/notifications/threads/:thread_id` | notifications.rb:129 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:84 |
| PATCH | `same` | `/notifications/threads/:thread_id` | notifications.rb:162 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:84 |
| POST | `same` | `/notifications/threads/:thread_id` | notifications.rb:162 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:84 |
| DELETE | `same` | `/notifications/threads/:thread_id` | notifications.rb:202 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:84 |
| GET | `/repos/{owner}/{repo}/notifications` | `/repositories/:repository_id/notifications` | notifications.rb:240 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:99 |
| PUT | `/repos/{owner}/{repo}/notifications` | `/repositories/:repository_id/notifications` | notifications.rb:257 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:99 |
| GET | `same` | `/notifications/threads` | notifications.rb:294 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:82 |
| GET | `same` | `/notifications/threads/:thread_id/subscription` | notifications.rb:306 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:92 |
| PUT | `same` | `/notifications/threads/:thread_id/subscription` | notifications.rb:341 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:92 |
| DELETE | `same` | `/notifications/threads/:thread_id/subscription` | notifications.rb:399 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:92 |
| GET | `/repos/{owner}/{repo}/subscription` | `/repositories/:repository_id/subscription` | notifications.rb:433 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:101 |
| PUT | `/repos/{owner}/{repo}/subscription` | `/repositories/:repository_id/subscription` | notifications.rb:455 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:101 |
| DELETE | `/repos/{owner}/{repo}/subscription` | `/repositories/:repository_id/subscription` | notifications.rb:500 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:101 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/reactions` | `/repositories/:repository_id/issues/:issue_number/reactions` | reactions.rb:40 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:197 |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/reactions` | `/repositories/:repository_id/issues/:issue_number/reactions` | reactions.rb:93 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:197 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/reactions/:reaction_id` | `/repositories/:repository_id/issues/:issue_number/reactions/:reaction_id` | reactions.rb:131 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:202 |
| GET | `/repos/{owner}/{repo}/issues/comments/:comment_id/reactions` | `/repositories/:repository_id/issues/comments/:comment_id/reactions` | reactions.rb:167 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:187 |
| POST | `/repos/{owner}/{repo}/issues/comments/:comment_id/reactions` | `/repositories/:repository_id/issues/comments/:comment_id/reactions` | reactions.rb:195 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:187 |
| DELETE | `/repos/{owner}/{repo}/issues/comments/:comment_id/reactions/:reaction_id` | `/repositories/:repository_id/issues/comments/:comment_id/reactions/:reaction_id` | reactions.rb:232 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:192 |
| GET | `/repos/{owner}/{repo}/activity` | `/repositories/:repository_id/activity` | repository_activities.rb:9 | missing | - |
| GET | `same` | `/user/starred` | repository_activity_stars.rb:14 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:195 |
| GET | `same` | `/user/watched` | repository_activity_stars.rb:42 | missing | - |
| GET | `/users/{username}/starred` | `/user/:user_id/starred` | repository_activity_stars.rb:69 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:203 |
| GET | `/users/{username}/watched` | `/user/:user_id/watched` | repository_activity_stars.rb:98 | missing | - |
| GET | `same` | `/user/starred/:owner/:repo` | repository_activity_stars.rb:126 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:198 |
| GET | `same` | `/user/watched/:owner/:repo` | repository_activity_stars.rb:144 | missing | - |
| PUT | `same` | `/user/starred/:owner/:repo` | repository_activity_stars.rb:163 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:198 |
| PUT | `same` | `/user/watched/:owner/:repo` | repository_activity_stars.rb:189 | missing | - |
| DELETE | `same` | `/user/starred/:owner/:repo` | repository_activity_stars.rb:207 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:198 |
| DELETE | `same` | `/user/watched/:owner/:repo` | repository_activity_stars.rb:230 | missing | - |
| GET | `/repos/{owner}/{repo}/stargazers/count` | `/repositories/:repository_id/stargazers/count` | repository_activity_stars.rb:248 | missing | - |
| GET | `/repos/{owner}/{repo}/stargazers/history` | `/repositories/:repository_id/stargazers/history` | repository_activity_stars.rb:260 | missing | - |
| GET | `/repos/{owner}/{repo}/stargazers` | `/repositories/:repository_id/stargazers` | repository_activity_stars.rb:290 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:193 |
| GET | `/repos/{owner}/{repo}/watchers` | `/repositories/:repository_id/watchers` | repository_activity_stars.rb:339 | missing | - |
| GET | `same` | `/user/subscriptions` | repository_activity_subscriptions.rb:10 | missing | - |
| GET | `/users/{username}/subscriptions` | `/user/:user_id/subscriptions` | repository_activity_subscriptions.rb:33 | missing | - |
| GET | `same` | `/user/subscriptions/:owner/:repo` | repository_activity_subscriptions.rb:74 | missing | - |
| PUT | `same` | `/user/subscriptions/:owner/:repo` | repository_activity_subscriptions.rb:98 | missing | - |
| DELETE | `same` | `/user/subscriptions/:owner/:repo` | repository_activity_subscriptions.rb:116 | missing | - |
| GET | `/repos/{owner}/{repo}/subscribers` | `/repositories/:repository_id/subscribers` | repository_activity_subscriptions.rb:134 | ported-unmounted | crates/api/gitvault-api-notify/src/lib.rs:108 |
| GET | `/repos/{owner}/{repo}/comments/:comment_id/reactions` | `/repositories/:repository_id/comments/:comment_id/reactions` | repository_commit_comment_reactions.rb:8 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:166 |
| POST | `/repos/{owner}/{repo}/comments/:comment_id/reactions` | `/repositories/:repository_id/comments/:comment_id/reactions` | repository_commit_comment_reactions.rb:32 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:166 |
| DELETE | `/repos/{owner}/{repo}/comments/:comment_id/reactions/:reaction_id` | `/repositories/:repository_id/comments/:comment_id/reactions/:reaction_id` | repository_commit_comment_reactions.rb:64 | ported-unmounted | crates/api/gitvault-api-commit-comments/src/lib.rs:171 |
| GET | `/repos/{owner}/{repo}/releases/:release_id/reactions` | `/repositories/:repository_id/releases/:release_id/reactions` | repository_release_reactions.rb:8 | missing | - |
| POST | `/repos/{owner}/{repo}/releases/:release_id/reactions` | `/repositories/:repository_id/releases/:release_id/reactions` | repository_release_reactions.rb:27 | missing | - |
| DELETE | `/repos/{owner}/{repo}/releases/:release_id/reactions/:reaction_id` | `/repositories/:repository_id/releases/:release_id/reactions/:reaction_id` | repository_release_reactions.rb:49 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### repository_activity_stars.rb (8 missing)

- **GET /user/watched**: op `:deprecated`; access `list_user_starred`; guards `require_authentication!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:42-66`)
- **GET /user/:user_id/watched**: op `:deprecated`; access `list_starred`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:98-123`)
- **GET /user/watched/:owner/:repo**: op `:deprecated`; access `get_star`; guards `require_authentication!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:144-160`)
- **PUT /user/watched/:owner/:repo**: op `:deprecated`; access `star`; guards `require_authentication!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:189-204`)
- **DELETE /user/watched/:owner/:repo**: op `:deprecated`; access `unstar`; guards `require_authentication!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:230-245`)
- **GET /repositories/:repository_id/stargazers/count**: op `activity/get-stargazer-count-for-repo`; access `get_repo`; looks up `find_repo!`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:248-257`)
- **GET /repositories/:repository_id/stargazers/history**: op `activity/get-stargazer-history-for-repo`; access `get_repo_stats`; looks up `find_repo!`; statuses 404/422; errors 422 "Pagination is limited to #{STAR_HISTORY_MAX_PAGE} pages."; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_stars.rb:260-287`)
- **GET /repositories/:repository_id/watchers**: op `:deprecated`; access `list_watchers_with_write_access`, `list_stargazers`; looks up `find_repo!`; statuses 200/403; errors 403 "You do not have permission to view the watchers of this repository"; side effects instrument `notifications.telemetry`, hydro event `notifications.telemetry` (`app/api/repository_activity_stars.rb:339-381`)

### repository_activity_subscriptions.rb (5 missing)

- **GET /user/subscriptions**: op `activity/list-watched-repos-for-authenticated-user`; access `list_user_watched`; guards `require_authentication!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_subscriptions.rb:10-30`)
- **GET /user/:user_id/subscriptions**: op `activity/list-repos-watched-by-user`; access `list_watched`; looks up `find_user!`; statuses 200/204; side effects instrument `notifications.telemetry`, hydro event `notifications.telemetry` (`app/api/repository_activity_subscriptions.rb:33-71`)
- **GET /user/subscriptions/:owner/:repo**: op `:deprecated`; access `read_user_repo_subscription`; guards `require_authentication!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_subscriptions.rb:74-95`)
- **PUT /user/subscriptions/:owner/:repo**: op `:deprecated`; access `write_user_repo_subscription`; guards `require_authentication!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_subscriptions.rb:98-113`)
- **DELETE /user/subscriptions/:owner/:repo**: op `:deprecated`; access `write_user_repo_subscription`; guards `require_authentication!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/repository_activity_subscriptions.rb:116-131`)

### repository_release_reactions.rb (3 missing)

- **GET /repositories/:repository_id/releases/:release_id/reactions**: op `reactions/list-for-release`; access `get_release`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_release_reactions.rb:8-24`)
- **POST /repositories/:repository_id/releases/:release_id/reactions**: op `reactions/create-for-release`; access `create_release_reaction`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200/201/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_release_reactions.rb:27-46`)
- **DELETE /repositories/:repository_id/releases/:release_id/reactions/:reaction_id**: op `reactions/delete-for-release`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_release_reactions.rb:49-78`)

### feeds.rb (1 missing)

- **GET /feeds**: op `activity/get-feeds`; access `public_site_information`; writes `links.update link_args`; `feeds.update feed_args`; `feeds.update security_advisories_url: security_advisories_href`; `links.update security_advisories: atom_link(security_advisories_href)`; no instrumentation/webhook/job call in the handler body (`app/api/feeds.rb:6-91`)

### notifications.rb (1 missing)

- **GET /notifications/repositories**: op `:internal`; access `notification_dashboard`; statuses 200; writes `span.set_attribute("unauthorized_sso_org_ids_count", unauthorized_sso_org_ids.count)`; side effects metric `GitVault.dogstats.distribution_timing_since` (`app/api/notifications.rb:92-126`)

### repository_activities.rb (1 missing)

- **GET /repositories/:repository_id/activity**: op `repos/list-activities`; access `list_activities`; statuses 200/408; errors 408 "The query timed out. Please adjust your filters or try a shorter time period."; writes `@links.add_current({ after: pushes_collection.end_cursor, before: nil, per_page: pagination[:per_page] == DEFA`; `@links.add_current({ before: pushes_collection.start_cursor, after: nil, per_page: pagination[:per_page] == DE`; no instrumentation/webhook/job call in the handler body (`app/api/repository_activities.rb:9-39`)

