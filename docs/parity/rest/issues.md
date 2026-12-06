# REST gap inventory: issues

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **93**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 40
- partial (unmounted): 5
- missing: 48

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| POST | `/repos/{owner}/{repo}/import/issues` | `/repositories/:repository_id/import/issues` | import_issues.rb:15 | missing | - |
| GET | `/repos/{owner}/{repo}/import/issues` | `/repositories/:repository_id/import/issues` | import_issues.rb:34 | missing | - |
| GET | `/repos/{owner}/{repo}/import/issues/:issue_id` | `/repositories/:repository_id/import/issues/:issue_id` | import_issues.rb:51 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/artifacts` | `/repositories/:repository_id/issues/:issue_number/artifacts` | issue_artifacts.rb:10 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/artifacts` | `/repositories/:repository_id/issues/:issue_number/artifacts` | issue_artifacts.rb:63 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/artifacts/:artifact_number` | `/repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number` | issue_artifacts.rb:112 | missing | - |
| PATCH | `/repos/{owner}/{repo}/issues/:issue_number/artifacts/:artifact_number` | `/repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number` | issue_artifacts.rb:159 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/artifacts/:artifact_number` | `/repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number` | issue_artifacts.rb:209 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/assignees` | `/repositories/:repository_id/issues/:issue_number/assignees` | issue_assignees.rb:35 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:105 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/assignees` | `/repositories/:repository_id/issues/:issue_number/assignees` | issue_assignees.rb:217 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:105 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/assignees/:username` | `/repositories/:repository_id/issues/:issue_number/assignees/:username` | issue_assignees.rb:289 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:106 |
| GET | `/repos/{owner}/{repo}/issues/comments` | `/repositories/:repository_id/issues/comments` | issue_comments.rb:15 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:172 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/comments` | `/repositories/:repository_id/issues/:issue_number/comments` | issue_comments.rb:78 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:182 |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/comments` | `/repositories/:repository_id/issues/:issue_number/comments` | issue_comments.rb:140 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:182 |
| GET | `/repos/{owner}/{repo}/issues/comments/:comment_id` | `/repositories/:repository_id/issues/comments/:comment_id` | issue_comments.rb:231 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:174 |
| PATCH | `/repos/{owner}/{repo}/issues/comments/:comment_id` | `/repositories/:repository_id/issues/comments/:comment_id` | issue_comments.rb:269 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:174 |
| POST | `/repos/{owner}/{repo}/issues/comments/:comment_id` | `/repositories/:repository_id/issues/comments/:comment_id` | issue_comments.rb:269 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:174 |
| POST | `/repos/{owner}/{repo}/issues/comments/:comment_id/pin` | `/repositories/:repository_id/issues/comments/:comment_id/pin` | issue_comments.rb:337 | missing | - |
| PUT | `/repos/{owner}/{repo}/issues/comments/:comment_id/pin` | `/repositories/:repository_id/issues/comments/:comment_id/pin` | issue_comments.rb:337 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/comments/:comment_id/pin` | `/repositories/:repository_id/issues/comments/:comment_id/pin` | issue_comments.rb:381 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/comments/:comment_id` | `/repositories/:repository_id/issues/comments/:comment_id` | issue_comments.rb:421 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:174 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/dependencies/blocked_by` | `/repositories/:repository_id/issues/:issue_number/dependencies/blocked_by` | issue_dependencies.rb:14 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/dependencies/blocking` | `/repositories/:repository_id/issues/:issue_number/dependencies/blocking` | issue_dependencies.rb:36 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/dependencies/blocked_by` | `/repositories/:repository_id/issues/:issue_number/dependencies/blocked_by` | issue_dependencies.rb:58 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/dependencies/blocked_by/:issue_id` | `/repositories/:repository_id/issues/:issue_number/dependencies/blocked_by/:issue_id` | issue_dependencies.rb:95 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/events` | `/repositories/:repository_id/issues/:issue_number/events` | issue_events.rb:13 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:211 |
| GET | `/repos/{owner}/{repo}/issues/events` | `/repositories/:repository_id/issues/events` | issue_events.rb:66 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:207 |
| GET | `/repos/{owner}/{repo}/issues/events/:event_id` | `/repositories/:repository_id/issues/events/:event_id` | issue_events.rb:116 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:209 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/issue-field-values` | `/repositories/:repository_id/issues/:issue_number/issue-field-values` | issue_field_values.rb:14 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/issue-field-values` | `/repositories/:repository_id/issues/:issue_number/issue-field-values` | issue_field_values.rb:42 | missing | - |
| PUT | `/repos/{owner}/{repo}/issues/:issue_number/issue-field-values` | `/repositories/:repository_id/issues/:issue_number/issue-field-values` | issue_field_values.rb:106 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/issue-field-values/:issue_field_id` | `/repositories/:repository_id/issues/:issue_number/issue-field-values/:issue_field_id` | issue_field_values.rb:169 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/relates_to` | `/repositories/:repository_id/issues/:issue_number/relates_to` | issue_relates_to.rb:13 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/relates_to` | `/repositories/:repository_id/issues/:issue_number/relates_to` | issue_relates_to.rb:36 | missing | - |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/relates_to/:issue_id` | `/repositories/:repository_id/issues/:issue_number/relates_to/:issue_id` | issue_relates_to.rb:87 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/suggestions` | `/repositories/:repository_id/issues/:issue_number/suggestions` | issue_suggestions.rb:36 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/suggestions/:suggestion_id/approve` | `/repositories/:repository_id/issues/:issue_number/suggestions/:suggestion_id/approve` | issue_suggestions.rb:62 | missing | - |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/suggestions/:suggestion_id/dismiss` | `/repositories/:repository_id/issues/:issue_number/suggestions/:suggestion_id/dismiss` | issue_suggestions.rb:86 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/timeline` | `/repositories/:repository_id/issues/:issue_number/timeline` | issue_timeline.rb:29 | ported-unmounted | crates/api/gitvault-api-timeline/src/lib.rs:213 |
| GET | `same` | `/issues` | issues.rb:777 | missing | - |
| GET | `/orgs/{org}/issues` | `/organizations/:organization_id/issues` | issues.rb:809 | missing | - |
| GET | `same` | `/user/issues` | issues.rb:841 | missing | - |
| GET | `/repos/{owner}/{repo}/issues` | `/repositories/:repository_id/issues` | issues.rb:876 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:100 |
| POST | `/repos/{owner}/{repo}/issues` | `/repositories/:repository_id/issues` | issues.rb:1040 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:100 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number` | `/repositories/:repository_id/issues/:issue_number` | issues.rb:1199 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:101 |
| PATCH | `/repos/{owner}/{repo}/issues/:issue_number` | `/repositories/:repository_id/issues/:issue_number` | issues.rb:1229 | partial (unmounted) | crates/api/gitvault-api-issues/src/lib.rs:101 |
| POST | `/repos/{owner}/{repo}/issues/:issue_number` | `/repositories/:repository_id/issues/:issue_number` | issues.rb:1229 | partial (unmounted) | crates/api/gitvault-api-issues/src/lib.rs:101 |
| PUT | `/repos/{owner}/{repo}/issues/:issue_number/lock` | `/repositories/:repository_id/issues/:issue_number/lock` | issues.rb:2132 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:102 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/lock` | `/repositories/:repository_id/issues/:issue_number/lock` | issues.rb:2210 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:102 |
| GET | `/repos/{owner}/{repo}/assignees` | `/repositories/:repository_id/assignees` | issues.rb:2262 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:103 |
| GET | `/repos/{owner}/{repo}/assignees/:username` | `/repositories/:repository_id/assignees/:username` | issues.rb:2276 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:104 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/semantically_similar` | `/repositories/:repository_id/issues/:issue_number/semantically_similar` | issues.rb:2296 | missing | - |
| GET | `/repos/{owner}/{repo}/labels` | `/repositories/:repository_id/labels` | labels.rb:165 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:107 |
| POST | `/repos/{owner}/{repo}/labels` | `/repositories/:repository_id/labels` | labels.rb:185 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:107 |
| GET | `/repos/{owner}/{repo}/labels/*` | `/repositories/:repository_id/labels/*` | labels.rb:217 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:108 |
| PATCH | `/repos/{owner}/{repo}/labels/*` | `/repositories/:repository_id/labels/*` | labels.rb:235 | partial (unmounted) | crates/api/gitvault-api-issues/src/lib.rs:108 |
| POST | `/repos/{owner}/{repo}/labels/*` | `/repositories/:repository_id/labels/*` | labels.rb:235 | partial (unmounted) | crates/api/gitvault-api-issues/src/lib.rs:108 |
| DELETE | `/repos/{owner}/{repo}/labels/*` | `/repositories/:repository_id/labels/*` | labels.rb:278 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:108 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/labels` | `/repositories/:repository_id/issues/:issue_number/labels` | labels.rb:327 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:112 |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/labels` | `/repositories/:repository_id/issues/:issue_number/labels` | labels.rb:393 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:112 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/labels/*` | `/repositories/:repository_id/issues/:issue_number/labels/*` | labels.rb:482 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:119 |
| PUT | `/repos/{owner}/{repo}/issues/:issue_number/labels` | `/repositories/:repository_id/issues/:issue_number/labels` | labels.rb:558 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:112 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/labels` | `/repositories/:repository_id/issues/:issue_number/labels` | labels.rb:629 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:112 |
| GET | `/repos/{owner}/{repo}/milestones/:milestone_number/labels` | `/repositories/:repository_id/milestones/:milestone_number/labels` | labels.rb:679 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:120 |
| GET | `/repos/{owner}/{repo}/milestones` | `/repositories/:repository_id/milestones` | milestones.rb:11 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:121 |
| POST | `/repos/{owner}/{repo}/milestones` | `/repositories/:repository_id/milestones` | milestones.rb:41 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:121 |
| GET | `/repos/{owner}/{repo}/milestones/:milestone_number` | `/repositories/:repository_id/milestones/:milestone_number` | milestones.rb:71 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:122 |
| PATCH | `/repos/{owner}/{repo}/milestones/:milestone_number` | `/repositories/:repository_id/milestones/:milestone_number` | milestones.rb:96 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:122 |
| POST | `/repos/{owner}/{repo}/milestones/:milestone_number` | `/repositories/:repository_id/milestones/:milestone_number` | milestones.rb:96 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:122 |
| DELETE | `/repos/{owner}/{repo}/milestones/:milestone_number` | `/repositories/:repository_id/milestones/:milestone_number` | milestones.rb:134 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:122 |
| POST | `/orgs/{org}/issue-fields` | `/organizations/:organization_id/issue-fields` | organization_issue_fields.rb:13 | missing | - |
| PATCH | `/orgs/{org}/issue-fields/:issue_field_id` | `/organizations/:organization_id/issue-fields/:issue_field_id` | organization_issue_fields.rb:101 | missing | - |
| DELETE | `/orgs/{org}/issue-fields/:issue_field_id` | `/organizations/:organization_id/issue-fields/:issue_field_id` | organization_issue_fields.rb:204 | missing | - |
| GET | `/orgs/{org}/issue-fields` | `/organizations/:organization_id/issue-fields` | organization_issue_fields.rb:231 | missing | - |
| GET | `/orgs/{org}/issue-types` | `/organizations/:organization_id/issue-types` | organization_issue_types.rb:11 | missing | - |
| POST | `/orgs/{org}/issue-types` | `/organizations/:organization_id/issue-types` | organization_issue_types.rb:29 | missing | - |
| PUT | `/orgs/{org}/issue-types/:issue_type_id` | `/organizations/:organization_id/issue-types/:issue_type_id` | organization_issue_types.rb:55 | missing | - |
| DELETE | `/orgs/{org}/issue-types/:issue_type_id` | `/organizations/:organization_id/issue-types/:issue_type_id` | organization_issue_types.rb:88 | missing | - |
| GET | `/repos/{owner}/{repo}/issue-types` | `/repositories/:repository_id/issue-types` | repository_issue_types.rb:7 | missing | - |
| POST | `/repos/{owner}/{repo}/duplicate/issues` | `/repositories/:repository_id/duplicate/issues` | semantic_duplicate_detection.rb:45 | missing | - |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/parent` | `/repositories/:repository_id/issues/:issue_number/parent` | sub_issues.rb:16 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:129 |
| GET | `/repos/{owner}/{repo}/issues/:issue_number/sub_issues` | `/repositories/:repository_id/issues/:issue_number/sub_issues` | sub_issues.rb:41 | partial (unmounted) | crates/api/gitvault-api-issues/src/lib.rs:130 |
| POST | `/repos/{owner}/{repo}/issues/:issue_number/sub_issues` | `/repositories/:repository_id/issues/:issue_number/sub_issues` | sub_issues.rb:62 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:130 |
| DELETE | `/repos/{owner}/{repo}/issues/:issue_number/sub_issue` | `/repositories/:repository_id/issues/:issue_number/sub_issue` | sub_issues.rb:118 | ported-unmounted | crates/api/gitvault-api-issues/src/lib.rs:131 |
| PATCH | `/repos/{owner}/{repo}/issues/:issue_number/sub_issues/priority` | `/repositories/:repository_id/issues/:issue_number/sub_issues/priority` | sub_issues.rb:159 | missing | - |
| GET | `same` | `/user/issue-fields` | user_issue_fields.rb:19 | missing | - |
| POST | `same` | `/user/issue-fields` | user_issue_fields.rb:37 | missing | - |
| PATCH | `same` | `/user/issue-fields/:issue_field_id` | user_issue_fields.rb:124 | missing | - |
| DELETE | `same` | `/user/issue-fields/:issue_field_id` | user_issue_fields.rb:226 | missing | - |
| GET | `same` | `/user/issue-types` | user_issue_types.rb:8 | missing | - |
| POST | `same` | `/user/issue-types` | user_issue_types.rb:23 | missing | - |
| PUT | `same` | `/user/issue-types/:issue_type_id` | user_issue_types.rb:50 | missing | - |
| DELETE | `same` | `/user/issue-types/:issue_type_id` | user_issue_types.rb:82 | missing | - |

## Partial routes: what is missing

- **PATCH /repositories/:repository_id/issues/:issue_number** (partial (unmounted)). Rust gap: issue types, fields, suggestions/intents and duplicate marking are not ported (crates/api/gitvault-api-issues/src/issues.rs:280-282). Legacy handler: op `issues/update`; access `custom_role_update_issue`; guards `ensure_not_blocked!`, `ensure_issue_visible!`, `check_database_resource_update_rate_limit!`, `ensure_actor_not_flagged_for_suggestions!`, `ensure_rationales_within_length_limit!`; validation `receive_with_schema`; statuses 200/403/422/503; errors 422 "Invalid request: issue_field_values must be an array"; 422 "Issue field with id #{field_id} not found"; 422 "You cannot pass both `assignee` and `assignees`. Only one may be provided."; 422 "Failed to persist suggestions: #{assignee_persistence.errors.join(', ')}"; writes `keys.delete("title")`; `keys.delete("body")`; `data.delete(ISSUE_TYPE)`; `data.delete(ISSUE_FIELD_VALUES)`; no instrumentation/webhook/job call in the handler body; flags/conditions `issues_rest_api_verify_label_permissions` (`app/api/issues.rb:1229-2116`)
- **POST /repositories/:repository_id/issues/:issue_number** (partial (unmounted)). Rust gap: issue types, fields, suggestions/intents and duplicate marking are not ported (crates/api/gitvault-api-issues/src/issues.rs:280-282). Legacy handler: op `issues/update`; access `custom_role_update_issue`; guards `ensure_not_blocked!`, `ensure_issue_visible!`, `check_database_resource_update_rate_limit!`, `ensure_actor_not_flagged_for_suggestions!`, `ensure_rationales_within_length_limit!`; validation `receive_with_schema`; statuses 200/403/422/503; errors 422 "Invalid request: issue_field_values must be an array"; 422 "Issue field with id #{field_id} not found"; 422 "You cannot pass both `assignee` and `assignees`. Only one may be provided."; 422 "Failed to persist suggestions: #{assignee_persistence.errors.join(', ')}"; writes `keys.delete("title")`; `keys.delete("body")`; `data.delete(ISSUE_TYPE)`; `data.delete(ISSUE_FIELD_VALUES)`; no instrumentation/webhook/job call in the handler body; flags/conditions `issues_rest_api_verify_label_permissions` (`app/api/issues.rb:1229-2116`)
- **PATCH /repositories/:repository_id/labels/*** (partial (unmounted)). Rust gap: label archiving is not ported (crates/api/gitvault-api-issues/src/labels.rs:154). Legacy handler: op `issues/update-label`; access `update_repo_label`; guards `ensure_repo_writable!`, `check_database_resource_update_rate_limit!`; validation `receive_with_schema`; statuses 200/404/422; writes `archive_state = attributes.delete(:archived)`; no instrumentation/webhook/job call in the handler body (`app/api/labels.rb:235-275`)
- **POST /repositories/:repository_id/labels/*** (partial (unmounted)). Rust gap: label archiving is not ported (crates/api/gitvault-api-issues/src/labels.rs:154). Legacy handler: op `issues/update-label`; access `update_repo_label`; guards `ensure_repo_writable!`, `check_database_resource_update_rate_limit!`; validation `receive_with_schema`; statuses 200/404/422; writes `archive_state = attributes.delete(:archived)`; no instrumentation/webhook/job call in the handler body (`app/api/labels.rb:235-275`)
- **GET /repositories/:repository_id/issues/:issue_number/sub_issues** (partial (unmounted)). Rust gap: priorities are not modelled; list is in id order (crates/api/gitvault-api-issues/src/sub_issues.rs:1-2). Legacy handler: op `issues/list-sub-issues`; access `list_issue_sub_issues`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/sub_issues.rb:41-59`)

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### issue_artifacts.rb (5 missing)

- **POST /repositories/:repository_id/issues/:issue_number/artifacts**: op `:unreleased`; access `custom_role_update_issue`; guards `ensure_repo_writable!`, `ensure_scribe_available!`; validation `receive(Hash, required: true`; statuses 201/404/422/500/503; errors 503 "Artifact storage is temporarily unavailable"; 500 "Failed to create artifact"; side effects metric `GitVault.dogstats.increment` (`app/api/issue_artifacts.rb:10-60`)
- **GET /repositories/:repository_id/issues/:issue_number/artifacts**: op `:unreleased`; access `list_issue_comments`; guards `ensure_scribe_available!`; statuses 404/503; errors 503 "Artifact storage is temporarily unavailable"; side effects metric `GitVault.dogstats.increment` (`app/api/issue_artifacts.rb:63-109`)
- **GET /repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number**: op `:unreleased`; access `list_issue_comments`; guards `ensure_scribe_available!`; statuses 404/503; errors 503 "Artifact storage is temporarily unavailable"; side effects metric `GitVault.dogstats.increment` (`app/api/issue_artifacts.rb:112-156`)
- **PATCH /repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number**: op `:unreleased`; access `custom_role_update_issue`; guards `ensure_repo_writable!`, `ensure_scribe_available!`; validation `receive(Hash, required: true`; statuses 404/422/503; errors 422 "name or body is required"; 503 "Artifact storage is temporarily unavailable"; side effects metric `GitVault.dogstats.increment` (`app/api/issue_artifacts.rb:159-206`)
- **DELETE /repositories/:repository_id/issues/:issue_number/artifacts/:artifact_number**: op `:unreleased`; access `custom_role_update_issue`; guards `ensure_repo_writable!`, `ensure_scribe_available!`; statuses 404/503; errors 503 "Artifact storage is temporarily unavailable"; side effects metric `GitVault.dogstats.increment` (`app/api/issue_artifacts.rb:209-247`)

### issue_dependencies.rb (4 missing)

- **GET /repositories/:repository_id/issues/:issue_number/dependencies/blocked_by**: op `issues/list-dependencies-blocked-by`; access `list_issue_dependencies`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/issue_dependencies.rb:14-34`)
- **GET /repositories/:repository_id/issues/:issue_number/dependencies/blocking**: op `issues/list-dependencies-blocking`; access `list_issue_dependencies`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/issue_dependencies.rb:36-56`)
- **POST /repositories/:repository_id/issues/:issue_number/dependencies/blocked_by**: op `issues/add-blocked-by-dependency`; access `add_issue_dependency`; guards `deliver_error_if_archived!`; statuses 201/404/422; errors 422 "An error occurred while adding the blocking issue to the issue. #{e.message}"; no instrumentation/webhook/job call in the handler body (`app/api/issue_dependencies.rb:58-93`)
- **DELETE /repositories/:repository_id/issues/:issue_number/dependencies/blocked_by/:issue_id**: op `issues/remove-dependency-blocked-by`; access `remove_issue_dependency`; guards `deliver_error_if_archived!`; statuses 200/400/404; errors 400 "An error occurred while removing the blocking issue dependency."; no instrumentation/webhook/job call in the handler body (`app/api/issue_dependencies.rb:95-131`)

### issue_field_values.rb (4 missing)

- **GET /repositories/:repository_id/issues/:issue_number/issue-field-values**: op `issues/list-issue-field-values-for-issue`; access `list_issue_field_values`; guards `ensure_issues_enabled_or_pr!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/issue_field_values.rb:14-39`)
- **POST /repositories/:repository_id/issues/:issue_number/issue-field-values**: op `issues/add-issue-field-values`; access `triage_issue`; guards `ensure_repo_writable!`, `ensure_issues_enabled_or_pr!`; validation `receive_with_schema`; statuses 200/404/422; errors 422 "Failed to update issue field values: #{result.message}"; writes `result = Issues.domain.update(issue, issue_attributes, current_user)`; side effects instrument `analytics.event`, hydro event `analytics.event` (`app/api/issue_field_values.rb:42-103`)
- **PUT /repositories/:repository_id/issues/:issue_number/issue-field-values**: op `issues/set-issue-field-values`; access `triage_issue`; guards `ensure_repo_writable!`, `ensure_issues_enabled_or_pr!`; validation `receive_with_schema`; statuses 200/404/422; errors 422 "Failed to update issue field values: #{result.message}"; writes `result = Issues.domain.update(issue, issue_attributes, current_user)`; side effects instrument `analytics.event`, hydro event `analytics.event` (`app/api/issue_field_values.rb:106-166`)
- **DELETE /repositories/:repository_id/issues/:issue_number/issue-field-values/:issue_field_id**: op `issues/delete-issue-field-value`; access `triage_issue`; guards `ensure_repo_writable!`, `ensure_issues_enabled_or_pr!`; statuses 204/404/422; errors 404 "Issue field value not found"; 422 "Failed to delete issue field value: #{result.message}"; writes `result = Issues.domain.update(issue, issue_attributes, current_user)`; side effects instrument `analytics.event`, hydro event `analytics.event` (`app/api/issue_field_values.rb:169-226`)

### issues.rb (4 missing)

- **GET /issues**: op `issues/list`; access `dashboard`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/issues.rb:777-806`)
- **GET /organizations/:organization_id/issues**: op `issues/list-for-org`; access `org_issue_dashboard`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/issues.rb:809-838`)
- **GET /user/issues**: op `issues/list-for-authenticated-user`; access `dashboard`; statuses 200; side effects metric `GitVault.dogstats.distribution_time` (`app/api/issues.rb:841-873`)
- **GET /repositories/:repository_id/issues/:issue_number/semantically_similar**: op `issues/search-semantically-similar`; access `list_issues`; guards `ensure_issues_enabled_or_pr!`; statuses 404/422/503; errors 503 "Semantic similarity search is temporarily unavailable"; side effects metric `GitVault.dogstats.distribution_time` (`app/api/issues.rb:2296-2399`)

### organization_issue_fields.rb (4 missing)

- **POST /organizations/:organization_id/issue-fields**: op `orgs/create-issue-field`; access `write_org_issue_fields`; looks up `find_org!`; statuses 200/403/404/422/503; errors 403 "Multi-select fields are not enabled for this organization"; 422 "Options are required for #{data["; 503 "Encountered an error while creating the issue field: #{result.message}"; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_fields.rb:13-99`)
- **PATCH /organizations/:organization_id/issue-fields/:issue_field_id**: op `orgs/update-issue-field`; access `write_org_issue_fields`; looks up `find_org!`; statuses 200/403/404/422/503; errors 403 "Multi-select fields are not enabled for this organization"; 422 "Issue field is not a multi select field"; 422 "Issue field is not a single select field"; 422 "Options cannot be empty for #{issue_field.data_type.humanize.downcase} fields."; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_fields.rb:101-202`)
- **DELETE /organizations/:organization_id/issue-fields/:issue_field_id**: op `orgs/delete-issue-field`; access `write_org_issue_fields`; looks up `find_org!`; statuses 204/404/422/503; errors 404 "Issue field not found"; 503 "Encountered an error while deleting the issue field: #{result.message}"; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_fields.rb:204-229`)
- **GET /organizations/:organization_id/issue-fields**: op `orgs/list-issue-fields`; access `list_org_issue_fields`; looks up `find_org!`; statuses 200/404/500; errors 500 "Error retrieving issue fields: #{e.message}"; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_fields.rb:231-247`)

### organization_issue_types.rb (4 missing)

- **GET /organizations/:organization_id/issue-types**: op `orgs/list-issue-types`; access `list_org_issue_types`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_types.rb:11-27`)
- **POST /organizations/:organization_id/issue-types**: op `orgs/create-issue-type`; access `write_org_issue_types`; looks up `find_org!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_types.rb:29-53`)
- **PUT /organizations/:organization_id/issue-types/:issue_type_id**: op `orgs/update-issue-type`; access `write_org_issue_types`; looks up `find_org!`; guards `check_database_resource_update_rate_limit!`; statuses 200/404/422; writes `issue_type.update(updates)`; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_types.rb:55-86`)
- **DELETE /organizations/:organization_id/issue-types/:issue_type_id**: op `orgs/delete-issue-type`; access `write_org_issue_types`; looks up `find_org!`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_issue_types.rb:88-108`)

### user_issue_fields.rb (4 missing)

- **GET /user/issue-fields**: op `users/list-issue-fields-for-authenticated-user`; access `list_user_issue_fields`; statuses 200/404/500; errors 500 "Error retrieving issue fields: #{e.message}"; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_fields.rb:19-35`)
- **POST /user/issue-fields**: op `users/create-issue-field-for-authenticated-user`; access `write_user_issue_fields`; statuses 200/403/404/422/503; errors 403 "Multi-select fields are not enabled for this account"; 422 "Options are required for #{data["; 503 "Encountered an error while creating the issue field: #{result.message}"; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_fields.rb:37-122`)
- **PATCH /user/issue-fields/:issue_field_id**: op `users/update-issue-field-for-authenticated-user`; access `write_user_issue_fields`; guards `check_database_resource_update_rate_limit!`; statuses 200/403/404/422/503; errors 403 "Multi-select fields are not enabled for this account"; 422 "Options cannot be empty for #{issue_field.data_type.humanize.downcase} fields."; 422 "Issue field is not a multi select field"; 422 "Issue field is not a single select field"; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_fields.rb:124-224`)
- **DELETE /user/issue-fields/:issue_field_id**: op `users/delete-issue-field-for-authenticated-user`; access `write_user_issue_fields`; statuses 204/404/422/503; errors 404 "Issue field not found"; 503 "Encountered an error while deleting the issue field: #{result.message}"; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_fields.rb:226-251`)

### user_issue_types.rb (4 missing)

- **GET /user/issue-types**: op `users/list-issue-types-for-authenticated-user`; access `list_user_issue_types`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_types.rb:8-21`)
- **POST /user/issue-types**: op `users/create-issue-type-for-authenticated-user`; access `write_user_issue_types`; statuses 200/404/422; writes `if with_write { issue_type.save }`; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_types.rb:23-48`)
- **PUT /user/issue-types/:issue_type_id**: op `users/update-issue-type-for-authenticated-user`; access `write_user_issue_types`; guards `check_database_resource_update_rate_limit!`; statuses 200/404/422; writes `if with_write { issue_type.update(updates) }`; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_types.rb:50-80`)
- **DELETE /user/issue-types/:issue_type_id**: op `users/delete-issue-type-for-authenticated-user`; access `write_user_issue_types`; statuses 204/404/422; writes `if with_write { issue_type.destroy }`; no instrumentation/webhook/job call in the handler body (`app/api/user_issue_types.rb:82-101`)

### import_issues.rb (3 missing)

- **POST /repositories/:repository_id/import/issues**: op `repos/import-issue`; access `import_issue`; guards `ensure_payload_size!`; validation `receive_with_schema`; statuses 202; no instrumentation/webhook/job call in the handler body (`app/api/import_issues.rb:15-27`)
- **GET /repositories/:repository_id/import/issues**: op `:deprecated`; access `import_issue`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/import_issues.rb:34-47`)
- **GET /repositories/:repository_id/import/issues/:issue_id**: op `:deprecated`; access `import_issue`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/import_issues.rb:51-62`)

### issue_comments.rb (3 missing)

- **PUT /repositories/:repository_id/issues/comments/:comment_id/pin**: op `issues/pin-comment`; access `pin_issue_comment`; looks up `find_repo!`; guards `ensure_issues_enabled_or_pr!`, `check_database_resource_update_rate_limit!`; statuses 200/422/503; errors 503 "Encountered an error while pinning the issue comment"; no instrumentation/webhook/job call in the handler body (`app/api/issue_comments.rb:337-379`)
- **POST /repositories/:repository_id/issues/comments/:comment_id/pin**: op `issues/pin-comment`; access `pin_issue_comment`; looks up `find_repo!`; guards `ensure_issues_enabled_or_pr!`, `check_database_resource_update_rate_limit!`; statuses 200/422/503; errors 503 "Encountered an error while pinning the issue comment"; no instrumentation/webhook/job call in the handler body (`app/api/issue_comments.rb:337-379`)
- **DELETE /repositories/:repository_id/issues/comments/:comment_id/pin**: op `issues/unpin-comment`; access `pin_issue_comment`; looks up `find_repo!`; guards `ensure_issues_enabled_or_pr!`, `check_database_resource_update_rate_limit!`; statuses 204/404/503; errors 503 "Encountered an error while unpinning the issue comment"; no instrumentation/webhook/job call in the handler body (`app/api/issue_comments.rb:381-418`)

### issue_relates_to.rb (3 missing)

- **GET /repositories/:repository_id/issues/:issue_number/relates_to**: op `issues/list-relates-to`; access `list_issue_dependencies`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/issue_relates_to.rb:13-34`)
- **POST /repositories/:repository_id/issues/:issue_number/relates_to**: op `issues/add-relates-to`; access `add_relates_to`; guards `deliver_error_if_archived!`; statuses 201/404/422; errors 422 "An error occurred while adding the related issue to the issue. #{e.message}"; no instrumentation/webhook/job call in the handler body (`app/api/issue_relates_to.rb:36-85`)
- **DELETE /repositories/:repository_id/issues/:issue_number/relates_to/:issue_id**: op `issues/remove-relates-to`; access `remove_relates_to`; guards `deliver_error_if_archived!`; statuses 200/400/404; errors 400 "An error occurred while removing the related issue."; no instrumentation/webhook/job call in the handler body (`app/api/issue_relates_to.rb:87-124`)

### issue_suggestions.rb (3 missing)

- **GET /repositories/:repository_id/issues/:issue_number/suggestions**: op `issues/list-suggestions`; access `triage_issue`; guards `ensure_issues_enabled!`; statuses 200/400; errors 400 "This endpoint only supports issues, not pull requests"; writes `records = WillPaginate::Collection.create(paginated.current_page, paginated.per_page, paginated.total_entries)`; no instrumentation/webhook/job call in the handler body (`app/api/issue_suggestions.rb:36-58`)
- **POST /repositories/:repository_id/issues/:issue_number/suggestions/:suggestion_id/approve**: op `issues/approve-suggestion`; access `triage_issue`; no instrumentation/webhook/job call in the handler body (`app/api/issue_suggestions.rb:62-83`)
- **POST /repositories/:repository_id/issues/:issue_number/suggestions/:suggestion_id/dismiss**: op `issues/dismiss-suggestion`; access `triage_issue`; no instrumentation/webhook/job call in the handler body (`app/api/issue_suggestions.rb:86-103`)

### repository_issue_types.rb (1 missing)

- **GET /repositories/:repository_id/issue-types**: op `repos/list-issue-types`; access `list_repo_issue_types`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repository_issue_types.rb:7-19`)

### semantic_duplicate_detection.rb (1 missing)

- **POST /repositories/:repository_id/duplicate/issues**: op `issues/list-duplicates`; access `get_repo`; looks up `find_repo!`; statuses 200/404/422/500; errors 422 "Duplicate detection validation error: #{e.message}"; 500 "Unable to perform duplicate detection search"; no instrumentation/webhook/job call in the handler body (`app/api/semantic_duplicate_detection.rb:45-102`)

### sub_issues.rb (1 missing)

- **PATCH /repositories/:repository_id/issues/:issue_number/sub_issues/priority**: op `issues/reprioritize-sub-issue`; access `update_sub_issue`; looks up `find_sub_issue!`; guards `deliver_error_if_archived!`, `check_database_resource_update_rate_limit!`; statuses 200/403/404/422/503; errors 422 "A sub-issue cannot be prioritized against itself"; 422 "Either a before_id or after_id argument must be provided"; 422 "Only the before_id or the after_id argument may be provided, but not both"; 422 "The provided positional id cannot be the parent issue"; no instrumentation/webhook/job call in the handler body (`app/api/sub_issues.rb:159-250`)

