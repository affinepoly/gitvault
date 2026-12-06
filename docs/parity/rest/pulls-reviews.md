# REST gap inventory: pulls-reviews

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **45**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 31
- partial (unmounted): 0
- missing: 14

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/cli_internal/pulls/stacks` | `/repositories/:repository_id/cli_internal/pulls/stacks` | cli_internal.rb:23 | missing | - |
| POST | `/repos/{owner}/{repo}/cli_internal/pulls/stacks` | `/repositories/:repository_id/cli_internal/pulls/stacks` | cli_internal.rb:69 | missing | - |
| PUT | `/repos/{owner}/{repo}/cli_internal/pulls/stacks/:stack_id` | `/repositories/:repository_id/cli_internal/pulls/stacks/:stack_id` | cli_internal.rb:120 | missing | - |
| DELETE | `/repos/{owner}/{repo}/cli_internal/pulls/stacks/:stack_id` | `/repositories/:repository_id/cli_internal/pulls/stacks/:stack_id` | cli_internal.rb:177 | missing | - |
| GET | `/repos/{owner}/{repo}/pulls/comments/:comment_id/reactions` | `/repositories/:repository_id/pulls/comments/:comment_id/reactions` | pull_comment_reactions.rb:8 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:85 |
| POST | `/repos/{owner}/{repo}/pulls/comments/:comment_id/reactions` | `/repositories/:repository_id/pulls/comments/:comment_id/reactions` | pull_comment_reactions.rb:32 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:85 |
| DELETE | `/repos/{owner}/{repo}/pulls/comments/:comment_id/reactions/:reaction_id` | `/repositories/:repository_id/pulls/comments/:comment_id/reactions/:reaction_id` | pull_comment_reactions.rb:64 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:90 |
| GET | `/repos/{owner}/{repo}/pulls/comments` | `/repositories/:repository_id/pulls/comments` | pull_comments.rb:13 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:76 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/comments` | `/repositories/:repository_id/pulls/:pull_number/comments` | pull_comments.rb:34 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:95 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number/comments` | `/repositories/:repository_id/pulls/:pull_number/comments` | pull_comments.rb:130 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:95 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number/comments/:in_reply_to_id/replies` | `/repositories/:repository_id/pulls/:pull_number/comments/:in_reply_to_id/replies` | pull_comments.rb:160 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:97 |
| GET | `/repos/{owner}/{repo}/pulls/comments/:comment_id` | `/repositories/:repository_id/pulls/comments/:comment_id` | pull_comments.rb:188 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:79 |
| PATCH | `/repos/{owner}/{repo}/pulls/comments/:comment_id` | `/repositories/:repository_id/pulls/comments/:comment_id` | pull_comments.rb:211 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:79 |
| POST | `/repos/{owner}/{repo}/pulls/comments/:comment_id` | `/repositories/:repository_id/pulls/comments/:comment_id` | pull_comments.rb:211 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:79 |
| DELETE | `/repos/{owner}/{repo}/pulls/comments/:comment_id` | `/repositories/:repository_id/pulls/comments/:comment_id` | pull_comments.rb:245 | ported-unmounted | crates/api/gitvault-api-review-comments/src/lib.rs:79 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id/events` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id/events` | pull_request_review_events.rb:24 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:197 |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id/dismissals` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id/dismissals` | pull_request_review_events.rb:65 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:202 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number/requested_reviewers` | `/repositories/:repository_id/pulls/:pull_number/requested_reviewers` | pull_request_review_requests.rb:19 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:208 |
| DELETE | `/repos/{owner}/{repo}/pulls/:pull_number/requested_reviewers` | `/repositories/:repository_id/pulls/:pull_number/requested_reviewers` | pull_request_review_requests.rb:100 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:208 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/requested_reviewers` | `/repositories/:repository_id/pulls/:pull_number/requested_reviewers` | pull_request_review_requests.rb:141 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:208 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number/reviews` | `/repositories/:repository_id/pulls/:pull_number/reviews` | pull_request_reviews.rb:29 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:187 |
| DELETE | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id` | pull_request_reviews.rb:115 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:192 |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id` | pull_request_reviews.rb:193 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:192 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/reviews` | `/repositories/:repository_id/pulls/:pull_number/reviews` | pull_request_reviews.rb:244 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:187 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id` | pull_request_reviews.rb:279 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:192 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/reviews/:review_id/comments` | `/repositories/:repository_id/pulls/:pull_number/reviews/:review_id/comments` | pull_request_reviews.rb:303 | missing | - |
| GET | `/repos/{owner}/{repo}/stacks` | `/repositories/:repository_id/stacks` | pull_request_stacks.rb:5 | missing | - |
| GET | `/repos/{owner}/{repo}/stacks/:stack_number` | `/repositories/:repository_id/stacks/:stack_number` | pull_request_stacks.rb:40 | missing | - |
| POST | `/repos/{owner}/{repo}/stacks` | `/repositories/:repository_id/stacks` | pull_request_stacks.rb:61 | missing | - |
| POST | `/repos/{owner}/{repo}/stacks/:stack_number/add` | `/repositories/:repository_id/stacks/:stack_number/add` | pull_request_stacks.rb:105 | missing | - |
| POST | `/repos/{owner}/{repo}/stacks/:stack_number/unstack` | `/repositories/:repository_id/stacks/:stack_number/unstack` | pull_request_stacks.rb:166 | missing | - |
| GET | `/repos/{owner}/{repo}/pulls` | `/repositories/:repository_id/pulls` | pulls.rb:17 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:169 |
| POST | `/repos/{owner}/{repo}/pulls` | `/repositories/:repository_id/pulls` | pulls.rb:221 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:169 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number` | `/repositories/:repository_id/pulls/:pull_number` | pulls.rb:419 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:171 |
| PATCH | `/repos/{owner}/{repo}/pulls/:pull_number` | `/repositories/:repository_id/pulls/:pull_number` | pulls.rb:497 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:171 |
| POST | `/repos/{owner}/{repo}/pulls/:pull_number` | `/repositories/:repository_id/pulls/:pull_number` | pulls.rb:497 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:171 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/merge` | `/repositories/:repository_id/pulls/:pull_number/merge` | pulls.rb:636 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:176 |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/merge` | `/repositories/:repository_id/pulls/:pull_number/merge` | pulls.rb:652 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:176 |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/merge-async` | `/repositories/:repository_id/pulls/:pull_number/merge-async` | pulls.rb:745 | missing | - |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/merge-async/:uuid` | `/repositories/:repository_id/pulls/:pull_number/merge-async/:uuid` | pulls.rb:848 | missing | - |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/update-branch` | `/repositories/:repository_id/pulls/:pull_number/update-branch` | pulls.rb:910 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:181 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/commits` | `/repositories/:repository_id/pulls/:pull_number/commits` | pulls.rb:997 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:183 |
| GET | `/repos/{owner}/{repo}/pulls/:pull_number/files` | `/repositories/:repository_id/pulls/:pull_number/files` | pulls.rb:1017 | ported-unmounted | crates/api/gitvault-api-pulls/src/lib.rs:185 |
| PUT | `/repos/{owner}/{repo}/pulls/:pull_number/archive` | `/repositories/:repository_id/pulls/:pull_number/archive` | pulls.rb:1046 | missing | - |
| DELETE | `/repos/{owner}/{repo}/pulls/:pull_number/archive` | `/repositories/:repository_id/pulls/:pull_number/archive` | pulls.rb:1077 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### pull_request_stacks.rb (5 missing)

- **GET /repositories/:repository_id/stacks**: op `pull-request-stacks/list`; access `read_pull_request_stack`; looks up `find_repo!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/pull_request_stacks.rb:5-38`)
- **GET /repositories/:repository_id/stacks/:stack_number**: op `pull-request-stacks/get`; access `read_pull_request_stack`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/pull_request_stacks.rb:40-59`)
- **POST /repositories/:repository_id/stacks**: op `pull-request-stacks/create`; access `create_pull_request_stack`; looks up `find_repo!`; statuses 201/404/422; writes `result = PullRequests::Stacks.create(ordered_pulls, actor: current_user)`; no instrumentation/webhook/job call in the handler body (`app/api/pull_request_stacks.rb:61-103`)
- **POST /repositories/:repository_id/stacks/:stack_number/add**: op `pull-request-stacks/add`; access `update_pull_request_stack`; looks up `find_repo!`; statuses 200/404/409/422; errors 409 "Stack is currently being modified"; no instrumentation/webhook/job call in the handler body (`app/api/pull_request_stacks.rb:105-164`)
- **POST /repositories/:repository_id/stacks/:stack_number/unstack**: op `pull-request-stacks/unstack`; access `update_pull_request_stack`; looks up `find_repo!`; statuses 200/204/404/409; errors 409 "Stack is currently being modified"; no instrumentation/webhook/job call in the handler body (`app/api/pull_request_stacks.rb:166-212`)

### cli_internal.rb (4 missing)

- **GET /repositories/:repository_id/cli_internal/pulls/stacks**: op `cli-internal/list-pull-request-stacks`; access `list_pull_request_stacks`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/cli_internal.rb:23-67`)
- **POST /repositories/:repository_id/cli_internal/pulls/stacks**: op `cli-internal/create-pull-request-stack`; access `create_pull_request_stack`; looks up `find_repo!`; statuses 201/404/422; errors 404 "Pull requests not found: #{missing.join("; writes `result = PullRequests::Stacks.create(ordered_pulls, actor: current_user)`; no instrumentation/webhook/job call in the handler body (`app/api/cli_internal.rb:69-118`)
- **PUT /repositories/:repository_id/cli_internal/pulls/stacks/:stack_id**: op `cli-internal/update-pull-request-stack`; access `update_pull_request_stack`; looks up `find_repo!`; statuses 200/404; errors 404 "Pull requests not found: #{missing.join("; no instrumentation/webhook/job call in the handler body (`app/api/cli_internal.rb:120-175`)
- **DELETE /repositories/:repository_id/cli_internal/pulls/stacks/:stack_id**: op `cli-internal/delete-pull-request-stack`; access `delete_pull_request_stack`; looks up `find_repo!`; statuses 204/404/409; errors 409 "Stack is currently being modified"; no instrumentation/webhook/job call in the handler body (`app/api/cli_internal.rb:177-222`)

### pulls.rb (4 missing)

- **PUT /repositories/:repository_id/pulls/:pull_number/merge-async**: op `pulls/merge-async`; access `merge_pull_request`; guards `ensure_repo_writable!`, `check_database_resource_update_rate_limit!`; statuses 200/400/404/422; no instrumentation/webhook/job call in the handler body (`app/api/pulls.rb:745-846`)
- **GET /repositories/:repository_id/pulls/:pull_number/merge-async/:uuid**: op `pulls/get-merge-async-result`; access `merge_pull_request`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/pulls.rb:848-907`)
- **PUT /repositories/:repository_id/pulls/:pull_number/archive**: op `pulls/archive`; access `update_pull_request`; guards `check_database_resource_update_rate_limit!`; statuses 204/403/404/422; errors 403 "Must be a repository admin to archive a pull request."; no instrumentation/webhook/job call in the handler body (`app/api/pulls.rb:1046-1074`)
- **DELETE /repositories/:repository_id/pulls/:pull_number/archive**: op `pulls/unarchive`; access `update_pull_request`; guards `check_database_resource_update_rate_limit!`; statuses 204/403/404/422; errors 403 "Must be a repository admin to unarchive a pull request."; no instrumentation/webhook/job call in the handler body (`app/api/pulls.rb:1077-1105`)

### pull_request_reviews.rb (1 missing)

- **GET /repositories/:repository_id/pulls/:pull_number/reviews/:review_id/comments**: op `pulls/list-comments-for-review`; access `list_pull_request_comments`; looks up `find_repo!`; statuses 200; side effects metric `GitVault.dogstats.time`; flags/conditions `pull_requests_rest_serialize_new_positioning` (`app/api/pull_request_reviews.rb:303-323`)

