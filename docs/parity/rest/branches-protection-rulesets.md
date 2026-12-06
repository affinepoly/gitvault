# REST gap inventory: branches-protection-rulesets

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **79**
- ported+mounted: 1
- partial (mounted): 1
- ported-unmounted: 49
- partial (unmounted): 1
- missing: 27

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/bypass-requests/push-rules` | `/repositories/:repository_id/bypass-requests/push-rules` | delegated_bypass.rb:10 | missing | - |
| GET | `/repos/{owner}/{repo}/bypass-requests/push-rules/:bypass_request_number` | `/repositories/:repository_id/bypass-requests/push-rules/:bypass_request_number` | delegated_bypass.rb:36 | missing | - |
| GET | `/orgs/{org}/bypass-requests/push-rules` | `/organizations/:organization_id/bypass-requests/push-rules` | delegated_bypass.rb:49 | missing | - |
| GET | `/enterprises/{enterprise}/bypass-requests/push-rules` | `/enterprises/:enterprise_id/bypass-requests/push-rules` | delegated_bypass.rb:80 | missing | - |
| GET | `/repos/{owner}/{repo}/bypass-requests/repository-policies` | `/repositories/:repository_id/bypass-requests/repository-policies` | delegated_bypass.rb:111 | missing | - |
| GET | `/repos/{owner}/{repo}/bypass-requests/repository-policies/:bypass_request_number` | `/repositories/:repository_id/bypass-requests/repository-policies/:bypass_request_number` | delegated_bypass.rb:137 | missing | - |
| GET | `/orgs/{org}/bypass-requests/repository-policies` | `/organizations/:organization_id/bypass-requests/repository-policies` | delegated_bypass.rb:150 | missing | - |
| GET | `/enterprises/{enterprise}/bypass-requests/repository-policies` | `/enterprises/:enterprise_id/bypass-requests/repository-policies` | delegated_bypass.rb:181 | missing | - |
| GET | `/repos/{owner}/{repo}/branches` | `/repositories/:repository_id/branches` | repository_branches.rb:54 | ported+mounted | crates/api/gitvault-api/src/branches/mod.rs:75 |
| POST | `/repos/{owner}/{repo}/merges` | `/repositories/:repository_id/merges` | repository_branches.rb:102 | ported-unmounted | crates/api/gitvault-api-contents/src/lib.rs:80 |
| POST | `/repos/{owner}/{repo}/merge-upstream` | `/repositories/:repository_id/merge-upstream` | repository_branches.rb:176 | missing | - |
| GET | `/repos/{owner}/{repo}/branches/*/protection` | `/repositories/:repository_id/branches/*/protection` | repository_branches.rb:232 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PUT | `/repos/{owner}/{repo}/branches/*/protection` | `/repositories/:repository_id/branches/*/protection` | repository_branches.rb:277 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection` | `/repositories/:repository_id/branches/*/protection` | repository_branches.rb:308 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/push_control` | `/repositories/:repository_id/branches/*/push_control` | repository_branches.rb:337 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks` | `/repositories/:repository_id/branches/*/protection/required_status_checks` | repository_branches.rb:355 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PATCH | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks` | `/repositories/:repository_id/branches/*/protection/required_status_checks` | repository_branches.rb:375 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks` | `/repositories/:repository_id/branches/*/protection/required_status_checks` | repository_branches.rb:409 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks/contexts` | `/repositories/:repository_id/branches/*/protection/required_status_checks/contexts` | repository_branches.rb:442 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PUT | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks/contexts` | `/repositories/:repository_id/branches/*/protection/required_status_checks/contexts` | repository_branches.rb:462 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks/contexts` | `/repositories/:repository_id/branches/*/protection/required_status_checks/contexts` | repository_branches.rb:496 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/required_status_checks/contexts` | `/repositories/:repository_id/branches/*/protection/required_status_checks/contexts` | repository_branches.rb:530 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/restrictions` | `/repositories/:repository_id/branches/*/protection/restrictions` | repository_branches.rb:560 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/restrictions` | `/repositories/:repository_id/branches/*/protection/restrictions` | repository_branches.rb:580 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/restrictions/users` | `/repositories/:repository_id/branches/*/protection/restrictions/users` | repository_branches.rb:613 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PUT | `/repos/{owner}/{repo}/branches/*/protection/restrictions/users` | `/repositories/:repository_id/branches/*/protection/restrictions/users` | repository_branches.rb:633 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/restrictions/users` | `/repositories/:repository_id/branches/*/protection/restrictions/users` | repository_branches.rb:665 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/restrictions/users` | `/repositories/:repository_id/branches/*/protection/restrictions/users` | repository_branches.rb:697 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/restrictions/teams` | `/repositories/:repository_id/branches/*/protection/restrictions/teams` | repository_branches.rb:725 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PUT | `/repos/{owner}/{repo}/branches/*/protection/restrictions/teams` | `/repositories/:repository_id/branches/*/protection/restrictions/teams` | repository_branches.rb:745 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/restrictions/teams` | `/repositories/:repository_id/branches/*/protection/restrictions/teams` | repository_branches.rb:778 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/restrictions/teams` | `/repositories/:repository_id/branches/*/protection/restrictions/teams` | repository_branches.rb:811 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/restrictions/apps` | `/repositories/:repository_id/branches/*/protection/restrictions/apps` | repository_branches.rb:840 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PUT | `/repos/{owner}/{repo}/branches/*/protection/restrictions/apps` | `/repositories/:repository_id/branches/*/protection/restrictions/apps` | repository_branches.rb:862 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/restrictions/apps` | `/repositories/:repository_id/branches/*/protection/restrictions/apps` | repository_branches.rb:896 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/restrictions/apps` | `/repositories/:repository_id/branches/*/protection/restrictions/apps` | repository_branches.rb:930 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/required_pull_request_reviews` | `/repositories/:repository_id/branches/*/protection/required_pull_request_reviews` | repository_branches.rb:960 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| PATCH | `/repos/{owner}/{repo}/branches/*/protection/required_pull_request_reviews` | `/repositories/:repository_id/branches/*/protection/required_pull_request_reviews` | repository_branches.rb:979 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/required_pull_request_reviews` | `/repositories/:repository_id/branches/*/protection/required_pull_request_reviews` | repository_branches.rb:1019 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/required_signatures` | `/repositories/:repository_id/branches/*/protection/required_signatures` | repository_branches.rb:1051 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/required_signatures` | `/repositories/:repository_id/branches/*/protection/required_signatures` | repository_branches.rb:1070 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/required_signatures` | `/repositories/:repository_id/branches/*/protection/required_signatures` | repository_branches.rb:1101 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*/protection/enforce_admins` | `/repositories/:repository_id/branches/*/protection/enforce_admins` | repository_branches.rb:1136 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| POST | `/repos/{owner}/{repo}/branches/*/protection/enforce_admins` | `/repositories/:repository_id/branches/*/protection/enforce_admins` | repository_branches.rb:1155 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| DELETE | `/repos/{owner}/{repo}/branches/*/protection/enforce_admins` | `/repositories/:repository_id/branches/*/protection/enforce_admins` | repository_branches.rb:1184 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:343 |
| GET | `/repos/{owner}/{repo}/branches/*` | `/repositories/:repository_id/branches/*` | repository_branches.rb:1218 | partial (mounted) | crates/api/gitvault-api/src/branches/mod.rs:77 |
| POST | `/repos/{owner}/{repo}/branches/*/rename` | `/repositories/:repository_id/branches/*/rename` | repository_branches.rb:1240 | missing | - |
| GET | `/repos/{owner}/{repo}/rulesets/rule-suites` | `/repositories/:repository_id/rulesets/rule-suites` | repository_rules.rb:12 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:316 |
| GET | `/repos/{owner}/{repo}/rulesets/rule-suites/:rule_suite_id` | `/repositories/:repository_id/rulesets/rule-suites/:rule_suite_id` | repository_rules.rb:64 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:318 |
| GET | `/repos/{owner}/{repo}/rulesets` | `/repositories/:repository_id/rulesets` | repository_rules.rb:93 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:314 |
| POST | `/repos/{owner}/{repo}/rulesets` | `/repositories/:repository_id/rulesets` | repository_rules.rb:121 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:314 |
| GET | `/repos/{owner}/{repo}/rulesets/:ruleset_id` | `/repositories/:repository_id/rulesets/:ruleset_id` | repository_rules.rb:144 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:320 |
| PUT | `/repos/{owner}/{repo}/rulesets/:ruleset_id` | `/repositories/:repository_id/rulesets/:ruleset_id` | repository_rules.rb:170 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:320 |
| DELETE | `/repos/{owner}/{repo}/rulesets/:ruleset_id` | `/repositories/:repository_id/rulesets/:ruleset_id` | repository_rules.rb:190 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:320 |
| GET | `/repos/{owner}/{repo}/rules/branches/*` | `/repositories/:repository_id/rules/branches/*` | repository_rules.rb:210 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:325 |
| GET | `/orgs/{org}/rulesets` | `/organizations/:organization_id/rulesets` | repository_rules.rb:237 | partial (unmounted) | crates/api/gitvault-api-protection/src/lib.rs:327 |
| GET | `/orgs/{org}/rulesets/rule-suites` | `/organizations/:organization_id/rulesets/rule-suites` | repository_rules.rb:263 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:329 |
| POST | `/orgs/{org}/rulesets` | `/organizations/:organization_id/rulesets` | repository_rules.rb:299 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:327 |
| GET | `/orgs/{org}/rulesets/rule-suites/:rule_suite_id` | `/organizations/:organization_id/rulesets/rule-suites/:rule_suite_id` | repository_rules.rb:322 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:331 |
| GET | `/orgs/{org}/rulesets/:ruleset_id` | `/organizations/:organization_id/rulesets/:ruleset_id` | repository_rules.rb:344 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:333 |
| PUT | `/orgs/{org}/rulesets/:ruleset_id` | `/organizations/:organization_id/rulesets/:ruleset_id` | repository_rules.rb:359 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:333 |
| DELETE | `/orgs/{org}/rulesets/:ruleset_id` | `/organizations/:organization_id/rulesets/:ruleset_id` | repository_rules.rb:378 | ported-unmounted | crates/api/gitvault-api-protection/src/lib.rs:333 |
| POST | `/enterprises/{enterprise}/rulesets` | `/enterprises/:enterprise_id/rulesets` | repository_rules.rb:397 | missing | - |
| PUT | `/enterprises/{enterprise}/rulesets/:ruleset_id` | `/enterprises/:enterprise_id/rulesets/:ruleset_id` | repository_rules.rb:420 | missing | - |
| GET | `/enterprises/{enterprise}/rulesets/:ruleset_id` | `/enterprises/:enterprise_id/rulesets/:ruleset_id` | repository_rules.rb:439 | missing | - |
| GET | `/enterprises/{enterprise}/rulesets` | `/enterprises/:enterprise_id/rulesets` | repository_rules.rb:454 | missing | - |
| DELETE | `/enterprises/{enterprise}/rulesets/:ruleset_id` | `/enterprises/:enterprise_id/rulesets/:ruleset_id` | repository_rules.rb:471 | missing | - |
| GET | `/repos/{owner}/{repo}/rulesets/:ruleset_id/history` | `/repositories/:repository_id/rulesets/:ruleset_id/history` | rules_history.rb:9 | missing | - |
| GET | `/orgs/{org}/rulesets/:ruleset_id/history` | `/organizations/:organization_id/rulesets/:ruleset_id/history` | rules_history.rb:22 | missing | - |
| GET | `/enterprises/{enterprise}/rulesets/:ruleset_id/history` | `/enterprises/:enterprise_id/rulesets/:ruleset_id/history` | rules_history.rb:35 | missing | - |
| GET | `/repos/{owner}/{repo}/rulesets/:ruleset_id/history/:version_id` | `/repositories/:repository_id/rulesets/:ruleset_id/history/:version_id` | rules_history.rb:48 | missing | - |
| GET | `/orgs/{org}/rulesets/:ruleset_id/history/:version_id` | `/organizations/:organization_id/rulesets/:ruleset_id/history/:version_id` | rules_history.rb:61 | missing | - |
| GET | `/enterprises/{enterprise}/rulesets/:ruleset_id/history/:version_id` | `/enterprises/:enterprise_id/rulesets/:ruleset_id/history/:version_id` | rules_history.rb:74 | missing | - |
| GET | `/repos/{owner}/{repo}/bypass-requests/secret-scanning` | `/repositories/:repository_id/bypass-requests/secret-scanning` | secret_scanning/bypass_requests.rb:8 | missing | - |
| GET | `/repos/{owner}/{repo}/bypass-requests/secret-scanning/:bypass_request_number` | `/repositories/:repository_id/bypass-requests/secret-scanning/:bypass_request_number` | secret_scanning/bypass_requests.rb:40 | missing | - |
| PATCH | `/repos/{owner}/{repo}/bypass-requests/secret-scanning/:bypass_request_number` | `/repositories/:repository_id/bypass-requests/secret-scanning/:bypass_request_number` | secret_scanning/bypass_requests.rb:55 | missing | - |
| GET | `/orgs/{org}/bypass-requests/secret-scanning` | `/organizations/:organization_id/bypass-requests/secret-scanning` | secret_scanning/bypass_requests.rb:90 | missing | - |
| GET | `/enterprises/{enterprise}/bypass-requests/secret-scanning` | `/enterprises/:enterprise_id/bypass-requests/secret-scanning` | secret_scanning/bypass_requests.rb:124 | missing | - |
| DELETE | `/repos/{owner}/{repo}/bypass-responses/secret-scanning/:bypass_response_id` | `/repositories/:repository_id/bypass-responses/secret-scanning/:bypass_response_id` | secret_scanning/bypass_responses.rb:5 | missing | - |

## Partial routes: what is missing

- **GET /repositories/:repository_id/branches/*** (partial (mounted)). Rust gap: rulesets are ignored for `protected` (crates/api/gitvault-api/src/branches/mod.rs:12-13); the renamed-branch redirect is not ported (crates/api/gitvault-api/src/branches/mod.rs:197-198). Legacy handler: op `repos/get-branch`; access `list_branches`; looks up `find_repo!`; statuses 200/301/404; errors 404 "Branch not found"; no instrumentation/webhook/job call in the handler body (`app/api/repository_branches.rb:1218-1238`)
- **GET /organizations/:organization_id/rulesets** (partial (unmounted)). Rust gap: enterprise (parent) rulesets are not ported (crates/api/gitvault-api-protection/src/rules_api.rs:570-571). Legacy handler: op `repos/get-org-rulesets`; access `manage_organization_ref_rules`; looks up `find_org!`; guards `ensure_plan_supports_org_rulesets!`; statuses 200/422; errors 422 "Invalid target found"; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:237-261`)

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### delegated_bypass.rb (8 missing)

- **GET /repositories/:repository_id/bypass-requests/push-rules**: op `repos/list-repo-push-bypass-requests`; access `write_repository_bypass_requests`; looks up `find_repo!`; guards `check_request_filters!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:10-34`)
- **GET /repositories/:repository_id/bypass-requests/push-rules/:bypass_request_number**: op `repos/get-repo-push-bypass-request`; access `write_repository_bypass_requests`; looks up `find_repo!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:36-47`)
- **GET /organizations/:organization_id/bypass-requests/push-rules**: op `orgs/list-push-bypass-requests`; access `write_org_bypass_requests`; looks up `find_org!`; guards `check_request_filters!`, `ensure_exemption_request_filter_exists!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:49-78`)
- **GET /enterprises/:enterprise_id/bypass-requests/push-rules**: op `enterprise-admin/list-push-bypass-requests`; access `administer_business`; looks up `find_enterprise!`; guards `check_request_filters!`, `ensure_exemption_request_filter_exists!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:80-109`)
- **GET /repositories/:repository_id/bypass-requests/repository-policies**: op `repos/list-repo-policy-bypass-requests`; access `write_repository_bypass_requests`; looks up `find_repo!`; guards `check_repository_delegated_bypass_supported!`, `check_request_filters!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:111-135`)
- **GET /repositories/:repository_id/bypass-requests/repository-policies/:bypass_request_number**: op `repos/get-repo-policy-bypass-request`; access `write_repository_bypass_requests`; looks up `find_repo!`; guards `check_repository_delegated_bypass_supported!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:137-148`)
- **GET /organizations/:organization_id/bypass-requests/repository-policies**: op `orgs/list-repo-policy-bypass-requests`; access `write_org_bypass_requests`; looks up `find_org!`; guards `check_repository_delegated_bypass_supported!`, `check_request_filters!`, `ensure_exemption_request_filter_exists!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:150-179`)
- **GET /enterprises/:enterprise_id/bypass-requests/repository-policies**: op `enterprise-admin/list-repo-policy-bypass-requests`; access `administer_business`; looks up `find_enterprise!`; guards `check_repository_delegated_bypass_supported!`, `check_request_filters!`, `ensure_exemption_request_filter_exists!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/delegated_bypass.rb:181-210`)

### rules_history.rb (6 missing)

- **GET /repositories/:repository_id/rulesets/:ruleset_id/history**: op `repos/get-repo-ruleset-history`; access `update_repository_rulesets`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:9-20`)
- **GET /organizations/:organization_id/rulesets/:ruleset_id/history**: op `orgs/get-org-ruleset-history`; access `manage_organization_ref_rules`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:22-33`)
- **GET /enterprises/:enterprise_id/rulesets/:ruleset_id/history**: op `enterprise-admin/get-enterprise-ruleset-history`; access `administer_business`; looks up `find_enterprise!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:35-46`)
- **GET /repositories/:repository_id/rulesets/:ruleset_id/history/:version_id**: op `repos/get-repo-ruleset-version`; access `update_repository_rulesets`; looks up `find_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:48-59`)
- **GET /organizations/:organization_id/rulesets/:ruleset_id/history/:version_id**: op `orgs/get-org-ruleset-version`; access `manage_organization_ref_rules`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:61-72`)
- **GET /enterprises/:enterprise_id/rulesets/:ruleset_id/history/:version_id**: op `enterprise-admin/get-enterprise-ruleset-version`; access `administer_business`; looks up `find_enterprise!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/rules_history.rb:74-85`)

### repository_rules.rb (5 missing)

- **POST /enterprises/:enterprise_id/rulesets**: op `repos/create-enterprise-ruleset`; access `administer_business`; looks up `find_enterprise!`; guards `ensure_plan_supports_org_and_enterprise_rules!`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:397-418`)
- **PUT /enterprises/:enterprise_id/rulesets/:ruleset_id**: op `repos/update-enterprise-ruleset`; access `administer_business`; looks up `find_enterprise!`; guards `ensure_plan_supports_org_and_enterprise_rules!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:420-437`)
- **GET /enterprises/:enterprise_id/rulesets/:ruleset_id**: op `repos/get-enterprise-ruleset`; access `administer_business`; looks up `find_enterprise!`; guards `ensure_plan_supports_org_and_enterprise_rules!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:439-452`)
- **GET /enterprises/:enterprise_id/rulesets**: op `repos/get-enterprise-rulesets`; access `administer_business`; looks up `find_enterprise!`; guards `ensure_plan_supports_org_and_enterprise_rules!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:454-469`)
- **DELETE /enterprises/:enterprise_id/rulesets/:ruleset_id**: op `repos/delete-enterprise-ruleset`; access `administer_business`; looks up `find_enterprise!`; guards `ensure_plan_supports_org_and_enterprise_rules!`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_rules.rb:471-488`)

### secret_scanning/bypass_requests.rb (5 missing)

- **GET /repositories/:repository_id/bypass-requests/secret-scanning**: op `secret-scanning/list-repo-bypass-requests`; access `list_secret_scanning_push_protection_requests`; looks up `find_repo!`; guards `check_request_filters!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_requests.rb:8-38`)
- **GET /repositories/:repository_id/bypass-requests/secret-scanning/:bypass_request_number**: op `secret-scanning/get-bypass-request`; access `list_secret_scanning_push_protection_requests`; looks up `find_repo!`; statuses 200/404; errors 404 "Bypass request not found"; 404 "Bypass request is not a secret scanning bypass request"; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_requests.rb:40-53`)
- **PATCH /repositories/:repository_id/bypass-requests/secret-scanning/:bypass_request_number**: op `secret-scanning/review-bypass-request`; access `review_secret_scanning_push_protection_requests`; looks up `find_repo!`; statuses 403/404/422; errors 404 "Bypass request not found"; 422 "Bypass request has been cancelled"; 403 "User is not a valid reviewer"; 422 "Bypass request has already been reviewed"; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_requests.rb:55-88`)
- **GET /organizations/:organization_id/bypass-requests/secret-scanning**: op `secret-scanning/list-org-bypass-requests`; access `org_read_secret_scanning_push_protection_requests`; looks up `find_org!`; guards `check_request_filters!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_requests.rb:90-122`)
- **GET /enterprises/:enterprise_id/bypass-requests/secret-scanning**: op `secret-scanning/list-enterprise-bypass-requests`; access `list_enterprise_secret_scanning_bypass_requests`; looks up `find_enterprise!`; guards `check_request_filters!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_requests.rb:124-156`)

### repository_branches.rb (2 missing)

- **POST /repositories/:repository_id/merge-upstream**: op `repos/merge-upstream`; access `merge_upstream`; looks up `find_repo!`; guards `ensure_branch_exists!`, `deliver_error_if_archived!`, `ensure_repo_writable!`; validation `receive(nil, required: true`, `validate_with_openapi`; statuses 200/409/422; errors 422 "Invalid request.\n\n#{error_messages}"; 409 "There are merge conflicts"; no instrumentation/webhook/job call in the handler body (`app/api/repository_branches.rb:176-229`)
- **POST /repositories/:repository_id/branches/*/rename**: op `repos/rename-branch`; access `get_repo`, `rename_branch`; looks up `find_repo!`; guards `ensure_repo_writable!`, `ensure_branch_exists!`; validation `receive_with_schema`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/repository_branches.rb:1240-1306`)

### secret_scanning/bypass_responses.rb (1 missing)

- **DELETE /repositories/:repository_id/bypass-responses/secret-scanning/:bypass_response_id**: op `secret-scanning/dismiss-bypass-response`; access `review_secret_scanning_push_protection_requests`; looks up `find_repo!`; statuses 204/403/404/422; errors 404 "Bypass response not found"; 403 "Cannot dismiss another reviewer's response"; 404 "Response's bypass request not found"; 404 "Response's bypass request is deleted"; no instrumentation/webhook/job call in the handler body (`app/api/secret_scanning/bypass_responses.rb:5-27`)

