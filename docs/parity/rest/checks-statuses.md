# REST gap inventory: checks-statuses

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **39**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 18
- partial (unmounted): 0
- missing: 21

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/commits/*/check-runs` | `/repositories/:repository_id/commits/*/check-runs` | check_runs.rb:46 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:155 |
| GET | `/repos/{owner}/{repo}/check-suites/:check_suite_id/check-runs` | `/repositories/:repository_id/check-suites/:check_suite_id/check-runs` | check_runs.rb:141 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:132 |
| GET | `/repos/{owner}/{repo}/check-runs/:check_run_id` | `/repositories/:repository_id/check-runs/:check_run_id` | check_runs.rb:188 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:126 |
| POST | `/repos/{owner}/{repo}/check-runs` | `/repositories/:repository_id/check-runs` | check_runs.rb:207 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:124 |
| PATCH | `/repos/{owner}/{repo}/check-runs/:check_run_id` | `/repositories/:repository_id/check-runs/:check_run_id` | check_runs.rb:295 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:126 |
| GET | `/repos/{owner}/{repo}/check-runs/:check_run_id/annotations` | `/repositories/:repository_id/check-runs/:check_run_id/annotations` | check_runs.rb:429 | missing | - |
| POST | `/repos/{owner}/{repo}/check-runs/:check_run_id/rerequest` | `/repositories/:repository_id/check-runs/:check_run_id/rerequest` | check_runs.rb:451 | missing | - |
| GET | `/repos/{owner}/{repo}/check-suites/:check_suite_id` | `/repositories/:repository_id/check-suites/:check_suite_id` | check_suites.rb:53 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:130 |
| GET | `/repos/{owner}/{repo}/commits/*/check-suites` | `/repositories/:repository_id/commits/*/check-suites` | check_suites.rb:79 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:155 |
| PATCH | `/repos/{owner}/{repo}/check-suites/preferences` | `/repositories/:repository_id/check-suites/preferences` | check_suites.rb:108 | missing | - |
| POST | `/repos/{owner}/{repo}/check-suites` | `/repositories/:repository_id/check-suites` | check_suites.rb:142 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:128 |
| POST | `/repos/{owner}/{repo}/check-suites/:check_suite_id/rerequest` | `/repositories/:repository_id/check-suites/:check_suite_id/rerequest` | check_suites.rb:190 | missing | - |
| GET | `/repos/{owner}/{repo}/environments/:environment/deployment-branch-policies` | `/repositories/:repository_id/environments/:environment/deployment-branch-policies` | deployment_branch_policies.rb:6 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| POST | `/repos/{owner}/{repo}/environments/:environment/deployment-branch-policies` | `/repositories/:repository_id/environments/:environment/deployment-branch-policies` | deployment_branch_policies.rb:26 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment/deployment-branch-policies/:branch_policy_id` | `/repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id` | deployment_branch_policies.rb:55 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| PUT | `/repos/{owner}/{repo}/environments/:environment/deployment-branch-policies/:branch_policy_id` | `/repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id` | deployment_branch_policies.rb:75 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| DELETE | `/repos/{owner}/{repo}/environments/:environment/deployment-branch-policies/:branch_policy_id` | `/repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id` | deployment_branch_policies.rb:101 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment_name/deployment_protection_rules` | `/repositories/:repository_id/environments/:environment_name/deployment_protection_rules` | deployment_protection_rules.rb:8 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment_name/deployment_protection_rules/apps` | `/repositories/:repository_id/environments/:environment_name/deployment_protection_rules/apps` | deployment_protection_rules.rb:33 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment_name/deployment_protection_rules/:protection_rule_id` | `/repositories/:repository_id/environments/:environment_name/deployment_protection_rules/:protection_rule_id` | deployment_protection_rules.rb:58 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| POST | `/repos/{owner}/{repo}/environments/:environment/deployment_protection_rules` | `/repositories/:repository_id/environments/:environment/deployment_protection_rules` | deployment_protection_rules.rb:85 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| DELETE | `/repos/{owner}/{repo}/environments/:environment_name/deployment_protection_rules/:protection_rule_id` | `/repositories/:repository_id/environments/:environment_name/deployment_protection_rules/:protection_rule_id` | deployment_protection_rules.rb:152 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/pending_deployments` | `/repositories/:repository_id/actions/runs/:run_id/pending_deployments` | deployment_requests.rb:22 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/pending_deployments` | `/repositories/:repository_id/actions/runs/:run_id/pending_deployments` | deployment_requests.rb:57 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/deployment_protection_rule` | `/repositories/:repository_id/actions/runs/:run_id/deployment_protection_rule` | deployment_requests.rb:89 | missing | - |
| POST | `/repos/{owner}/{repo}/deployments/:deployment_id/statuses` | `/repositories/:repository_id/deployments/:deployment_id/statuses` | deployment_statuses.rb:14 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:141 |
| GET | `/repos/{owner}/{repo}/deployments/:deployment_id/statuses` | `/repositories/:repository_id/deployments/:deployment_id/statuses` | deployment_statuses.rb:96 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:141 |
| GET | `/repos/{owner}/{repo}/deployments/:deployment_id/statuses/:status_id` | `/repositories/:repository_id/deployments/:deployment_id/statuses/:status_id` | deployment_statuses.rb:109 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:146 |
| GET | `/repos/{owner}/{repo}/deployments` | `/repositories/:repository_id/deployments` | deployments.rb:11 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:134 |
| POST | `/repos/{owner}/{repo}/deployments` | `/repositories/:repository_id/deployments` | deployments.rb:43 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:134 |
| GET | `/repos/{owner}/{repo}/deployments/:deployment_id` | `/repositories/:repository_id/deployments/:deployment_id` | deployments.rb:106 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:136 |
| DELETE | `/repos/{owner}/{repo}/deployments/:deployment_id` | `/repositories/:repository_id/deployments/:deployment_id` | deployments.rb:116 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:136 |
| GET | `/repos/{owner}/{repo}/environments` | `/repositories/:repository_id/environments` | environments.rb:8 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment` | `/repositories/:repository_id/environments/:environment` | environments.rb:25 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| PUT | `/repos/{owner}/{repo}/environments/:environment` | `/repositories/:repository_id/environments/:environment` | environments.rb:43 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| DELETE | `/repos/{owner}/{repo}/environments/:environment` | `/repositories/:repository_id/environments/:environment` | environments.rb:63 | ported+mounted | crates/api/gitvault-api-environments/src/lib.rs |
| POST | `/repos/{owner}/{repo}/statuses/{sha} (also /commits/{ref}/statuses)` | `/repositories/:repository_id/statuses/:sha` | statuses.rb:14 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:120 |
| GET | `/repos/{owner}/{repo}/statuses/{sha} (also /commits/{ref}/statuses)` | `/repositories/:repository_id/statuses/*` | statuses.rb:67 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:120 |
| GET | `/repos/{owner}/{repo}/commits/{ref}/status` | `/repositories/:repository_id/status/*` | statuses.rb:92 | ported-unmounted | crates/api/gitvault-api-checks/src/lib.rs:122 |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### deployment_branch_policies.rb (5 missing)

- **GET /repositories/:repository_id/environments/:environment/deployment-branch-policies**: op `repos/list-deployment-branch-policies`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_branch_policies.rb:6-23`)
- **POST /repositories/:repository_id/environments/:environment/deployment-branch-policies**: op `repos/create-deployment-branch-policy`; access `write_admin_actions_repo`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/deployment_branch_policies.rb:26-52`)
- **GET /repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id**: op `repos/get-deployment-branch-policy`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_branch_policies.rb:55-72`)
- **PUT /repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id**: op `repos/update-deployment-branch-policy`; access `write_admin_actions_repo`; looks up `find_repo!`; validation `receive_with_schema`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/deployment_branch_policies.rb:75-98`)
- **DELETE /repositories/:repository_id/environments/:environment/deployment-branch-policies/:branch_policy_id**: op `repos/delete-deployment-branch-policy`; access `write_admin_actions_repo`; looks up `find_repo!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_branch_policies.rb:101-120`)

### deployment_protection_rules.rb (5 missing)

- **GET /repositories/:repository_id/environments/:environment_name/deployment_protection_rules**: op `repos/get-all-deployment-protection-rules`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_protection_rules.rb:8-30`)
- **GET /repositories/:repository_id/environments/:environment_name/deployment_protection_rules/apps**: op `repos/list-custom-deployment-rule-integrations`; access `read_admin_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_protection_rules.rb:33-55`)
- **GET /repositories/:repository_id/environments/:environment_name/deployment_protection_rules/:protection_rule_id**: op `repos/get-custom-deployment-protection-rule`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_protection_rules.rb:58-82`)
- **POST /repositories/:repository_id/environments/:environment/deployment_protection_rules**: op `repos/create-deployment-protection-rule`; access `write_admin_actions_repo`; looks up `find_repo!`; statuses 201/404/422; no instrumentation/webhook/job call in the handler body (`app/api/deployment_protection_rules.rb:85-149`)
- **DELETE /repositories/:repository_id/environments/:environment_name/deployment_protection_rules/:protection_rule_id**: op `repos/disable-deployment-protection-rule`; access `write_admin_actions_repo`; looks up `find_repo!`; statuses 204/404/500; errors 500 "Protection rule not disabled."; no instrumentation/webhook/job call in the handler body (`app/api/deployment_protection_rules.rb:152-179`)

### environments.rb (4 missing)

- **GET /repositories/:repository_id/environments**: op `repos/get-all-environments`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/environments.rb:8-22`)
- **GET /repositories/:repository_id/environments/:environment**: op `repos/get-environment`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/environments.rb:25-40`)
- **PUT /repositories/:repository_id/environments/:environment**: op `repos/create-or-update-environment`; access `write_actions_environments_repo`; looks up `find_repo!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/environments.rb:43-61`)
- **DELETE /repositories/:repository_id/environments/:environment**: op `repos/delete-an-environment`; access `write_actions_environments_repo`; looks up `find_repo!`; validation `receive_with_schema`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/environments.rb:63-81`)

### deployment_requests.rb (3 missing)

- **GET /repositories/:repository_id/actions/runs/:run_id/pending_deployments**: op `actions/get-pending-deployments-for-run`; access `read_actions`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/deployment_requests.rb:22-54`)
- **POST /repositories/:repository_id/actions/runs/:run_id/pending_deployments**: op `actions/review-pending-deployments-for-run`; access `approve_deployments`; looks up `find_repo!`; guards `check_suite`, `check_run`; validation `receive_with_schema`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/deployment_requests.rb:57-86`)
- **POST /repositories/:repository_id/actions/runs/:run_id/deployment_protection_rule**: op `actions/review-custom-gates-for-run`; access `approve_custom_gate`; looks up `find_repo!`; guards `check_suite`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/deployment_requests.rb:89-121`)

### check_runs.rb (2 missing)

- **GET /repositories/:repository_id/check-runs/:check_run_id/annotations**: op `checks/list-annotations`; access `read_check_run`; looks up `find_repo!`; guards `check_run_id`, `check_run`, `check_runs`, `check_annotation_hash`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/check_runs.rb:429-448`)
- **POST /repositories/:repository_id/check-runs/:check_run_id/rerequest**: op `checks/rerequest-run`; access `request_check_run`; looks up `find_repo!`; guards `check_run_id`, `check_run`, `check_runs`, `check_suite`, `check_runs_rerunnable`; statuses 201/403/404/422; errors 403 "Invalid check_run_id `#{params[:check_run_id]}`"; 422 "This check run is not rerequestable"; no instrumentation/webhook/job call in the handler body (`app/api/check_runs.rb:451-478`)

### check_suites.rb (2 missing)

- **PATCH /repositories/:repository_id/check-suites/preferences**: op `checks/set-suites-preferences`; access `set_check_suite_preferences`; looks up `find_repo!`; guards `check_suite_preferences_hash`; validation `receive_with_schema`; statuses 200/403; errors 403 "Invalid app_id `#{preference["; writes `repo.set_auto_trigger_checks(actor: current_user, app: app, value: preference["setting"].to_s)`; no instrumentation/webhook/job call in the handler body (`app/api/check_suites.rb:108-139`)
- **POST /repositories/:repository_id/check-suites/:check_suite_id/rerequest**: op `checks/rerequest-suite`; access `request_check_suite`; looks up `find_repo!`; guards `check_suite_id`, `check_suite`, `check_suites`; validation `receive_with_schema`; statuses 201/403/404; errors 403 "Invalid check_suite_id `#{params[:check_suite_id]}`"; 403 "Unable to re-run this check suite because it was created over a month ago."; 403 "This check suite is already re-running."; 403 "Unable to re-run disabled workflow"; no instrumentation/webhook/job call in the handler body (`app/api/check_suites.rb:190-239`)

