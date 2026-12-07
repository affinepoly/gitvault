# REST gap inventory: actions

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **391**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 58
- partial (unmounted): 0
- missing: 333

Counts above are from the first inventory. Since then the repository
store routes are mounted, and REST wave 2 serves 95 more (rows marked
`ported+mounted`): every repository `actions/permissions` subresource,
caches, the OIDC subject template, organization secrets and variables
visible to a repository, organization secrets, variables, permissions,
runner groups, self-hosted runners and labels, cache usage, the OIDC
subject template, and the deprecated required workflows (a 422 after the
access check). Differences from legacy, by design: changing an OIDC
subject template needs administration of the repository or
organization and is audited; organization writes on runner groups and
runners inherited from an enterprise are refused with a 403.

Still unserved in these files, waiting for the run engine (roadmap item
6): organization runner registration and removal tokens, JIT configs,
runner downloads and version deprecations, hosted runners, scale sets,
and cache usage policies and storage or retention limits (enterprise
billing settings). Enterprise Actions endpoints follow with the
enterprise wave.

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/repos/{owner}/{repo}/actions/caches` | `/repositories/:repository_id/actions/caches` | actions_cache.rb:10 | ported+mounted | crates/api/gitvault-api-actions/src/caches.rs |
| DELETE | `/repos/{owner}/{repo}/actions/caches` | `/repositories/:repository_id/actions/caches` | actions_cache.rb:44 | ported+mounted | crates/api/gitvault-api-actions/src/caches.rs |
| DELETE | `/repos/{owner}/{repo}/actions/caches/:cache_id` | `/repositories/:repository_id/actions/caches/:cache_id` | actions_cache.rb:66 | ported+mounted | crates/api/gitvault-api-actions/src/caches.rs |
| GET | `/repos/{owner}/{repo}/actions/cache/usage` | `/repositories/:repository_id/actions/cache/usage` | actions_cache.rb:83 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:180 |
| GET | `/repos/{owner}/{repo}/actions/cache/usage-policy` | `/repositories/:repository_id/actions/cache/usage-policy` | actions_cache.rb:97 | missing | - |
| PATCH | `/repos/{owner}/{repo}/actions/cache/usage-policy` | `/repositories/:repository_id/actions/cache/usage-policy` | actions_cache.rb:113 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/cache/storage-limit` | `/repositories/:repository_id/actions/cache/storage-limit` | actions_cache.rb:133 | missing | - |
| PUT | `/repos/{owner}/{repo}/actions/cache/storage-limit` | `/repositories/:repository_id/actions/cache/storage-limit` | actions_cache.rb:163 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/cache/retention-limit` | `/repositories/:repository_id/actions/cache/retention-limit` | actions_cache.rb:185 | missing | - |
| PUT | `/repos/{owner}/{repo}/actions/cache/retention-limit` | `/repositories/:repository_id/actions/cache/retention-limit` | actions_cache.rb:204 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/dynamic` | `/repositories/:repository_id/actions/dynamic` | actions_dynamic_workflows.rb:8 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/dynamic/:execution_id` | `/repositories/:repository_id/actions/dynamic/:execution_id` | actions_dynamic_workflows.rb:71 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/policies` | `/repositories/:repository_id/actions/policies` | actions_policies.rb:7 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/policies` | `/repositories/:repository_id/actions/policies` | actions_policies.rb:27 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/policies/:policy_id` | `/repositories/:repository_id/actions/policies/:policy_id` | actions_policies.rb:55 | missing | - |
| PUT | `/repos/{owner}/{repo}/actions/policies/:policy_id` | `/repositories/:repository_id/actions/policies/:policy_id` | actions_policies.rb:71 | missing | - |
| DELETE | `/repos/{owner}/{repo}/actions/policies/:policy_id` | `/repositories/:repository_id/actions/policies/:policy_id` | actions_policies.rb:93 | missing | - |
| GET | `/orgs/{org}/actions/policies` | `/organizations/:organization_id/actions/policies` | actions_policies.rb:114 | missing | - |
| POST | `/orgs/{org}/actions/policies` | `/organizations/:organization_id/actions/policies` | actions_policies.rb:134 | missing | - |
| GET | `/orgs/{org}/actions/policies/:policy_id` | `/organizations/:organization_id/actions/policies/:policy_id` | actions_policies.rb:161 | missing | - |
| PUT | `/orgs/{org}/actions/policies/:policy_id` | `/organizations/:organization_id/actions/policies/:policy_id` | actions_policies.rb:177 | missing | - |
| DELETE | `/orgs/{org}/actions/policies/:policy_id` | `/organizations/:organization_id/actions/policies/:policy_id` | actions_policies.rb:198 | missing | - |
| GET | `/enterprises/{enterprise}/actions/policies` | `/enterprises/:enterprise_id/actions/policies` | actions_policies.rb:218 | missing | - |
| POST | `/enterprises/{enterprise}/actions/policies` | `/enterprises/:enterprise_id/actions/policies` | actions_policies.rb:235 | missing | - |
| GET | `/enterprises/{enterprise}/actions/policies/:policy_id` | `/enterprises/:enterprise_id/actions/policies/:policy_id` | actions_policies.rb:262 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/policies/:policy_id` | `/enterprises/:enterprise_id/actions/policies/:policy_id` | actions_policies.rb:278 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/policies/:policy_id` | `/enterprises/:enterprise_id/actions/policies/:policy_id` | actions_policies.rb:299 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/resolve/:ref` | `/repositories/:repository_id/actions/resolve/:ref` | actions_resolve.rb:9 | missing | - |
| POST | `same` | `/actions/runner-registration` | actions_runner_registration.rb:46 | missing | - |
| POST | `same` | `/actions/runners/register` | actions_runner_registration.rb:166 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/secrets/public-key` | `/repositories/:repository_id/actions/secrets/public-key` | actions_secrets.rb:17 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:129 |
| GET | `/repos/{owner}/{repo}/actions/secrets` | `/repositories/:repository_id/actions/secrets` | actions_secrets.rb:40 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:130 |
| GET | `/repos/{owner}/{repo}/actions/organization-secrets` | `/repositories/:repository_id/actions/organization-secrets` | actions_secrets.rb:68 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/repos/{owner}/{repo}/actions/secrets/:name` | `/repositories/:repository_id/actions/secrets/:name` | actions_secrets.rb:93 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:131 |
| DELETE | `/repos/{owner}/{repo}/actions/secrets/:name` | `/repositories/:repository_id/actions/secrets/:name` | actions_secrets.rb:119 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:131 |
| PUT | `/repos/{owner}/{repo}/actions/secrets/:name` | `/repositories/:repository_id/actions/secrets/:name` | actions_secrets.rb:147 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:131 |
| GET | `/repos/{owner}/{repo}/actions/variables` | `/repositories/:repository_id/actions/variables` | actions_variables.rb:14 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:142 |
| GET | `/repos/{owner}/{repo}/actions/organization-variables` | `/repositories/:repository_id/actions/organization-variables` | actions_variables.rb:45 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/repos/{owner}/{repo}/actions/variables/:name` | `/repositories/:repository_id/actions/variables/:name` | actions_variables.rb:77 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:146 |
| POST | `/repos/{owner}/{repo}/actions/variables` | `/repositories/:repository_id/actions/variables` | actions_variables.rb:104 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:142 |
| PATCH | `/repos/{owner}/{repo}/actions/variables/:name` | `/repositories/:repository_id/actions/variables/:name` | actions_variables.rb:144 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:146 |
| DELETE | `/repos/{owner}/{repo}/actions/variables/:name` | `/repositories/:repository_id/actions/variables/:name` | actions_variables.rb:185 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:146 |
| POST | `same` | `/marketplace/actions/verified_owners` | actions_verified_owners.rb:11 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/artifacts` | `/repositories/:repository_id/actions/runs/:run_id/artifacts` | artifacts.rb:8 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:123 |
| GET | `/repos/{owner}/{repo}/actions/artifacts/:artifact_id` | `/repositories/:repository_id/actions/artifacts/:artifact_id` | artifacts.rb:37 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:124 |
| GET | `/repos/{owner}/{repo}/actions/artifacts` | `/repositories/:repository_id/actions/artifacts` | artifacts.rb:55 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:122 |
| GET | `/repos/{owner}/{repo}/actions/artifacts/:artifact_id/zip` | `/repositories/:repository_id/actions/artifacts/:artifact_id/zip` | artifacts.rb:142 | missing | - |
| DELETE | `/repos/{owner}/{repo}/actions/artifacts/:artifact_id` | `/repositories/:repository_id/actions/artifacts/:artifact_id` | artifacts.rb:222 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:124 |
| GET | `/repos/{owner}/{repo}/actions/concurrency_groups` | `/repositories/:repository_id/actions/concurrency_groups` | concurrency_groups.rb:9 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/concurrency_groups/:group_name` | `/repositories/:repository_id/actions/concurrency_groups/:group_name` | concurrency_groups.rb:49 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/concurrency_groups` | `/repositories/:repository_id/actions/runs/:run_id/concurrency_groups` | concurrency_groups.rb:128 | missing | - |
| GET | `/repos/{owner}/{repo}/dependabot/secrets/public-key` | `/repositories/:repository_id/dependabot/secrets/public-key` | dependabot_secrets.rb:16 | missing | - |
| GET | `/repos/{owner}/{repo}/dependabot/secrets` | `/repositories/:repository_id/dependabot/secrets` | dependabot_secrets.rb:38 | missing | - |
| GET | `/repos/{owner}/{repo}/dependabot/secrets/:name` | `/repositories/:repository_id/dependabot/secrets/:name` | dependabot_secrets.rb:65 | missing | - |
| DELETE | `/repos/{owner}/{repo}/dependabot/secrets/:name` | `/repositories/:repository_id/dependabot/secrets/:name` | dependabot_secrets.rb:90 | missing | - |
| PUT | `/repos/{owner}/{repo}/dependabot/secrets/:name` | `/repositories/:repository_id/dependabot/secrets/:name` | dependabot_secrets.rb:117 | missing | - |
| GET | `/enterprises/{enterprise}/actions/cache/usage` | `/enterprises/:enterprise_id/actions/cache/usage` | enterprise_actions_cache.rb:10 | missing | - |
| GET | `/enterprises/{enterprise}/actions/cache/usage-policy` | `/enterprises/:enterprise_id/actions/cache/usage-policy` | enterprise_actions_cache.rb:26 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/cache/usage-policy` | `/enterprises/:enterprise_id/actions/cache/usage-policy` | enterprise_actions_cache.rb:42 | missing | - |
| GET | `/enterprises/{enterprise}/actions/cache/storage-limit` | `/enterprises/:enterprise_id/actions/cache/storage-limit` | enterprise_actions_cache.rb:62 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/cache/storage-limit` | `/enterprises/:enterprise_id/actions/cache/storage-limit` | enterprise_actions_cache.rb:80 | missing | - |
| GET | `/enterprises/{enterprise}/actions/cache/retention-limit` | `/enterprises/:enterprise_id/actions/cache/retention-limit` | enterprise_actions_cache.rb:101 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/cache/retention-limit` | `/enterprises/:enterprise_id/actions/cache/retention-limit` | enterprise_actions_cache.rb:119 | missing | - |
| GET | `/enterprises/{enterprise}/actions/data-stream/sinks` | `/enterprises/:enterprise_id/actions/data-stream/sinks` | enterprise_actions_data_stream_sinks.rb:8 | missing | - |
| GET | `/enterprises/{enterprise}/actions/data-stream/sinks/by-name/:name` | `/enterprises/:enterprise_id/actions/data-stream/sinks/by-name/:name` | enterprise_actions_data_stream_sinks.rb:22 | missing | - |
| GET | `/enterprises/{enterprise}/actions/data-stream/sinks/:sink_id` | `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` | enterprise_actions_data_stream_sinks.rb:36 | missing | - |
| POST | `/enterprises/{enterprise}/actions/data-stream/sinks` | `/enterprises/:enterprise_id/actions/data-stream/sinks` | enterprise_actions_data_stream_sinks.rb:50 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/data-stream/sinks/:sink_id` | `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` | enterprise_actions_data_stream_sinks.rb:64 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/data-stream/sinks/:sink_id` | `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` | enterprise_actions_data_stream_sinks.rb:78 | missing | - |
| POST | `/enterprises/{enterprise}/actions/data-stream/sinks/test-connection` | `/enterprises/:enterprise_id/actions/data-stream/sinks/test-connection` | enterprise_actions_data_stream_sinks.rb:92 | missing | - |
| POST | `/enterprises/{enterprise}/actions/data-stream/sinks/:sink_id/test-connection` | `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id/test-connection` | enterprise_actions_data_stream_sinks.rb:106 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/oidc/customization/issuer` | `/enterprises/:enterprise_id/actions/oidc/customization/issuer` | enterprise_actions_oidc_custom_issuer_api.rb:6 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions` | `/enterprises/:enterprise_id/actions/permissions` | enterprise_actions_permissions.rb:19 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions` | `/enterprises/:enterprise_id/actions/permissions` | enterprise_actions_permissions.rb:59 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/organizations` | `/enterprises/:enterprise_id/actions/permissions/organizations` | enterprise_actions_permissions.rb:101 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/organizations` | `/enterprises/:enterprise_id/actions/permissions/organizations` | enterprise_actions_permissions.rb:125 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/organizations/:organization_id` | `/enterprises/:enterprise_id/actions/permissions/organizations/:organization_id` | enterprise_actions_permissions.rb:163 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/permissions/organizations/:organization_id` | `/enterprises/:enterprise_id/actions/permissions/organizations/:organization_id` | enterprise_actions_permissions.rb:183 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/selected-actions` | `/enterprises/:enterprise_id/actions/permissions/selected-actions` | enterprise_actions_permissions.rb:203 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/selected-actions` | `/enterprises/:enterprise_id/actions/permissions/selected-actions` | enterprise_actions_permissions.rb:232 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/workflow` | `/enterprises/:enterprise_id/actions/permissions/workflow` | enterprise_actions_permissions.rb:285 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/workflow` | `/enterprises/:enterprise_id/actions/permissions/workflow` | enterprise_actions_permissions.rb:309 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/fork-pr-contributor-approval` | `/enterprises/:enterprise_id/actions/permissions/fork-pr-contributor-approval` | enterprise_actions_permissions.rb:334 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/fork-pr-contributor-approval` | `/enterprises/:enterprise_id/actions/permissions/fork-pr-contributor-approval` | enterprise_actions_permissions.rb:354 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/fork-pr-workflows-private-repos` | `/enterprises/:enterprise_id/actions/permissions/fork-pr-workflows-private-repos` | enterprise_actions_permissions.rb:382 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/fork-pr-workflows-private-repos` | `/enterprises/:enterprise_id/actions/permissions/fork-pr-workflows-private-repos` | enterprise_actions_permissions.rb:407 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/self-hosted-runners` | `/enterprises/:enterprise_id/actions/permissions/self-hosted-runners` | enterprise_actions_permissions.rb:438 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/self-hosted-runners` | `/enterprises/:enterprise_id/actions/permissions/self-hosted-runners` | enterprise_actions_permissions.rb:459 | missing | - |
| GET | `/enterprises/{enterprise}/actions/permissions/artifact-and-log-retention` | `/enterprises/:enterprise_id/actions/permissions/artifact-and-log-retention` | enterprise_actions_permissions.rb:485 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/permissions/artifact-and-log-retention` | `/enterprises/:enterprise_id/actions/permissions/artifact-and-log-retention` | enterprise_actions_permissions.rb:506 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/custom` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom` | enterprise_api_custom_images.rb:19 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/custom/:image_definition_id` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id` | enterprise_api_custom_images.rb:36 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/custom/:image_definition_id/versions` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions` | enterprise_api_custom_images.rb:54 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | enterprise_api_custom_images.rb:81 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/hosted-runners/images/custom/:image_definition_id` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id` | enterprise_api_custom_images.rb:109 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | enterprise_api_custom_images.rb:143 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners` | `/enterprises/:enterprise_id/actions/hosted-runners` | enterprise_hosted_runners.rb:12 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/limits` | `/enterprises/:enterprise_id/actions/hosted-runners/limits` | enterprise_hosted_runners.rb:45 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/machine-sizes` | `/enterprises/:enterprise_id/actions/hosted-runners/machine-sizes` | enterprise_hosted_runners.rb:69 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/gitvault-owned` | `/enterprises/:enterprise_id/actions/hosted-runners/images/gitvault-owned` | enterprise_hosted_runners.rb:91 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/images/partner` | `/enterprises/:enterprise_id/actions/hosted-runners/images/partner` | enterprise_hosted_runners.rb:108 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/platforms` | `/enterprises/:enterprise_id/actions/hosted-runners/platforms` | enterprise_hosted_runners.rb:125 | missing | - |
| GET | `/enterprises/{enterprise}/actions/hosted-runners/:hosted_runner_id` | `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` | enterprise_hosted_runners.rb:148 | missing | - |
| POST | `/enterprises/{enterprise}/actions/hosted-runners` | `/enterprises/:enterprise_id/actions/hosted-runners` | enterprise_hosted_runners.rb:182 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/hosted-runners/:hosted_runner_id` | `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` | enterprise_hosted_runners.rb:288 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/hosted-runners/:hosted_runner_id` | `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` | enterprise_hosted_runners.rb:429 | missing | - |
| POST | `same` | `/enterprise-installation/usage-metrics/actions-job-executions` | enterprise_installation_actions_job_executions.rb:12 | missing | - |
| GET | `/enterprises/{enterprise}/actions/gitvault-hosted-runners/:runner_id` | `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/:runner_id` | enterprise_larger_github_runners.rb:11 | missing | - |
| GET | `/enterprises/{enterprise}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | enterprise_larger_github_runners.rb:36 | missing | - |
| GET | `/enterprises/{enterprise}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | enterprise_larger_github_runners.rb:60 | missing | - |
| POST | `/enterprises/{enterprise}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | enterprise_larger_github_runners.rb:86 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | enterprise_larger_github_runners.rb:116 | missing | - |
| GET | `/enterprises/{enterprise}/actions/oidc/customization/properties/repo` | `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo` | enterprise_oidc_custom_property_inclusion_api.rb:7 | missing | - |
| POST | `/enterprises/{enterprise}/actions/oidc/customization/properties/repo` | `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo` | enterprise_oidc_custom_property_inclusion_api.rb:23 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/oidc/customization/properties/repo/:custom_property_name` | `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo/:custom_property_name` | enterprise_oidc_custom_property_inclusion_api.rb:52 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runner-groups` | `/enterprises/:enterprise_id/actions/runner-groups` | enterprise_runner_groups.rb:17 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` | enterprise_runner_groups.rb:75 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runner-groups` | `/enterprises/:enterprise_id/actions/runner-groups` | enterprise_runner_groups.rb:125 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` | enterprise_runner_groups.rb:204 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` | enterprise_runner_groups.rb:250 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/hosted-runners` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/hosted-runners` | enterprise_runner_groups.rb:344 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/runners` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners` | enterprise_runner_groups.rb:381 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/runners` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners` | enterprise_runner_groups.rb:428 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/runners/:runner_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners/:runner_id` | enterprise_runner_groups.rb:461 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/runners/:runner_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners/:runner_id` | enterprise_runner_groups.rb:493 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/organizations` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations` | enterprise_runner_groups.rb:525 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/organizations` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations` | enterprise_runner_groups.rb:550 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/organizations/:organization_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations/:organization_id` | enterprise_runner_groups.rb:586 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runner-groups/:runner_group_id/organizations/:organization_id` | `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations/:organization_id` | enterprise_runner_groups.rb:622 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/scalesets` | `/enterprises/:enterprise_id/actions/runners/scalesets` | enterprise_runner_scale_sets.rb:11 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/scalesets` | `/enterprises/:enterprise_id/actions/runners/scalesets` | enterprise_runner_scale_sets.rb:40 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` | enterprise_runner_scale_sets.rb:68 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` | enterprise_runner_scale_sets.rb:95 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` | enterprise_runner_scale_sets.rb:127 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/sessions` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions` | enterprise_runner_scale_sets.rb:153 | missing | - |
| PATCH | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` | enterprise_runner_scale_sets.rb:182 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` | enterprise_runner_scale_sets.rb:209 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/generate-jitconfig` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/generate-jitconfig` | enterprise_runner_scale_sets.rb:236 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/acquirablejobs` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/acquirablejobs` | enterprise_runner_scale_sets.rb:265 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/scalesets/:runner_scale_set_id/acquirejobs` | `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/acquirejobs` | enterprise_runner_scale_sets.rb:281 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/registration-token` | `/enterprises/:enterprise_id/actions/runners/registration-token` | enterprise_runners.rb:17 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/generate-jitconfig` | `/enterprises/:enterprise_id/actions/runners/generate-jitconfig` | enterprise_runners.rb:40 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runners/:runner_id` | `/enterprises/:enterprise_id/actions/runners/:runner_id` | enterprise_runners.rb:74 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/remove-token` | `/enterprises/:enterprise_id/actions/runners/remove-token` | enterprise_runners.rb:100 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/deprecations/:version` | `/enterprises/:enterprise_id/actions/runners/deprecations/:version` | enterprise_runners.rb:123 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/downloads` | `/enterprises/:enterprise_id/actions/runners/downloads` | enterprise_runners.rb:149 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners` | `/enterprises/:enterprise_id/actions/runners` | enterprise_runners.rb:173 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/:runner_id` | `/enterprises/:enterprise_id/actions/runners/:runner_id` | enterprise_runners.rb:205 | missing | - |
| GET | `/enterprises/{enterprise}/actions/runners/:runner_id/labels` | `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` | enterprise_runners.rb:232 | missing | - |
| POST | `/enterprises/{enterprise}/actions/runners/:runner_id/labels` | `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` | enterprise_runners.rb:250 | missing | - |
| PUT | `/enterprises/{enterprise}/actions/runners/:runner_id/labels` | `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` | enterprise_runners.rb:268 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runners/:runner_id/labels` | `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` | enterprise_runners.rb:286 | missing | - |
| DELETE | `/enterprises/{enterprise}/actions/runners/:runner_id/labels/:name` | `/enterprises/:enterprise_id/actions/runners/:runner_id/labels/:name` | enterprise_runners.rb:304 | missing | - |
| GET | `/repos/{owner}/{repo}/environments/:environment/variables` | `/repositories/:repository_id/environments/:environment/variables` | environment_actions_variables.rb:14 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment/variables/:name` | `/repositories/:repository_id/environments/:environment/variables/:name` | environment_actions_variables.rb:47 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| POST | `/repos/{owner}/{repo}/environments/:environment/variables` | `/repositories/:repository_id/environments/:environment/variables` | environment_actions_variables.rb:75 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| PATCH | `/repos/{owner}/{repo}/environments/:environment/variables/:name` | `/repositories/:repository_id/environments/:environment/variables/:name` | environment_actions_variables.rb:117 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| DELETE | `/repos/{owner}/{repo}/environments/:environment/variables/:name` | `/repositories/:repository_id/environments/:environment/variables/:name` | environment_actions_variables.rb:159 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment/secrets/public-key` | `/repositories/:repository_id/environments/:environment/secrets/public-key` | environment_secrets.rb:17 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment/secrets` | `/repositories/:repository_id/environments/:environment/secrets` | environment_secrets.rb:46 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| GET | `/repos/{owner}/{repo}/environments/:environment/secrets/:name` | `/repositories/:repository_id/environments/:environment/secrets/:name` | environment_secrets.rb:80 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| DELETE | `/repos/{owner}/{repo}/environments/:environment/secrets/:name` | `/repositories/:repository_id/environments/:environment/secrets/:name` | environment_secrets.rb:112 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| PUT | `/repos/{owner}/{repo}/environments/:environment/secrets/:name` | `/repositories/:repository_id/environments/:environment/secrets/:name` | environment_secrets.rb:145 | ported+mounted | crates/api/gitvault-api-actions/src/lib.rs |
| POST | `same` | `/internal/actions/abuse-batch-info` | internal/actions.rb:19 | missing | - |
| POST | `/internal/repos/{owner}/{repo}/actions/dynamic` | `/internal/repositories/:repository_id/actions/dynamic` | internal/actions_dynamic_workflows.rb:31 | missing | - |
| POST | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions` | internal/actions_image_deployment.rb:28 | missing | - |
| GET | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version` | internal/actions_image_deployment.rb:57 | missing | - |
| PATCH | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version` | internal/actions_image_deployment.rb:73 | missing | - |
| GET | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id` | internal/actions_image_deployment.rb:95 | missing | - |
| POST | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version/start-macos-provision` | internal/actions_image_deployment.rb:108 | missing | - |
| POST | `same` | `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version/rollback` | internal/actions_image_deployment.rb:126 | missing | - |
| GET | `/internal/repos/{owner}/{repo}/actions/runs/:run_id/jobs/:job_id/summary` | `/internal/repositories/:repository_id/actions/runs/:run_id/jobs/:job_id/summary` | internal/actions_job_summary.rb:33 | missing | - |
| GET | `same` | `/internal/immutable-actions/:action_owner/:action_name/download/:version_sha` | internal/immutable_actions.rb:19 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/jobs` | `/repositories/:repository_id/actions/runs/:run_id/jobs` | jobs.rb:10 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:119 |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/attempts/:attempt_number/jobs` | `/repositories/:repository_id/actions/runs/:run_id/attempts/:attempt_number/jobs` | jobs.rb:38 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/jobs/:job_id` | `/repositories/:repository_id/actions/jobs/:job_id` | jobs.rb:60 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:120 |
| GET | `/repos/{owner}/{repo}/actions/jobs/:job_id/debugger` | `/repositories/:repository_id/actions/jobs/:job_id/debugger` | jobs.rb:75 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/jobs/:job_id/logs` | `/repositories/:repository_id/actions/jobs/:job_id/logs` | jobs.rb:115 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/jobs/:job_id/rerun` | `/repositories/:repository_id/actions/jobs/:job_id/rerun` | jobs.rb:178 | missing | - |
| GET | `/orgs/{org}/actions/cache/usage-by-repository` | `/organizations/:organization_id/actions/cache/usage-by-repository` | organization_actions_cache.rb:8 | ported+mounted | crates/api/gitvault-api-actions/src/caches.rs |
| GET | `/orgs/{org}/actions/cache/usage` | `/organizations/:organization_id/actions/cache/usage` | organization_actions_cache.rb:23 | ported+mounted | crates/api/gitvault-api-actions/src/caches.rs |
| GET | `/orgs/{org}/actions/cache/storage-limit` | `/organizations/:organization_id/actions/cache/storage-limit` | organization_actions_cache.rb:38 | missing | - |
| PUT | `/orgs/{org}/actions/cache/storage-limit` | `/organizations/:organization_id/actions/cache/storage-limit` | organization_actions_cache.rb:56 | missing | - |
| GET | `/orgs/{org}/actions/cache/retention-limit` | `/organizations/:organization_id/actions/cache/retention-limit` | organization_actions_cache.rb:77 | missing | - |
| PUT | `/orgs/{org}/actions/cache/retention-limit` | `/organizations/:organization_id/actions/cache/retention-limit` | organization_actions_cache.rb:95 | missing | - |
| GET | `/orgs/{org}/actions/data-stream/sinks` | `/organizations/:organization_id/actions/data-stream/sinks` | organization_actions_data_stream_sinks.rb:8 | missing | - |
| GET | `/orgs/{org}/actions/data-stream/sinks/by-name/:name` | `/organizations/:organization_id/actions/data-stream/sinks/by-name/:name` | organization_actions_data_stream_sinks.rb:24 | missing | - |
| GET | `/orgs/{org}/actions/data-stream/sinks/:sink_id` | `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` | organization_actions_data_stream_sinks.rb:40 | missing | - |
| POST | `/orgs/{org}/actions/data-stream/sinks` | `/organizations/:organization_id/actions/data-stream/sinks` | organization_actions_data_stream_sinks.rb:56 | missing | - |
| PATCH | `/orgs/{org}/actions/data-stream/sinks/:sink_id` | `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` | organization_actions_data_stream_sinks.rb:72 | missing | - |
| DELETE | `/orgs/{org}/actions/data-stream/sinks/:sink_id` | `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` | organization_actions_data_stream_sinks.rb:88 | missing | - |
| POST | `/orgs/{org}/actions/data-stream/sinks/test-connection` | `/organizations/:organization_id/actions/data-stream/sinks/test-connection` | organization_actions_data_stream_sinks.rb:104 | missing | - |
| POST | `/orgs/{org}/actions/data-stream/sinks/:sink_id/test-connection` | `/organizations/:organization_id/actions/data-stream/sinks/:sink_id/test-connection` | organization_actions_data_stream_sinks.rb:120 | missing | - |
| GET | `/orgs/{org}/actions/permissions` | `/organizations/:organization_id/actions/permissions` | organization_actions_permissions.rb:20 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions` | `/organizations/:organization_id/actions/permissions` | organization_actions_permissions.rb:68 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/repositories` | `/organizations/:organization_id/actions/permissions/repositories` | organization_actions_permissions.rb:125 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/repositories` | `/organizations/:organization_id/actions/permissions/repositories` | organization_actions_permissions.rb:152 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/repositories/:repository_id` | `/organizations/:organization_id/actions/permissions/repositories/:repository_id` | organization_actions_permissions.rb:186 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| DELETE | `/orgs/{org}/actions/permissions/repositories/:repository_id` | `/organizations/:organization_id/actions/permissions/repositories/:repository_id` | organization_actions_permissions.rb:206 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/selected-actions` | `/organizations/:organization_id/actions/permissions/selected-actions` | organization_actions_permissions.rb:227 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/selected-actions` | `/organizations/:organization_id/actions/permissions/selected-actions` | organization_actions_permissions.rb:258 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/workflow` | `/organizations/:organization_id/actions/permissions/workflow` | organization_actions_permissions.rb:302 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/workflow` | `/organizations/:organization_id/actions/permissions/workflow` | organization_actions_permissions.rb:330 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/fork-pr-contributor-approval` | `/organizations/:organization_id/actions/permissions/fork-pr-contributor-approval` | organization_actions_permissions.rb:374 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/fork-pr-contributor-approval` | `/organizations/:organization_id/actions/permissions/fork-pr-contributor-approval` | organization_actions_permissions.rb:395 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/fork-pr-workflows-private-repos` | `/organizations/:organization_id/actions/permissions/fork-pr-workflows-private-repos` | organization_actions_permissions.rb:424 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/fork-pr-workflows-private-repos` | `/organizations/:organization_id/actions/permissions/fork-pr-workflows-private-repos` | organization_actions_permissions.rb:450 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/self-hosted-runners` | `/organizations/:organization_id/actions/permissions/self-hosted-runners` | organization_actions_permissions.rb:477 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/self-hosted-runners` | `/organizations/:organization_id/actions/permissions/self-hosted-runners` | organization_actions_permissions.rb:508 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/self-hosted-runners/repositories` | `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories` | organization_actions_permissions.rb:545 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/self-hosted-runners/repositories` | `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories` | organization_actions_permissions.rb:573 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/self-hosted-runners/repositories/:repository_id` | `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories/:repository_id` | organization_actions_permissions.rb:610 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| DELETE | `/orgs/{org}/actions/permissions/self-hosted-runners/repositories/:repository_id` | `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories/:repository_id` | organization_actions_permissions.rb:636 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/permissions/artifact-and-log-retention` | `/organizations/:organization_id/actions/permissions/artifact-and-log-retention` | organization_actions_permissions.rb:662 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| PUT | `/orgs/{org}/actions/permissions/artifact-and-log-retention` | `/organizations/:organization_id/actions/permissions/artifact-and-log-retention` | organization_actions_permissions.rb:684 | ported+mounted | crates/api/gitvault-api-actions/src/org_permissions.rs |
| GET | `/orgs/{org}/actions/secrets/public-key` | `/organizations/:organization_id/actions/secrets/public-key` | organization_actions_secrets.rb:16 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/secrets` | `/organizations/:organization_id/actions/secrets` | organization_actions_secrets.rb:42 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/secrets/:name` | `/organizations/:organization_id/actions/secrets/:name` | organization_actions_secrets.rb:73 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| DELETE | `/orgs/{org}/actions/secrets/:name` | `/organizations/:organization_id/actions/secrets/:name` | organization_actions_secrets.rb:102 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PUT | `/orgs/{org}/actions/secrets/:name` | `/organizations/:organization_id/actions/secrets/:name` | organization_actions_secrets.rb:133 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/secrets/:name/repositories` | `/organizations/:organization_id/actions/secrets/:name/repositories` | organization_actions_secrets.rb:194 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PUT | `/orgs/{org}/actions/secrets/:name/repositories/:repository_id` | `/organizations/:organization_id/actions/secrets/:name/repositories/:repository_id` | organization_actions_secrets.rb:230 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| DELETE | `/orgs/{org}/actions/secrets/:name/repositories/:repository_id` | `/organizations/:organization_id/actions/secrets/:name/repositories/:repository_id` | organization_actions_secrets.rb:291 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PUT | `/orgs/{org}/actions/secrets/:name/repositories` | `/organizations/:organization_id/actions/secrets/:name/repositories` | organization_actions_secrets.rb:349 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/variables` | `/organizations/:organization_id/actions/variables` | organization_actions_variables.rb:14 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/variables/:name` | `/organizations/:organization_id/actions/variables/:name` | organization_actions_variables.rb:45 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| POST | `/orgs/{org}/actions/variables` | `/organizations/:organization_id/actions/variables` | organization_actions_variables.rb:72 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PATCH | `/orgs/{org}/actions/variables/:name` | `/organizations/:organization_id/actions/variables/:name` | organization_actions_variables.rb:119 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| DELETE | `/orgs/{org}/actions/variables/:name` | `/organizations/:organization_id/actions/variables/:name` | organization_actions_variables.rb:186 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/variables/:name/repositories` | `/organizations/:organization_id/actions/variables/:name/repositories` | organization_actions_variables.rb:214 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PUT | `/orgs/{org}/actions/variables/:name/repositories` | `/organizations/:organization_id/actions/variables/:name/repositories` | organization_actions_variables.rb:251 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| PUT | `/orgs/{org}/actions/variables/:name/repositories/:repository_id` | `/organizations/:organization_id/actions/variables/:name/repositories/:repository_id` | organization_actions_variables.rb:303 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| DELETE | `/orgs/{org}/actions/variables/:name/repositories/:repository_id` | `/organizations/:organization_id/actions/variables/:name/repositories/:repository_id` | organization_actions_variables.rb:360 | ported+mounted | crates/api/gitvault-api-actions/src/org_secrets.rs |
| GET | `/orgs/{org}/actions/hosted-runners/images/custom` | `/organizations/:organization_id/actions/hosted-runners/images/custom` | organization_api_custom_images.rb:17 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/images/custom/:image_definition_id` | `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id` | organization_api_custom_images.rb:34 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/images/custom/:image_definition_id/versions` | `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions` | organization_api_custom_images.rb:52 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | organization_api_custom_images.rb:78 | missing | - |
| DELETE | `/orgs/{org}/actions/hosted-runners/images/custom/:image_definition_id` | `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id` | organization_api_custom_images.rb:106 | missing | - |
| DELETE | `/orgs/{org}/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` | organization_api_custom_images.rb:140 | missing | - |
| GET | `/orgs/{org}/dependabot/secrets/public-key` | `/organizations/:organization_id/dependabot/secrets/public-key` | organization_dependabot_secrets.rb:16 | missing | - |
| GET | `/orgs/{org}/dependabot/secrets` | `/organizations/:organization_id/dependabot/secrets` | organization_dependabot_secrets.rb:38 | missing | - |
| GET | `/orgs/{org}/dependabot/secrets/:name` | `/organizations/:organization_id/dependabot/secrets/:name` | organization_dependabot_secrets.rb:65 | missing | - |
| DELETE | `/orgs/{org}/dependabot/secrets/:name` | `/organizations/:organization_id/dependabot/secrets/:name` | organization_dependabot_secrets.rb:90 | missing | - |
| PUT | `/orgs/{org}/dependabot/secrets/:name` | `/organizations/:organization_id/dependabot/secrets/:name` | organization_dependabot_secrets.rb:117 | missing | - |
| GET | `/orgs/{org}/dependabot/secrets/:name/repositories` | `/organizations/:organization_id/dependabot/secrets/:name/repositories` | organization_dependabot_secrets.rb:174 | missing | - |
| PUT | `/orgs/{org}/dependabot/secrets/:name/repositories/:repository_id` | `/organizations/:organization_id/dependabot/secrets/:name/repositories/:repository_id` | organization_dependabot_secrets.rb:206 | missing | - |
| DELETE | `/orgs/{org}/dependabot/secrets/:name/repositories/:repository_id` | `/organizations/:organization_id/dependabot/secrets/:name/repositories/:repository_id` | organization_dependabot_secrets.rb:263 | missing | - |
| PUT | `/orgs/{org}/dependabot/secrets/:name/repositories` | `/organizations/:organization_id/dependabot/secrets/:name/repositories` | organization_dependabot_secrets.rb:317 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners` | `/organizations/:organization_id/actions/hosted-runners` | organization_hosted_runners.rb:12 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/limits` | `/organizations/:organization_id/actions/hosted-runners/limits` | organization_hosted_runners.rb:47 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/machine-sizes` | `/organizations/:organization_id/actions/hosted-runners/machine-sizes` | organization_hosted_runners.rb:72 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/images/gitvault-owned` | `/organizations/:organization_id/actions/hosted-runners/images/gitvault-owned` | organization_hosted_runners.rb:95 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/images/partner` | `/organizations/:organization_id/actions/hosted-runners/images/partner` | organization_hosted_runners.rb:113 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/platforms` | `/organizations/:organization_id/actions/hosted-runners/platforms` | organization_hosted_runners.rb:131 | missing | - |
| GET | `/orgs/{org}/actions/hosted-runners/:hosted_runner_id` | `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` | organization_hosted_runners.rb:155 | missing | - |
| POST | `/orgs/{org}/actions/hosted-runners` | `/organizations/:organization_id/actions/hosted-runners` | organization_hosted_runners.rb:191 | missing | - |
| PATCH | `/orgs/{org}/actions/hosted-runners/:hosted_runner_id` | `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` | organization_hosted_runners.rb:297 | missing | - |
| DELETE | `/orgs/{org}/actions/hosted-runners/:hosted_runner_id` | `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` | organization_hosted_runners.rb:438 | missing | - |
| GET | `/orgs/{org}/actions/gitvault-hosted-runners/:runner_id` | `/organizations/:organization_id/actions/gitvault-hosted-runners/:runner_id` | organization_larger_github_runners.rb:11 | missing | - |
| GET | `/orgs/{org}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | organization_larger_github_runners.rb:36 | missing | - |
| GET | `/orgs/{org}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | organization_larger_github_runners.rb:62 | missing | - |
| POST | `/orgs/{org}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` | organization_larger_github_runners.rb:88 | missing | - |
| DELETE | `/orgs/{org}/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` | organization_larger_github_runners.rb:119 | missing | - |
| GET | `/orgs/{org}/actions/oidc/customization/properties/repo` | `/organizations/:organization_id/actions/oidc/customization/properties/repo` | organization_oidc_custom_property_inclusion_api.rb:7 | missing | - |
| POST | `/orgs/{org}/actions/oidc/customization/properties/repo` | `/organizations/:organization_id/actions/oidc/customization/properties/repo` | organization_oidc_custom_property_inclusion_api.rb:23 | missing | - |
| DELETE | `/orgs/{org}/actions/oidc/customization/properties/repo/:custom_property_name` | `/organizations/:organization_id/actions/oidc/customization/properties/repo/:custom_property_name` | organization_oidc_custom_property_inclusion_api.rb:52 | missing | - |
| GET | `/orgs/{org}/actions/oidc/customization/sub` | `/organizations/:organization_id/actions/oidc/customization/sub` | organization_oidc_custom_sub_claim_template_api.rb:8 | ported+mounted | crates/api/gitvault-api-actions/src/oidc.rs |
| PUT | `/orgs/{org}/actions/oidc/customization/sub` | `/organizations/:organization_id/actions/oidc/customization/sub` | organization_oidc_custom_sub_claim_template_api.rb:34 | ported+mounted | crates/api/gitvault-api-actions/src/oidc.rs |
| GET | `/orgs/{org}/actions/runner-groups` | `/organizations/:organization_id/actions/runner-groups` | organization_runner_groups.rb:20 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| GET | `/orgs/{org}/actions/runner-groups/:runner_group_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id` | organization_runner_groups.rb:87 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| POST | `/orgs/{org}/actions/runner-groups` | `/organizations/:organization_id/actions/runner-groups` | organization_runner_groups.rb:140 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| DELETE | `/orgs/{org}/actions/runner-groups/:runner_group_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id` | organization_runner_groups.rb:226 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PATCH | `/orgs/{org}/actions/runner-groups/:runner_group_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id` | organization_runner_groups.rb:275 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| GET | `/orgs/{org}/actions/runner-groups/:runner_group_id/hosted-runners` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/hosted-runners` | organization_runner_groups.rb:376 | missing | - |
| GET | `/orgs/{org}/actions/runner-groups/:runner_group_id/runners` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners` | organization_runner_groups.rb:435 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PUT | `/orgs/{org}/actions/runner-groups/:runner_group_id/runners` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners` | organization_runner_groups.rb:484 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PUT | `/orgs/{org}/actions/runner-groups/:runner_group_id/runners/:runner_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners/:runner_id` | organization_runner_groups.rb:520 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| DELETE | `/orgs/{org}/actions/runner-groups/:runner_group_id/runners/:runner_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners/:runner_id` | organization_runner_groups.rb:555 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| GET | `/orgs/{org}/actions/runner-groups/:runner_group_id/repositories` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories` | organization_runner_groups.rb:590 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PUT | `/orgs/{org}/actions/runner-groups/:runner_group_id/repositories` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories` | organization_runner_groups.rb:618 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PUT | `/orgs/{org}/actions/runner-groups/:runner_group_id/repositories/:repository_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories/:repository_id` | organization_runner_groups.rb:657 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| DELETE | `/orgs/{org}/actions/runner-groups/:runner_group_id/repositories/:repository_id` | `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories/:repository_id` | organization_runner_groups.rb:696 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| POST | `/orgs/{org}/actions/runners/scalesets` | `/organizations/:organization_id/actions/runners/scalesets` | organization_runner_scale_sets.rb:11 | missing | - |
| GET | `/orgs/{org}/actions/runners/scalesets` | `/organizations/:organization_id/actions/runners/scalesets` | organization_runner_scale_sets.rb:42 | missing | - |
| GET | `/orgs/{org}/actions/runners/scalesets/:scale_set_id` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` | organization_runner_scale_sets.rb:72 | missing | - |
| PATCH | `/orgs/{org}/actions/runners/scalesets/:scale_set_id` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` | organization_runner_scale_sets.rb:99 | missing | - |
| DELETE | `/orgs/{org}/actions/runners/scalesets/:scale_set_id` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` | organization_runner_scale_sets.rb:131 | missing | - |
| POST | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/sessions` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions` | organization_runner_scale_sets.rb:157 | missing | - |
| PATCH | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | organization_runner_scale_sets.rb:186 | missing | - |
| DELETE | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | organization_runner_scale_sets.rb:213 | missing | - |
| POST | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/generate-jitconfig` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/generate-jitconfig` | organization_runner_scale_sets.rb:240 | missing | - |
| GET | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/acquirablejobs` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/acquirablejobs` | organization_runner_scale_sets.rb:270 | missing | - |
| POST | `/orgs/{org}/actions/runners/scalesets/:scale_set_id/acquirejobs` | `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/acquirejobs` | organization_runner_scale_sets.rb:288 | missing | - |
| POST | `/orgs/{org}/actions/runners/registration-token` | `/organizations/:organization_id/actions/runners/registration-token` | organization_runners.rb:17 | missing | - |
| POST | `/orgs/{org}/actions/runners/generate-jitconfig` | `/organizations/:organization_id/actions/runners/generate-jitconfig` | organization_runners.rb:43 | missing | - |
| DELETE | `/orgs/{org}/actions/runners/:runner_id` | `/organizations/:organization_id/actions/runners/:runner_id` | organization_runners.rb:78 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| POST | `/orgs/{org}/actions/runners/remove-token` | `/organizations/:organization_id/actions/runners/remove-token` | organization_runners.rb:106 | missing | - |
| GET | `/orgs/{org}/actions/runners/deprecations/:version` | `/organizations/:organization_id/actions/runners/deprecations/:version` | organization_runners.rb:131 | missing | - |
| GET | `/orgs/{org}/actions/runners/downloads` | `/organizations/:organization_id/actions/runners/downloads` | organization_runners.rb:159 | missing | - |
| GET | `/orgs/{org}/actions/runners` | `/organizations/:organization_id/actions/runners` | organization_runners.rb:185 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| GET | `/orgs/{org}/actions/runners/:runner_id` | `/organizations/:organization_id/actions/runners/:runner_id` | organization_runners.rb:219 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| GET | `/orgs/{org}/actions/runners/:runner_id/labels` | `/organizations/:organization_id/actions/runners/:runner_id/labels` | organization_runners.rb:248 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| POST | `/orgs/{org}/actions/runners/:runner_id/labels` | `/organizations/:organization_id/actions/runners/:runner_id/labels` | organization_runners.rb:268 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| PUT | `/orgs/{org}/actions/runners/:runner_id/labels` | `/organizations/:organization_id/actions/runners/:runner_id/labels` | organization_runners.rb:288 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| DELETE | `/orgs/{org}/actions/runners/:runner_id/labels` | `/organizations/:organization_id/actions/runners/:runner_id/labels` | organization_runners.rb:308 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| DELETE | `/orgs/{org}/actions/runners/:runner_id/labels/:name` | `/organizations/:organization_id/actions/runners/:runner_id/labels/:name` | organization_runners.rb:328 | ported+mounted | crates/api/gitvault-api-actions/src/org_runners.rs |
| POST | `/repos/{owner}/{repo}/releases/:release_id/assets/policies` | `/repositories/:repository_id/releases/:release_id/assets/policies` | policies.rb:34 | missing | - |
| POST | `same` | `/user-attachments/assets/policies` | policies.rb:91 | missing | - |
| POST | `same` | `/migrations/:migration_id/archive/policies` | policies.rb:195 | missing | - |
| POST | `/orgs/{org}/gei/archive/policies` | `/organizations/:organization_id/gei/archive/policies` | policies.rb:239 | missing | - |
| POST | `same` | `/businesses/:slug/user-accounts-uploads/policies` | policies.rb:297 | missing | - |
| POST | `/repos/{owner}/{repo}/code-scanning/codeql/databases/:language/policies` | `/repositories/:repository_id/code-scanning/codeql/databases/:language/policies` | policies.rb:345 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/permissions` | `/repositories/:repository_id/actions/permissions` | repository_actions_permissions.rb:26 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:175 |
| PUT | `/repos/{owner}/{repo}/actions/permissions` | `/repositories/:repository_id/actions/permissions` | repository_actions_permissions.rb:61 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/selected-actions` | `/repositories/:repository_id/actions/permissions/selected-actions` | repository_actions_permissions.rb:131 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| PUT | `/repos/{owner}/{repo}/actions/permissions/selected-actions` | `/repositories/:repository_id/actions/permissions/selected-actions` | repository_actions_permissions.rb:156 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/access` | `/repositories/:repository_id/actions/permissions/access` | repository_actions_permissions.rb:206 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| PUT | `/repos/{owner}/{repo}/actions/permissions/access` | `/repositories/:repository_id/actions/permissions/access` | repository_actions_permissions.rb:239 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/workflow` | `/repositories/:repository_id/actions/permissions/workflow` | repository_actions_permissions.rb:298 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| PUT | `/repos/{owner}/{repo}/actions/permissions/workflow` | `/repositories/:repository_id/actions/permissions/workflow` | repository_actions_permissions.rb:324 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/fork-pr-contributor-approval` | `/repositories/:repository_id/actions/permissions/fork-pr-contributor-approval` | repository_actions_permissions.rb:366 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| PUT | `/repos/{owner}/{repo}/actions/permissions/fork-pr-contributor-approval` | `/repositories/:repository_id/actions/permissions/fork-pr-contributor-approval` | repository_actions_permissions.rb:388 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/fork-pr-workflows-private-repos` | `/repositories/:repository_id/actions/permissions/fork-pr-workflows-private-repos` | repository_actions_permissions.rb:419 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| PUT | `/repos/{owner}/{repo}/actions/permissions/fork-pr-workflows-private-repos` | `/repositories/:repository_id/actions/permissions/fork-pr-workflows-private-repos` | repository_actions_permissions.rb:447 | ported+mounted | crates/api/gitvault-api-actions/src/settings.rs |
| GET | `/repos/{owner}/{repo}/actions/permissions/artifact-and-log-retention` | `/repositories/:repository_id/actions/permissions/artifact-and-log-retention` | repository_actions_permissions.rb:475 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:176 |
| PUT | `/repos/{owner}/{repo}/actions/permissions/artifact-and-log-retention` | `/repositories/:repository_id/actions/permissions/artifact-and-log-retention` | repository_actions_permissions.rb:496 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:176 |
| POST | `/repos/{owner}/{repo}/immutable-actions/migrate-semver-releases` | `/repositories/:repository_id/immutable-actions/migrate-semver-releases` | repository_actions_releases_migration.rb:6 | missing | - |
| GET | `/repos/{owner}/{repo}/immutable-actions/migration-status` | `/repositories/:repository_id/immutable-actions/migration-status` | repository_actions_releases_migration.rb:25 | missing | - |
| POST | `/repos/{owner}/{repo}/actions-runners/registration` | `/repositories/:repository_id/actions-runners/registration` | repository_actions_runners.rb:30 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/oidc/customization/sub` | `/repositories/:repository_id/actions/oidc/customization/sub` | repository_oidc_custom_sub_claim_template.rb:9 | ported+mounted | crates/api/gitvault-api-actions/src/oidc.rs |
| PUT | `/repos/{owner}/{repo}/actions/oidc/customization/sub` | `/repositories/:repository_id/actions/oidc/customization/sub` | repository_oidc_custom_sub_claim_template.rb:50 | ported+mounted | crates/api/gitvault-api-actions/src/oidc.rs |
| GET | `/repos/{owner}/{repo}/actions/runner-groups` | `/repositories/:repository_id/actions/runner-groups` | repository_runner_groups.rb:19 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runners/scalesets` | `/repositories/:repository_id/actions/runners/scalesets` | repository_runner_scale_sets.rb:11 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners/scalesets` | `/repositories/:repository_id/actions/runners/scalesets` | repository_runner_scale_sets.rb:41 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` | repository_runner_scale_sets.rb:69 | missing | - |
| PATCH | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` | repository_runner_scale_sets.rb:97 | missing | - |
| DELETE | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` | repository_runner_scale_sets.rb:130 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/sessions` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions` | repository_runner_scale_sets.rb:156 | missing | - |
| PATCH | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | repository_runner_scale_sets.rb:185 | missing | - |
| DELETE | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` | repository_runner_scale_sets.rb:212 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/generate-jitconfig` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/generate-jitconfig` | repository_runner_scale_sets.rb:239 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/acquirablejobs` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/acquirablejobs` | repository_runner_scale_sets.rb:269 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runners/scalesets/:scale_set_id/acquirejobs` | `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/acquirejobs` | repository_runner_scale_sets.rb:285 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/runners/registration-token` | `/repositories/:repository_id/actions/runners/registration-token` | repository_runners.rb:16 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:160 |
| POST | `/repos/{owner}/{repo}/actions/runners/generate-jitconfig` | `/repositories/:repository_id/actions/runners/generate-jitconfig` | repository_runners.rb:53 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners` | `/repositories/:repository_id/actions/runners` | repository_runners.rb:90 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:159 |
| POST | `/repos/{owner}/{repo}/actions/runners/remove-token` | `/repositories/:repository_id/actions/runners/remove-token` | repository_runners.rb:122 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:161 |
| GET | `/repos/{owner}/{repo}/actions/runners/deprecations/:version` | `/repositories/:repository_id/actions/runners/deprecations/:version` | repository_runners.rb:146 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners/downloads` | `/repositories/:repository_id/actions/runners/downloads` | repository_runners.rb:171 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runners/:runner_id` | `/repositories/:repository_id/actions/runners/:runner_id` | repository_runners.rb:195 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:162 |
| DELETE | `/repos/{owner}/{repo}/actions/runners/:runner_id` | `/repositories/:repository_id/actions/runners/:runner_id` | repository_runners.rb:222 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:162 |
| GET | `/repos/{owner}/{repo}/actions/runners/:runner_id/labels` | `/repositories/:repository_id/actions/runners/:runner_id/labels` | repository_runners.rb:248 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:166 |
| POST | `/repos/{owner}/{repo}/actions/runners/:runner_id/labels` | `/repositories/:repository_id/actions/runners/:runner_id/labels` | repository_runners.rb:266 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:166 |
| PUT | `/repos/{owner}/{repo}/actions/runners/:runner_id/labels` | `/repositories/:repository_id/actions/runners/:runner_id/labels` | repository_runners.rb:284 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:166 |
| DELETE | `/repos/{owner}/{repo}/actions/runners/:runner_id/labels` | `/repositories/:repository_id/actions/runners/:runner_id/labels` | repository_runners.rb:302 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:166 |
| DELETE | `/repos/{owner}/{repo}/actions/runners/:runner_id/labels/:name` | `/repositories/:repository_id/actions/runners/:runner_id/labels/:name` | repository_runners.rb:320 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:173 |
| GET | `/orgs/{org}/actions/required_workflows/:required_workflow_id` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` | required_workflows.rb:7 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/orgs/{org}/actions/required_workflows` | `/organizations/:organization_id/actions/required_workflows` | required_workflows.rb:20 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| POST | `/orgs/{org}/actions/required_workflows` | `/organizations/:organization_id/actions/required_workflows` | required_workflows.rb:33 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| PATCH | `/orgs/{org}/actions/required_workflows/:required_workflow_id` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` | required_workflows.rb:46 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| DELETE | `/orgs/{org}/actions/required_workflows/:required_workflow_id` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` | required_workflows.rb:59 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/orgs/{org}/actions/required_workflows/:required_workflow_id/repositories` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories` | required_workflows.rb:72 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| DELETE | `/orgs/{org}/actions/required_workflows/:required_workflow_id/repositories/:repository_id` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories/:repository_id` | required_workflows.rb:85 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| PUT | `/orgs/{org}/actions/required_workflows/:required_workflow_id/repositories/:repository_id` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories/:repository_id` | required_workflows.rb:98 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| PUT | `/orgs/{org}/actions/required_workflows/:required_workflow_id/repositories` | `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories` | required_workflows.rb:111 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/repos/{owner}/{repo}/actions/required_workflows` | `/repositories/:repository_id/actions/required_workflows` | required_workflows.rb:125 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/repos/{owner}/{repo}/actions/required_workflows/:required_workflow_id` | `/repositories/:repository_id/actions/required_workflows/:required_workflow_id` | required_workflows.rb:138 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/repos/{owner}/{repo}/actions/required_workflows/:required_workflow_id/timing` | `/repositories/:repository_id/actions/required_workflows/:required_workflow_id/timing` | required_workflows.rb:151 | ported+mounted | crates/api/gitvault-api-actions/src/required_workflows.rs |
| GET | `/repos/{owner}/{repo}/actions/workflows/:workflow_id/runs` | `/repositories/:repository_id/actions/workflows/:workflow_id/runs` | workflow_runs.rb:11 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:107 |
| GET | `/repos/{owner}/{repo}/actions/runs` | `/repositories/:repository_id/actions/runs` | workflow_runs.rb:97 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:108 |
| GET | `/repos/{owner}/{repo}/actions/required_workflows/:required_workflow_id/runs` | `/repositories/:repository_id/actions/required_workflows/:required_workflow_id/runs` | workflow_runs.rb:158 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id` | `/repositories/:repository_id/actions/runs/:run_id` | workflow_runs.rb:239 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:109 |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/attempts/:attempt_number` | `/repositories/:repository_id/actions/runs/:run_id/attempts/:attempt_number` | workflow_runs.rb:258 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/logs` | `/repositories/:repository_id/actions/runs/:run_id/logs` | workflow_runs.rb:284 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:110 |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/attempts/:attempt_number/logs` | `/repositories/:repository_id/actions/runs/:run_id/attempts/:attempt_number/logs` | workflow_runs.rb:340 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:111 |
| DELETE | `/repos/{owner}/{repo}/actions/runs/:run_id/logs` | `/repositories/:repository_id/actions/runs/:run_id/logs` | workflow_runs.rb:397 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:110 |
| DELETE | `/repos/{owner}/{repo}/actions/runs/:run_id` | `/repositories/:repository_id/actions/runs/:run_id` | workflow_runs.rb:424 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:109 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/approve` | `/repositories/:repository_id/actions/runs/:run_id/approve` | workflow_runs.rb:454 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:112 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/rerun` | `/repositories/:repository_id/actions/runs/:run_id/rerun` | workflow_runs.rb:500 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:113 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/retry` | `/repositories/:repository_id/actions/runs/:run_id/retry` | workflow_runs.rb:518 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:114 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/rerun-failed-jobs` | `/repositories/:repository_id/actions/runs/:run_id/rerun-failed-jobs` | workflow_runs.rb:533 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:115 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/cancel` | `/repositories/:repository_id/actions/runs/:run_id/cancel` | workflow_runs.rb:550 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:116 |
| POST | `/repos/{owner}/{repo}/actions/runs/:run_id/force-cancel` | `/repositories/:repository_id/actions/runs/:run_id/force-cancel` | workflow_runs.rb:595 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:117 |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/timing` | `/repositories/:repository_id/actions/runs/:run_id/timing` | workflow_runs.rb:640 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/runs/:run_id/approvals` | `/repositories/:repository_id/actions/runs/:run_id/approvals` | workflow_runs.rb:672 | missing | - |
| GET | `/repos/{owner}/{repo}/actions/workflows` | `/repositories/:repository_id/actions/workflows` | workflows.rb:9 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:101 |
| GET | `/repos/{owner}/{repo}/actions/workflows/:workflow_id` | `/repositories/:repository_id/actions/workflows/:workflow_id` | workflows.rb:24 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:102 |
| GET | `/repos/{owner}/{repo}/actions/workflows/:workflow_id/timing` | `/repositories/:repository_id/actions/workflows/:workflow_id/timing` | workflows.rb:38 | missing | - |
| POST | `/repos/{owner}/{repo}/actions/workflows/:workflow_id/dispatches` | `/repositories/:repository_id/actions/workflows/:workflow_id/dispatches` | workflows.rb:56 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:105 |
| PUT | `/repos/{owner}/{repo}/actions/workflows/:workflow_id/enable` | `/repositories/:repository_id/actions/workflows/:workflow_id/enable` | workflows.rb:119 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:103 |
| PUT | `/repos/{owner}/{repo}/actions/workflows/:workflow_id/disable` | `/repositories/:repository_id/actions/workflows/:workflow_id/disable` | workflows.rb:144 | ported-unmounted | crates/api/gitvault-api-actions/src/lib.rs:104 |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### organization_actions_permissions.rb (22 missing)

- GET `/organizations/:organization_id/actions/permissions` (organization_actions_permissions.rb:20), op `actions/get-gitvault-actions-permissions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions` (organization_actions_permissions.rb:68), op `actions/set-gitvault-actions-permissions-organization`, access `write_actions_settings_org`, statuses 204/404/409
- GET `/organizations/:organization_id/actions/permissions/repositories` (organization_actions_permissions.rb:125), op `actions/list-selected-repositories-enabled-gitvault-actions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/repositories` (organization_actions_permissions.rb:152), op `actions/set-selected-repositories-enabled-gitvault-actions-organization`, access `write_actions_settings_org`, statuses 204/404/422
- PUT `/organizations/:organization_id/actions/permissions/repositories/:repository_id` (organization_actions_permissions.rb:186), op `actions/enable-selected-repository-gitvault-actions-organization`, access `write_actions_settings_org`, statuses 204/404
- DELETE `/organizations/:organization_id/actions/permissions/repositories/:repository_id` (organization_actions_permissions.rb:206), op `actions/disable-selected-repository-gitvault-actions-organization`, access `write_actions_settings_org`, statuses 204/404
- GET `/organizations/:organization_id/actions/permissions/selected-actions` (organization_actions_permissions.rb:227), op `actions/get-allowed-actions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/selected-actions` (organization_actions_permissions.rb:258), op `actions/set-allowed-actions-organization`, access `write_actions_settings_org`, statuses 204/404/409/422
- GET `/organizations/:organization_id/actions/permissions/workflow` (organization_actions_permissions.rb:302), op `actions/get-gitvault-actions-default-workflow-permissions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/workflow` (organization_actions_permissions.rb:330), op `actions/set-gitvault-actions-default-workflow-permissions-organization`, access `write_actions_settings_org`, statuses 204/404/409
- GET `/organizations/:organization_id/actions/permissions/fork-pr-contributor-approval` (organization_actions_permissions.rb:374), op `actions/get-fork-pr-contributor-approval-permissions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/fork-pr-contributor-approval` (organization_actions_permissions.rb:395), op `actions/set-fork-pr-contributor-approval-permissions-organization`, access `write_actions_settings_org`, statuses 204/404/422
- GET `/organizations/:organization_id/actions/permissions/fork-pr-workflows-private-repos` (organization_actions_permissions.rb:424), op `actions/get-private-repo-fork-pr-workflows-settings-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/fork-pr-workflows-private-repos` (organization_actions_permissions.rb:450), op `actions/set-private-repo-fork-pr-workflows-settings-organization`, access `write_actions_settings_org`, statuses 204/404/422
- GET `/organizations/:organization_id/actions/permissions/self-hosted-runners` (organization_actions_permissions.rb:477), op `actions/get-self-hosted-runners-permissions-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/self-hosted-runners` (organization_actions_permissions.rb:508), op `actions/set-self-hosted-runners-permissions-organization`, access `write_actions_settings_org`, statuses 204/404/409/422
- GET `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories` (organization_actions_permissions.rb:545), op `actions/list-selected-repositories-self-hosted-runners-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories` (organization_actions_permissions.rb:573), op `actions/set-selected-repositories-self-hosted-runners-organization`, access `write_actions_settings_org`, statuses 204/404/422
- PUT `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories/:repository_id` (organization_actions_permissions.rb:610), op `actions/enable-selected-repository-self-hosted-runners-organization`, access `write_actions_settings_org`, statuses 204/404
- DELETE `/organizations/:organization_id/actions/permissions/self-hosted-runners/repositories/:repository_id` (organization_actions_permissions.rb:636), op `actions/disable-selected-repository-self-hosted-runners-organization`, access `write_actions_settings_org`, statuses 204/404
- GET `/organizations/:organization_id/actions/permissions/artifact-and-log-retention` (organization_actions_permissions.rb:662), op `actions/get-artifact-and-log-retention-settings-organization`, access `read_actions_settings_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/permissions/artifact-and-log-retention` (organization_actions_permissions.rb:684), op `actions/set-artifact-and-log-retention-settings-organization`, access `write_actions_settings_org`, statuses 204/404/409/422

  Side effects in this group: job `AllowActionsInSelectedReposJob` (x1), job `AllowSelfHostedRunnersInSelectedReposJob` (x1)
  Common guards: `forbid_message`, `check_permissions_selected!`, `check_self_hosted_runners_selected!`, `check_allow_specified_actions!`, `check_can_update_specified_actions!`, `require_approval`, `require_approval_for_fork_pr_workflows`
  Flags/conditions: `multi_tenant_enterprise?`

### enterprise_actions_permissions.rb (18 missing)

- GET `/enterprises/:enterprise_id/actions/permissions` (enterprise_actions_permissions.rb:19), op `enterprise-admin/get-gitvault-actions-permissions-enterprise`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions` (enterprise_actions_permissions.rb:59), op `enterprise-admin/set-gitvault-actions-permissions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404/409
- GET `/enterprises/:enterprise_id/actions/permissions/organizations` (enterprise_actions_permissions.rb:101), op `enterprise-admin/list-selected-organizations-enabled-gitvault-actions-enterprise`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/organizations` (enterprise_actions_permissions.rb:125), op `enterprise-admin/set-selected-organizations-enabled-gitvault-actions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404/422
- PUT `/enterprises/:enterprise_id/actions/permissions/organizations/:organization_id` (enterprise_actions_permissions.rb:163), op `enterprise-admin/enable-selected-organization-gitvault-actions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404
- DELETE `/enterprises/:enterprise_id/actions/permissions/organizations/:organization_id` (enterprise_actions_permissions.rb:183), op `enterprise-admin/disable-selected-organization-gitvault-actions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404
- GET `/enterprises/:enterprise_id/actions/permissions/selected-actions` (enterprise_actions_permissions.rb:203), op `enterprise-admin/get-allowed-actions-enterprise`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/selected-actions` (enterprise_actions_permissions.rb:232), op `enterprise-admin/set-allowed-actions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404/409/422
- GET `/enterprises/:enterprise_id/actions/permissions/workflow` (enterprise_actions_permissions.rb:285), op `actions/get-gitvault-actions-default-workflow-permissions-enterprise`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/workflow` (enterprise_actions_permissions.rb:309), op `actions/set-gitvault-actions-default-workflow-permissions-enterprise`, access `write_actions_admin_enterprise`, statuses 204/404
- GET `/enterprises/:enterprise_id/actions/permissions/fork-pr-contributor-approval` (enterprise_actions_permissions.rb:334), op `enterprise-admin/get-fork-pr-contributor-approval-permissions`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/fork-pr-contributor-approval` (enterprise_actions_permissions.rb:354), op `enterprise-admin/set-fork-pr-contributor-approval-permissions`, access `write_actions_admin_enterprise`, statuses 204/404/422
- GET `/enterprises/:enterprise_id/actions/permissions/fork-pr-workflows-private-repos` (enterprise_actions_permissions.rb:382), op `enterprise-admin/get-private-repo-fork-pr-workflows-settings`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/fork-pr-workflows-private-repos` (enterprise_actions_permissions.rb:407), op `enterprise-admin/set-private-repo-fork-pr-workflows-settings`, access `write_actions_admin_enterprise`, statuses 204/404/422
- GET `/enterprises/:enterprise_id/actions/permissions/self-hosted-runners` (enterprise_actions_permissions.rb:438), op `enterprise-admin/get-self-hosted-runners-permissions`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/self-hosted-runners` (enterprise_actions_permissions.rb:459), op `enterprise-admin/set-self-hosted-runners-permissions`, access `write_actions_admin_enterprise`, statuses 204/404
- GET `/enterprises/:enterprise_id/actions/permissions/artifact-and-log-retention` (enterprise_actions_permissions.rb:485), op `enterprise-admin/get-artifact-and-log-retention-settings`, access `read_actions_admin_enterprise`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/permissions/artifact-and-log-retention` (enterprise_actions_permissions.rb:506), op `enterprise-admin/set-artifact-and-log-retention-settings`, access `write_actions_admin_enterprise`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_permissions_selected!`, `check_allow_specific_actions!`, `require_approval_for_fork_pr_workflows`, `require_approval`, `require_approvals`
  Flags/conditions: `multi_tenant_enterprise?`

### actions_policies.rb (15 missing)

- GET `/repositories/:repository_id/actions/policies` (actions_policies.rb:7), op `actions/get-repo-actions-policies`, access `update_repository_rulesets`, statuses 200
- POST `/repositories/:repository_id/actions/policies` (actions_policies.rb:27), op `actions/create-repo-actions-policy`, access `update_repository_rulesets`, statuses 201/422
- GET `/repositories/:repository_id/actions/policies/:policy_id` (actions_policies.rb:55), op `actions/get-repo-actions-policy`, access `update_repository_rulesets`, statuses 200
- PUT `/repositories/:repository_id/actions/policies/:policy_id` (actions_policies.rb:71), op `actions/update-repo-actions-policy`, access `update_repository_rulesets`, statuses 200
- DELETE `/repositories/:repository_id/actions/policies/:policy_id` (actions_policies.rb:93), op `actions/delete-repo-actions-policy`, access `update_repository_rulesets`, statuses 204/422
- GET `/organizations/:organization_id/actions/policies` (actions_policies.rb:114), op `actions/get-org-actions-policies`, access `manage_organization_ref_rules`, statuses 200
- POST `/organizations/:organization_id/actions/policies` (actions_policies.rb:134), op `actions/create-org-actions-policy`, access `manage_organization_ref_rules`, statuses 201/422
- GET `/organizations/:organization_id/actions/policies/:policy_id` (actions_policies.rb:161), op `actions/get-org-actions-policy`, access `manage_organization_ref_rules`, statuses 200
- PUT `/organizations/:organization_id/actions/policies/:policy_id` (actions_policies.rb:177), op `actions/update-org-actions-policy`, access `manage_organization_ref_rules`, statuses 200
- DELETE `/organizations/:organization_id/actions/policies/:policy_id` (actions_policies.rb:198), op `actions/delete-org-actions-policy`, access `manage_organization_ref_rules`, statuses 204/422
- GET `/enterprises/:enterprise_id/actions/policies` (actions_policies.rb:218), op `actions/get-enterprise-actions-policies`, access `administer_business`, statuses 200
- POST `/enterprises/:enterprise_id/actions/policies` (actions_policies.rb:235), op `actions/create-enterprise-actions-policy`, access `administer_business`, statuses 201/422
- GET `/enterprises/:enterprise_id/actions/policies/:policy_id` (actions_policies.rb:262), op `actions/get-enterprise-actions-policy`, access `administer_business`, statuses 200
- PUT `/enterprises/:enterprise_id/actions/policies/:policy_id` (actions_policies.rb:278), op `actions/update-enterprise-actions-policy`, access `administer_business`, statuses 200
- DELETE `/enterprises/:enterprise_id/actions/policies/:policy_id` (actions_policies.rb:299), op `actions/delete-enterprise-actions-policy`, access `administer_business`, statuses 204/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_feature_enabled!`, `ensure_plan_supports_actions_policies!`, `ensure_plan_supports_org_actions_policies!`, `ensure_plan_supports_enterprise_actions_policies!`, `ensure_repo_writable!`

### enterprise_runner_groups.rb (14 missing)

- GET `/enterprises/:enterprise_id/actions/runner-groups` (enterprise_runner_groups.rb:17), op `enterprise-admin/list-self-hosted-runner-groups-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` (enterprise_runner_groups.rb:75), op `enterprise-admin/get-self-hosted-runner-group-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- POST `/enterprises/:enterprise_id/actions/runner-groups` (enterprise_runner_groups.rb:125), op `enterprise-admin/create-self-hosted-runner-group-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/201/400/404/422
- DELETE `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` (enterprise_runner_groups.rb:204), op `enterprise-admin/delete-self-hosted-runner-group-from-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404/422
- PATCH `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id` (enterprise_runner_groups.rb:250), op `enterprise-admin/update-self-hosted-runner-group-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/400/404/422
- GET `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/hosted-runners` (enterprise_runner_groups.rb:344), op `enterprise-admin/list-gitvault-hosted-runners-in-group-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners` (enterprise_runner_groups.rb:381), op `enterprise-admin/list-self-hosted-runners-in-group-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners` (enterprise_runner_groups.rb:428), op `enterprise-admin/set-self-hosted-runners-in-group-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404
- PUT `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners/:runner_id` (enterprise_runner_groups.rb:461), op `enterprise-admin/add-self-hosted-runner-to-group-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404
- DELETE `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/runners/:runner_id` (enterprise_runner_groups.rb:493), op `enterprise-admin/remove-self-hosted-runner-from-group-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404
- GET `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations` (enterprise_runner_groups.rb:525), op `enterprise-admin/list-org-access-to-self-hosted-runner-group-in-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- PUT `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations` (enterprise_runner_groups.rb:550), op `enterprise-admin/set-org-access-to-self-hosted-runner-group-in-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404
- PUT `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations/:organization_id` (enterprise_runner_groups.rb:586), op `enterprise-admin/add-org-access-to-self-hosted-runner-group-in-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404/422
- DELETE `/enterprises/:enterprise_id/actions/runner-groups/:runner_group_id/organizations/:organization_id` (enterprise_runner_groups.rb:622), op `enterprise-admin/remove-org-access-to-self-hosted-runner-group-in-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_tenant!`, `ensure_no_runners_in_group`, `ensure_larger_runners_and_launch_ready!`
  Flags/conditions: `actions_runners_skip_group_pagination_on_remoteauth`, `actions_runner_group_runners_server_side_pagination`

### organization_runner_groups.rb (14 missing)

- GET `/organizations/:organization_id/actions/runner-groups` (organization_runner_groups.rb:20), op `actions/list-self-hosted-runner-groups-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runner-groups/:runner_group_id` (organization_runner_groups.rb:87), op `actions/get-self-hosted-runner-group-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- POST `/organizations/:organization_id/actions/runner-groups` (organization_runner_groups.rb:140), op `actions/create-self-hosted-runner-group-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/201/400/404/409/422
- DELETE `/organizations/:organization_id/actions/runner-groups/:runner_group_id` (organization_runner_groups.rb:226), op `actions/delete-self-hosted-runner-group-from-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404/422
- PATCH `/organizations/:organization_id/actions/runner-groups/:runner_group_id` (organization_runner_groups.rb:275), op `actions/update-self-hosted-runner-group-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/400/404/409/422
- GET `/organizations/:organization_id/actions/runner-groups/:runner_group_id/hosted-runners` (organization_runner_groups.rb:376), op `actions/list-gitvault-hosted-runners-in-group-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404/422
- GET `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners` (organization_runner_groups.rb:435), op `actions/list-self-hosted-runners-in-group-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- PUT `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners` (organization_runner_groups.rb:484), op `actions/set-self-hosted-runners-in-group-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- PUT `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners/:runner_id` (organization_runner_groups.rb:520), op `actions/add-self-hosted-runner-to-group-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- DELETE `/organizations/:organization_id/actions/runner-groups/:runner_group_id/runners/:runner_id` (organization_runner_groups.rb:555), op `actions/remove-self-hosted-runner-from-group-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- GET `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories` (organization_runner_groups.rb:590), op `actions/list-repo-access-to-self-hosted-runner-group-in-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- PUT `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories` (organization_runner_groups.rb:618), op `actions/set-repo-access-to-self-hosted-runner-group-in-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- PUT `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories/:repository_id` (organization_runner_groups.rb:657), op `actions/add-repo-access-to-self-hosted-runner-group-in-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404/422
- DELETE `/organizations/:organization_id/actions/runner-groups/:runner_group_id/repositories/:repository_id` (organization_runner_groups.rb:696), op `actions/remove-repo-access-to-self-hosted-runner-group-in-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `ensure_org_tenant!`, `ensure_no_runners_in_group`, `ensure_larger_runners_and_launch_ready!`
  Flags/conditions: `actions_runners_skip_group_pagination_on_remoteauth`, `actions_runner_group_runners_server_side_pagination`

### enterprise_runners.rb (13 missing)

- POST `/enterprises/:enterprise_id/actions/runners/registration-token` (enterprise_runners.rb:17), op `enterprise-admin/create-registration-token-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 201/404
- POST `/enterprises/:enterprise_id/actions/runners/generate-jitconfig` (enterprise_runners.rb:40), op `actions/generate-runner-jitconfig-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 201/404/409
- DELETE `/enterprises/:enterprise_id/actions/runners/:runner_id` (enterprise_runners.rb:74), op `enterprise-admin/delete-self-hosted-runner-from-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404
- POST `/enterprises/:enterprise_id/actions/runners/remove-token` (enterprise_runners.rb:100), op `enterprise-admin/create-remove-token-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 201/404
- GET `/enterprises/:enterprise_id/actions/runners/deprecations/:version` (enterprise_runners.rb:123), op `enterprise-admin/get-runner-version-deprecation-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runners/downloads` (enterprise_runners.rb:149), op `enterprise-admin/list-runner-applications-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runners` (enterprise_runners.rb:173), op `enterprise-admin/list-self-hosted-runners-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runners/:runner_id` (enterprise_runners.rb:205), op `enterprise-admin/get-self-hosted-runner-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` (enterprise_runners.rb:232), op `enterprise-admin/list-labels-for-self-hosted-runner-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 404
- POST `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` (enterprise_runners.rb:250), op `enterprise-admin/add-custom-labels-to-self-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 404
- PUT `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` (enterprise_runners.rb:268), op `enterprise-admin/set-custom-labels-for-self-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 404
- DELETE `/enterprises/:enterprise_id/actions/runners/:runner_id/labels` (enterprise_runners.rb:286), op `enterprise-admin/remove-all-custom-labels-from-self-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 404
- DELETE `/enterprises/:enterprise_id/actions/runners/:runner_id/labels/:name` (enterprise_runners.rb:304), op `enterprise-admin/remove-custom-label-from-self-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_tenant!`
  Flags/conditions: `actions_runner_version_deprecation_api`

### organization_runners.rb (13 missing)

- POST `/organizations/:organization_id/actions/runners/registration-token` (organization_runners.rb:17), op `actions/create-registration-token-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 201/404
- POST `/organizations/:organization_id/actions/runners/generate-jitconfig` (organization_runners.rb:43), op `actions/generate-runner-jitconfig-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 201/404/409
- DELETE `/organizations/:organization_id/actions/runners/:runner_id` (organization_runners.rb:78), op `actions/delete-self-hosted-runner-from-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- POST `/organizations/:organization_id/actions/runners/remove-token` (organization_runners.rb:106), op `actions/create-remove-token-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 201/404
- GET `/organizations/:organization_id/actions/runners/deprecations/:version` (organization_runners.rb:131), op `actions/get-runner-version-deprecation-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/downloads` (organization_runners.rb:159), op `actions/list-runner-applications-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners` (organization_runners.rb:185), op `actions/list-self-hosted-runners-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/:runner_id` (organization_runners.rb:219), op `actions/get-self-hosted-runner-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/:runner_id/labels` (organization_runners.rb:248), op `actions/list-labels-for-self-hosted-runner-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 404
- POST `/organizations/:organization_id/actions/runners/:runner_id/labels` (organization_runners.rb:268), op `actions/add-custom-labels-to-self-hosted-runner-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 404
- PUT `/organizations/:organization_id/actions/runners/:runner_id/labels` (organization_runners.rb:288), op `actions/set-custom-labels-for-self-hosted-runner-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 404
- DELETE `/organizations/:organization_id/actions/runners/:runner_id/labels` (organization_runners.rb:308), op `actions/remove-all-custom-labels-from-self-hosted-runner-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 404
- DELETE `/organizations/:organization_id/actions/runners/:runner_id/labels/:name` (organization_runners.rb:328), op `actions/remove-custom-label-from-self-hosted-runner-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `ensure_tenant!`
  Flags/conditions: `actions_runner_version_deprecation_api`

### required_workflows.rb (12 missing)

- GET `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` (required_workflows.rb:7), op `actions/get-required-workflow`, access `read_required_workflows`
- GET `/organizations/:organization_id/actions/required_workflows` (required_workflows.rb:20), op `actions/list-required-workflows`, access `read_required_workflows`
- POST `/organizations/:organization_id/actions/required_workflows` (required_workflows.rb:33), op `actions/create-required-workflow`, access `write_required_workflows`
- PATCH `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` (required_workflows.rb:46), op `actions/update-required-workflow`, access `write_required_workflows`
- DELETE `/organizations/:organization_id/actions/required_workflows/:required_workflow_id` (required_workflows.rb:59), op `actions/delete-required-workflow`, access `write_required_workflows`
- GET `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories` (required_workflows.rb:72), op `actions/list-selected-repositories-required-workflow`, access `read_required_workflows`
- DELETE `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories/:repository_id` (required_workflows.rb:85), op `actions/remove-selected-repo-from-required-workflow`, access `write_required_workflows`
- PUT `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories/:repository_id` (required_workflows.rb:98), op `actions/add-selected-repo-to-required-workflow`, access `write_required_workflows`
- PUT `/organizations/:organization_id/actions/required_workflows/:required_workflow_id/repositories` (required_workflows.rb:111), op `actions/set-selected-repos-to-required-workflow`, access `write_required_workflows`
- GET `/repositories/:repository_id/actions/required_workflows` (required_workflows.rb:125), op `actions/list-repo-required-workflows`, access `read_actions`
- GET `/repositories/:repository_id/actions/required_workflows/:required_workflow_id` (required_workflows.rb:138), op `actions/get-repo-required-workflow`, access `read_actions`
- GET `/repositories/:repository_id/actions/required_workflows/:required_workflow_id/timing` (required_workflows.rb:151), op `actions/get-repo-required-workflow-usage`, access `read_actions`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### enterprise_runner_scale_sets.rb (11 missing)

- POST `/enterprises/:enterprise_id/actions/runners/scalesets` (enterprise_runner_scale_sets.rb:11), op `enterprise-admin/create-runner-scale-set-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409
- GET `/enterprises/:enterprise_id/actions/runners/scalesets` (enterprise_runner_scale_sets.rb:40), op `enterprise-admin/list-runner-scale-sets-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404/409
- GET `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` (enterprise_runner_scale_sets.rb:68), op `enterprise-admin/get-runner-scale-set-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404/409
- PATCH `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` (enterprise_runner_scale_sets.rb:95), op `enterprise-admin/update-runner-scale-set-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409
- DELETE `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id` (enterprise_runner_scale_sets.rb:127), op `enterprise-admin/delete-runner-scale-set-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404/409
- POST `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions` (enterprise_runner_scale_sets.rb:153), op `enterprise-admin/create-runner-scale-set-session-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409
- PATCH `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` (enterprise_runner_scale_sets.rb:182), op `enterprise-admin/refresh-runner-scale-set-session-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409
- DELETE `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/sessions/:session_id` (enterprise_runner_scale_sets.rb:209), op `enterprise-admin/delete-runner-scale-set-session-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 204/404/409
- POST `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/generate-jitconfig` (enterprise_runner_scale_sets.rb:236), op `enterprise-admin/generate-runner-scale-set-runner-jitconfig-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409
- GET `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/acquirablejobs` (enterprise_runner_scale_sets.rb:265), op `:internal`, access `read_enterprise_self_hosted_runners`, statuses 204/404/409
- POST `/enterprises/:enterprise_id/actions/runners/scalesets/:runner_scale_set_id/acquirejobs` (enterprise_runner_scale_sets.rb:281), op `:internal`, access `write_enterprise_self_hosted_runners`, statuses 200/404/409

  Side effects in this group: none called directly in handler bodies.

### organization_runner_scale_sets.rb (11 missing)

- POST `/organizations/:organization_id/actions/runners/scalesets` (organization_runner_scale_sets.rb:11), op `actions/create-runner-scale-set-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/scalesets` (organization_runner_scale_sets.rb:42), op `actions/list-runner-scale-sets-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` (organization_runner_scale_sets.rb:72), op `actions/get-runner-scale-set-for-org`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- PATCH `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` (organization_runner_scale_sets.rb:99), op `actions/update-runner-scale-set-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- DELETE `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id` (organization_runner_scale_sets.rb:131), op `actions/delete-runner-scale-set-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- POST `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions` (organization_runner_scale_sets.rb:157), op `actions/create-runner-scale-set-session-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- PATCH `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` (organization_runner_scale_sets.rb:186), op `actions/refresh-runner-scale-set-session-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- DELETE `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` (organization_runner_scale_sets.rb:213), op `actions/delete-runner-scale-set-session-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- POST `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/generate-jitconfig` (organization_runner_scale_sets.rb:240), op `actions/generate-runner-scale-set-runner-jitconfig-for-org`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404
- GET `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/acquirablejobs` (organization_runner_scale_sets.rb:270), op `:internal`, access `read_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 204/404
- POST `/organizations/:organization_id/actions/runners/scalesets/:scale_set_id/acquirejobs` (organization_runner_scale_sets.rb:288), op `:internal`, access `write_org_self_hosted_runners_or_runners_and_runner_groups`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### repository_actions_permissions.rb (11 missing)

- PUT `/repositories/:repository_id/actions/permissions` (repository_actions_permissions.rb:61), op `actions/set-gitvault-actions-permissions-repository`, access `write_actions_settings_repo`, statuses 204/404/409
- GET `/repositories/:repository_id/actions/permissions/selected-actions` (repository_actions_permissions.rb:131), op `actions/get-allowed-actions-repository`, access `read_actions_settings_repo`, statuses 200/404
- PUT `/repositories/:repository_id/actions/permissions/selected-actions` (repository_actions_permissions.rb:156), op `actions/set-allowed-actions-repository`, access `write_actions_settings_repo`, statuses 204/404/409/422
- GET `/repositories/:repository_id/actions/permissions/access` (repository_actions_permissions.rb:206), op `actions/get-workflow-access-to-repository`, access `read_actions_settings_repo`, statuses 200/404/422
- PUT `/repositories/:repository_id/actions/permissions/access` (repository_actions_permissions.rb:239), op `actions/set-workflow-access-to-repository`, access `write_actions_settings_repo`, statuses 204/404/422
- GET `/repositories/:repository_id/actions/permissions/workflow` (repository_actions_permissions.rb:298), op `actions/get-gitvault-actions-default-workflow-permissions-repository`, access `read_actions_settings_repo`, statuses 200/404
- PUT `/repositories/:repository_id/actions/permissions/workflow` (repository_actions_permissions.rb:324), op `actions/set-gitvault-actions-default-workflow-permissions-repository`, access `write_actions_settings_repo`, statuses 204/404/409
- GET `/repositories/:repository_id/actions/permissions/fork-pr-contributor-approval` (repository_actions_permissions.rb:366), op `actions/get-fork-pr-contributor-approval-permissions-repository`, access `read_actions_settings_repo`, statuses 200/404/422
- PUT `/repositories/:repository_id/actions/permissions/fork-pr-contributor-approval` (repository_actions_permissions.rb:388), op `actions/set-fork-pr-contributor-approval-permissions-repository`, access `write_actions_settings_repo`, statuses 204/404/422
- GET `/repositories/:repository_id/actions/permissions/fork-pr-workflows-private-repos` (repository_actions_permissions.rb:419), op `actions/get-private-repo-fork-pr-workflows-settings-repository`, access `read_actions_settings_repo`, statuses 200/404/422
- PUT `/repositories/:repository_id/actions/permissions/fork-pr-workflows-private-repos` (repository_actions_permissions.rb:447), op `actions/set-private-repo-fork-pr-workflows-settings-repository`, access `write_actions_settings_repo`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `check_allow_specified_actions!`, `check_actions_allowed_by_owner!`, `check_can_update_specified_actions!`, `require_approval`, `require_approval_for_fork_pr_workflows`
  Flags/conditions: `multi_tenant_enterprise?`

### repository_runner_scale_sets.rb (11 missing)

- POST `/repositories/:repository_id/actions/runners/scalesets` (repository_runner_scale_sets.rb:11), op `actions/create-runner-scale-set-for-repo`, access `write_actions_runners_repo`, statuses 200/404
- GET `/repositories/:repository_id/actions/runners/scalesets` (repository_runner_scale_sets.rb:41), op `actions/list-runner-scale-sets-for-repo`, access `read_actions_runners_repo`, statuses 200/404
- GET `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` (repository_runner_scale_sets.rb:69), op `actions/get-runner-scale-set-for-repo`, access `read_actions_runners_repo`, statuses 200/404
- PATCH `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` (repository_runner_scale_sets.rb:97), op `actions/update-runner-scale-set-for-repo`, access `write_actions_runners_repo`, statuses 200/404
- DELETE `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id` (repository_runner_scale_sets.rb:130), op `actions/delete-runner-scale-set-for-repo`, access `write_actions_runners_repo`, statuses 204/404
- POST `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions` (repository_runner_scale_sets.rb:156), op `actions/create-runner-scale-set-session-for-repo`, access `write_actions_runners_repo`, statuses 200/404
- PATCH `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` (repository_runner_scale_sets.rb:185), op `actions/refresh-runner-scale-set-session-for-repo`, access `write_actions_runners_repo`, statuses 200/404
- DELETE `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/sessions/:session_id` (repository_runner_scale_sets.rb:212), op `actions/delete-runner-scale-set-session-for-repo`, access `write_actions_runners_repo`, statuses 204/404
- POST `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/generate-jitconfig` (repository_runner_scale_sets.rb:239), op `actions/generate-runner-scale-set-runner-jitconfig-for-repo`, access `write_actions_runners_repo`, statuses 200/404
- GET `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/acquirablejobs` (repository_runner_scale_sets.rb:269), op `:internal`, access `read_admin_actions`, statuses 204/404
- POST `/repositories/:repository_id/actions/runners/scalesets/:scale_set_id/acquirejobs` (repository_runner_scale_sets.rb:285), op `:internal`, access `write_admin_actions_repo`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### enterprise_hosted_runners.rb (10 missing)

- GET `/enterprises/:enterprise_id/actions/hosted-runners` (enterprise_hosted_runners.rb:12), op `actions/list-hosted-runners-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/limits` (enterprise_hosted_runners.rb:45), op `actions/get-hosted-runners-limits-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/machine-sizes` (enterprise_hosted_runners.rb:69), op `actions/get-hosted-runners-machine-specs-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/gitvault-owned` (enterprise_hosted_runners.rb:91), op `actions/get-hosted-runners-gitvault-owned-images-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/partner` (enterprise_hosted_runners.rb:108), op `actions/get-hosted-runners-partner-images-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/platforms` (enterprise_hosted_runners.rb:125), op `actions/get-hosted-runners-platforms-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` (enterprise_hosted_runners.rb:148), op `actions/get-hosted-runner-for-enterprise`, access `read_enterprise_self_hosted_runners`, statuses 200/404
- POST `/enterprises/:enterprise_id/actions/hosted-runners` (enterprise_hosted_runners.rb:182), op `actions/create-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/201/422/503
- PATCH `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` (enterprise_hosted_runners.rb:288), op `actions/update-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 200/404/422/503
- DELETE `/enterprises/:enterprise_id/actions/hosted-runners/:hosted_runner_id` (enterprise_hosted_runners.rb:429), op `actions/delete-hosted-runner-for-enterprise`, access `write_enterprise_self_hosted_runners`, statuses 202/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_larger_runners_and_launch_ready!`

### organization_hosted_runners.rb (10 missing)

- GET `/organizations/:organization_id/actions/hosted-runners` (organization_hosted_runners.rb:12), op `actions/list-hosted-runners-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/limits` (organization_hosted_runners.rb:47), op `actions/get-hosted-runners-limits-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/machine-sizes` (organization_hosted_runners.rb:72), op `actions/get-hosted-runners-machine-specs-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/images/gitvault-owned` (organization_hosted_runners.rb:95), op `actions/get-hosted-runners-gitvault-owned-images-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/images/partner` (organization_hosted_runners.rb:113), op `actions/get-hosted-runners-partner-images-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/platforms` (organization_hosted_runners.rb:131), op `actions/get-hosted-runners-platforms-for-org`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` (organization_hosted_runners.rb:155), op `actions/get-hosted-runner-for-org`, access `read_org_larger_runners`, statuses 200/404
- POST `/organizations/:organization_id/actions/hosted-runners` (organization_hosted_runners.rb:191), op `actions/create-hosted-runner-for-org`, access `write_org_larger_runners`, statuses 201/422/503
- PATCH `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` (organization_hosted_runners.rb:297), op `actions/update-hosted-runner-for-org`, access `write_org_larger_runners`, statuses 200/404/422/503
- DELETE `/organizations/:organization_id/actions/hosted-runners/:hosted_runner_id` (organization_hosted_runners.rb:438), op `actions/delete-hosted-runner-for-org`, access `write_org_larger_runners`, statuses 202/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `ensure_larger_runners_and_launch_ready!`

### actions_cache.rb (9 missing)

- GET `/repositories/:repository_id/actions/caches` (actions_cache.rb:10), op `actions/get-actions-cache-list`, access `read_actions`, statuses 200
- DELETE `/repositories/:repository_id/actions/caches` (actions_cache.rb:44), op `actions/delete-actions-cache-by-key`, access `write_actions`, statuses 200
- DELETE `/repositories/:repository_id/actions/caches/:cache_id` (actions_cache.rb:66), op `actions/delete-actions-cache-by-id`, access `write_actions`, statuses 204
- GET `/repositories/:repository_id/actions/cache/usage-policy` (actions_cache.rb:97), op `actions/get-actions-cache-usage-policy`, access `read_actions`, statuses 200/404
- PATCH `/repositories/:repository_id/actions/cache/usage-policy` (actions_cache.rb:113), op `actions/set-actions-cache-usage-policy`, access `write_admin_actions_repo`, statuses 204/400/404
- GET `/repositories/:repository_id/actions/cache/storage-limit` (actions_cache.rb:133), op `actions/get-actions-cache-storage-limit-for-repository`, access `read_actions_cache_settings`, `read_admin_actions`, statuses 200/402/404
- PUT `/repositories/:repository_id/actions/cache/storage-limit` (actions_cache.rb:163), op `actions/set-actions-cache-storage-limit-for-repository`, access `write_admin_actions_repo`, statuses 204/400/402/404
- GET `/repositories/:repository_id/actions/cache/retention-limit` (actions_cache.rb:185), op `actions/get-actions-cache-retention-limit-for-repository`, access `read_admin_actions`, statuses 200/402/404
- PUT `/repositories/:repository_id/actions/cache/retention-limit` (actions_cache.rb:204), op `actions/set-actions-cache-retention-limit-for-repository`, access `write_admin_actions_repo`, statuses 204/400/402/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `enterprise?`

### organization_actions_secrets.rb (9 missing)

- GET `/organizations/:organization_id/actions/secrets/public-key` (organization_actions_secrets.rb:16), op `actions/get-org-public-key`, access `read_actions_secrets_org`, statuses 404
- GET `/organizations/:organization_id/actions/secrets` (organization_actions_secrets.rb:42), op `actions/list-org-secrets`, access `read_actions_secrets_org`, statuses 200/404
- GET `/organizations/:organization_id/actions/secrets/:name` (organization_actions_secrets.rb:73), op `actions/get-org-secret`, access `read_actions_secrets_org`, statuses 200/404
- DELETE `/organizations/:organization_id/actions/secrets/:name` (organization_actions_secrets.rb:102), op `actions/delete-org-secret`, access `write_actions_secrets_org`, statuses 404
- PUT `/organizations/:organization_id/actions/secrets/:name` (organization_actions_secrets.rb:133), op `actions/create-or-update-org-secret`, access `write_actions_secrets_org`, statuses 404/422
- GET `/organizations/:organization_id/actions/secrets/:name/repositories` (organization_actions_secrets.rb:194), op `actions/list-selected-repos-for-org-secret`, access `read_actions_secrets_org`, statuses 200/404
- PUT `/organizations/:organization_id/actions/secrets/:name/repositories/:repository_id` (organization_actions_secrets.rb:230), op `actions/add-selected-repo-to-org-secret`, access `write_actions_secrets_org`, statuses 204/404/409/422
- DELETE `/organizations/:organization_id/actions/secrets/:name/repositories/:repository_id` (organization_actions_secrets.rb:291), op `actions/remove-selected-repo-from-org-secret`, access `write_actions_secrets_org`, statuses 204/404/409
- PUT `/organizations/:organization_id/actions/secrets/:name/repositories` (organization_actions_secrets.rb:349), op `actions/set-selected-repos-for-org-secret`, access `write_actions_secrets_org`, statuses 204/404/409

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `enterprise?`

### organization_actions_variables.rb (9 missing)

- GET `/organizations/:organization_id/actions/variables` (organization_actions_variables.rb:14), op `actions/list-org-variables`, access `read_actions_variables_org`, statuses 200/404
- GET `/organizations/:organization_id/actions/variables/:name` (organization_actions_variables.rb:45), op `actions/get-org-variable`, access `read_actions_variables_org`, statuses 200/404
- POST `/organizations/:organization_id/actions/variables` (organization_actions_variables.rb:72), op `actions/create-org-variable`, access `write_actions_variables_org`, statuses 201/404/422
- PATCH `/organizations/:organization_id/actions/variables/:name` (organization_actions_variables.rb:119), op `actions/update-org-variable`, access `write_actions_variables_org`, statuses 204/404/422
- DELETE `/organizations/:organization_id/actions/variables/:name` (organization_actions_variables.rb:186), op `actions/delete-org-variable`, access `write_actions_variables_org`, statuses 404
- GET `/organizations/:organization_id/actions/variables/:name/repositories` (organization_actions_variables.rb:214), op `actions/list-selected-repos-for-org-variable`, access `read_actions_variables_org`, statuses 200/404/409
- PUT `/organizations/:organization_id/actions/variables/:name/repositories` (organization_actions_variables.rb:251), op `actions/set-selected-repos-for-org-variable`, access `write_actions_variables_org`, statuses 204/404/409
- PUT `/organizations/:organization_id/actions/variables/:name/repositories/:repository_id` (organization_actions_variables.rb:303), op `actions/add-selected-repo-to-org-variable`, access `write_actions_variables_org`, statuses 204/404/409/422
- DELETE `/organizations/:organization_id/actions/variables/:name/repositories/:repository_id` (organization_actions_variables.rb:360), op `actions/remove-selected-repo-from-org-variable`, access `write_actions_variables_org`, statuses 204/404/409

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### organization_dependabot_secrets.rb (9 missing)

- GET `/organizations/:organization_id/dependabot/secrets/public-key` (organization_dependabot_secrets.rb:16), op `dependabot/get-org-public-key`, access `read_org_dependabot_secrets`
- GET `/organizations/:organization_id/dependabot/secrets` (organization_dependabot_secrets.rb:38), op `dependabot/list-org-secrets`, access `read_org_dependabot_secrets`, statuses 200
- GET `/organizations/:organization_id/dependabot/secrets/:name` (organization_dependabot_secrets.rb:65), op `dependabot/get-org-secret`, access `read_org_dependabot_secrets`, statuses 200/404
- DELETE `/organizations/:organization_id/dependabot/secrets/:name` (organization_dependabot_secrets.rb:90), op `dependabot/delete-org-secret`, access `write_org_dependabot_secrets`, statuses 404
- PUT `/organizations/:organization_id/dependabot/secrets/:name` (organization_dependabot_secrets.rb:117), op `dependabot/create-or-update-org-secret`, access `write_org_dependabot_secrets`, statuses 422
- GET `/organizations/:organization_id/dependabot/secrets/:name/repositories` (organization_dependabot_secrets.rb:174), op `dependabot/list-selected-repos-for-org-secret`, access `read_org_dependabot_secrets`, statuses 200/404
- PUT `/organizations/:organization_id/dependabot/secrets/:name/repositories/:repository_id` (organization_dependabot_secrets.rb:206), op `dependabot/add-selected-repo-to-org-secret`, access `write_org_dependabot_secrets`, statuses 204/404/409/422
- DELETE `/organizations/:organization_id/dependabot/secrets/:name/repositories/:repository_id` (organization_dependabot_secrets.rb:263), op `dependabot/remove-selected-repo-from-org-secret`, access `write_org_dependabot_secrets`, statuses 204/404/409
- PUT `/organizations/:organization_id/dependabot/secrets/:name/repositories` (organization_dependabot_secrets.rb:317), op `dependabot/set-selected-repos-for-org-secret`, access `write_org_dependabot_secrets`, statuses 204/404/409

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### enterprise_actions_data_stream_sinks.rb (8 missing)

- GET `/enterprises/:enterprise_id/actions/data-stream/sinks` (enterprise_actions_data_stream_sinks.rb:8), op `actions/list-data-stream-sinks-for-enterprise`, access `standard_authorization`, statuses 404
- GET `/enterprises/:enterprise_id/actions/data-stream/sinks/by-name/:name` (enterprise_actions_data_stream_sinks.rb:22), op `actions/get-data-stream-sink-by-name-for-enterprise`, access `standard_authorization`, statuses 404
- GET `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` (enterprise_actions_data_stream_sinks.rb:36), op `actions/get-data-stream-sink-for-enterprise`, access `standard_authorization`, statuses 404
- POST `/enterprises/:enterprise_id/actions/data-stream/sinks` (enterprise_actions_data_stream_sinks.rb:50), op `actions/create-data-stream-sink-for-enterprise`, access `standard_authorization`, statuses 404
- PATCH `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` (enterprise_actions_data_stream_sinks.rb:64), op `actions/update-data-stream-sink-for-enterprise`, access `standard_authorization`, statuses 404
- DELETE `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id` (enterprise_actions_data_stream_sinks.rb:78), op `actions/delete-data-stream-sink-for-enterprise`, access `standard_authorization`, statuses 404
- POST `/enterprises/:enterprise_id/actions/data-stream/sinks/test-connection` (enterprise_actions_data_stream_sinks.rb:92), op `actions/test-data-stream-sink-new-for-enterprise`, access `standard_authorization`, statuses 404
- POST `/enterprises/:enterprise_id/actions/data-stream/sinks/:sink_id/test-connection` (enterprise_actions_data_stream_sinks.rb:106), op `actions/test-data-stream-sink-for-enterprise`, access `standard_authorization`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `actions_data_stream_ux`

### organization_actions_data_stream_sinks.rb (8 missing)

- GET `/organizations/:organization_id/actions/data-stream/sinks` (organization_actions_data_stream_sinks.rb:8), op `actions/list-data-stream-sinks-for-org`, access `standard_authorization`, statuses 404
- GET `/organizations/:organization_id/actions/data-stream/sinks/by-name/:name` (organization_actions_data_stream_sinks.rb:24), op `actions/get-data-stream-sink-by-name-for-org`, access `standard_authorization`, statuses 404
- GET `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` (organization_actions_data_stream_sinks.rb:40), op `actions/get-data-stream-sink-for-org`, access `standard_authorization`, statuses 404
- POST `/organizations/:organization_id/actions/data-stream/sinks` (organization_actions_data_stream_sinks.rb:56), op `actions/create-data-stream-sink-for-org`, access `standard_authorization`, statuses 404
- PATCH `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` (organization_actions_data_stream_sinks.rb:72), op `actions/update-data-stream-sink-for-org`, access `standard_authorization`, statuses 404
- DELETE `/organizations/:organization_id/actions/data-stream/sinks/:sink_id` (organization_actions_data_stream_sinks.rb:88), op `actions/delete-data-stream-sink-for-org`, access `standard_authorization`, statuses 404
- POST `/organizations/:organization_id/actions/data-stream/sinks/test-connection` (organization_actions_data_stream_sinks.rb:104), op `actions/test-data-stream-sink-new-for-org`, access `standard_authorization`, statuses 404
- POST `/organizations/:organization_id/actions/data-stream/sinks/:sink_id/test-connection` (organization_actions_data_stream_sinks.rb:120), op `actions/test-data-stream-sink-for-org`, access `standard_authorization`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `actions_data_stream_ux`

### enterprise_actions_cache.rb (7 missing)

- GET `/enterprises/:enterprise_id/actions/cache/usage` (enterprise_actions_cache.rb:10), op `actions/get-actions-cache-usage-for-enterprise`, access `read_actions_cache_admin_enterprise`, statuses 200/404
- GET `/enterprises/:enterprise_id/actions/cache/usage-policy` (enterprise_actions_cache.rb:26), op `actions/get-actions-cache-usage-policy-for-enterprise`, access `read_actions_cache_admin_enterprise`, statuses 200/404
- PATCH `/enterprises/:enterprise_id/actions/cache/usage-policy` (enterprise_actions_cache.rb:42), op `actions/set-actions-cache-usage-policy-for-enterprise`, access `write_actions_cache_admin_enterprise`, statuses 204/400/404
- GET `/enterprises/:enterprise_id/actions/cache/storage-limit` (enterprise_actions_cache.rb:62), op `actions/get-actions-cache-storage-limit-for-enterprise`, access `read_actions_cache_admin_enterprise`, statuses 200/402/404
- PUT `/enterprises/:enterprise_id/actions/cache/storage-limit` (enterprise_actions_cache.rb:80), op `actions/set-actions-cache-storage-limit-for-enterprise`, access `write_actions_cache_admin_enterprise`, statuses 204/400/402/404
- GET `/enterprises/:enterprise_id/actions/cache/retention-limit` (enterprise_actions_cache.rb:101), op `actions/get-actions-cache-retention-limit-for-enterprise`, access `read_actions_cache_admin_enterprise`, statuses 200/402/404
- PUT `/enterprises/:enterprise_id/actions/cache/retention-limit` (enterprise_actions_cache.rb:119), op `actions/set-actions-cache-retention-limit-for-enterprise`, access `write_actions_cache_admin_enterprise`, statuses 204/400/402/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `enterprise?`, `actions_enabled?`

### enterprise_api_custom_images.rb (6 missing)

- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/custom` (enterprise_api_custom_images.rb:19), op `actions/list-custom-images-for-enterprise`, access `manage_enterprise_custom_images`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id` (enterprise_api_custom_images.rb:36), op `actions/get-custom-image-for-enterprise`, access `manage_enterprise_custom_images`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions` (enterprise_api_custom_images.rb:54), op `actions/list-custom-image-versions-for-enterprise`, access `manage_enterprise_custom_images`, statuses 200
- GET `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` (enterprise_api_custom_images.rb:81), op `actions/get-custom-image-version-for-enterprise`, access `manage_enterprise_custom_images`, statuses 200
- DELETE `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id` (enterprise_api_custom_images.rb:109), op `actions/delete-custom-image-from-enterprise`, access `manage_enterprise_custom_images`, statuses 204/422
- DELETE `/enterprises/:enterprise_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` (enterprise_api_custom_images.rb:143), op `actions/delete-custom-image-version-from-enterprise`, access `manage_enterprise_custom_images`, statuses 204/422

  Side effects in this group: instrument `delete_custom_image` (x1), instrument `delete_custom_image_version` (x1)
  Common guards: `forbid_message`, `check_image_version_pattern`
  Flags/conditions: `custom_images_audit_log_events`

### internal/actions_image_deployment.rb (6 missing)

- POST `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions` (internal/actions_image_deployment.rb:28), op `actions/create-curated-image-version-internal`, statuses 201/400
- GET `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version` (internal/actions_image_deployment.rb:57), op `actions/get-curated-image-version-internal`, statuses 400
- PATCH `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version` (internal/actions_image_deployment.rb:73), op `actions/update-curated-image-version-internal`, statuses 400
- GET `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id` (internal/actions_image_deployment.rb:95), op `actions/get-curated-image-internal`, statuses 400
- POST `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version/start-macos-provision` (internal/actions_image_deployment.rb:108), op `actions/start-macos-image-provision-internal`, statuses 202/400
- POST `/internal/actions/hosted-runners/images/gitvault-owned/:image_definition_id/versions/:version/rollback` (internal/actions_image_deployment.rb:126), op `actions/rollback-curated-image-to-version-internal`, statuses 202/400

  Side effects in this group: none called directly in handler bodies.

### organization_actions_cache.rb (6 missing)

- GET `/organizations/:organization_id/actions/cache/usage-by-repository` (organization_actions_cache.rb:8), op `actions/get-actions-cache-usage-by-repo-for-org`, access `read_org_actions_cache`, statuses 200
- GET `/organizations/:organization_id/actions/cache/usage` (organization_actions_cache.rb:23), op `actions/get-actions-cache-usage-for-org`, access `read_org_actions_cache`, statuses 200
- GET `/organizations/:organization_id/actions/cache/storage-limit` (organization_actions_cache.rb:38), op `actions/get-actions-cache-storage-limit-for-organization`, access `read_actions_settings_org`, statuses 200/402/404
- PUT `/organizations/:organization_id/actions/cache/storage-limit` (organization_actions_cache.rb:56), op `actions/set-actions-cache-storage-limit-for-organization`, access `write_actions_settings_org`, statuses 204/400/402/404
- GET `/organizations/:organization_id/actions/cache/retention-limit` (organization_actions_cache.rb:77), op `actions/get-actions-cache-retention-limit-for-organization`, access `read_actions_settings_org`, statuses 200/402/404
- PUT `/organizations/:organization_id/actions/cache/retention-limit` (organization_actions_cache.rb:95), op `actions/set-actions-cache-retention-limit-for-organization`, access `write_actions_settings_org`, statuses 204/400/402/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `enterprise?`

### organization_api_custom_images.rb (6 missing)

- GET `/organizations/:organization_id/actions/hosted-runners/images/custom` (organization_api_custom_images.rb:17), op `actions/list-custom-images-for-org`, access `read_org_custom_images`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id` (organization_api_custom_images.rb:34), op `actions/get-custom-image-for-org`, access `read_org_custom_images`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions` (organization_api_custom_images.rb:52), op `actions/list-custom-image-versions-for-org`, access `read_org_custom_images`, statuses 200
- GET `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` (organization_api_custom_images.rb:78), op `actions/get-custom-image-version-for-org`, access `read_org_custom_images`, statuses 200
- DELETE `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id` (organization_api_custom_images.rb:106), op `actions/delete-custom-image-from-org`, access `write_org_custom_images`, statuses 204/422
- DELETE `/organizations/:organization_id/actions/hosted-runners/images/custom/:image_definition_id/versions/:image_version` (organization_api_custom_images.rb:140), op `actions/delete-custom-image-version-from-org`, access `write_org_custom_images`, statuses 204/422

  Side effects in this group: instrument `delete_custom_image` (x1), instrument `delete_custom_image_version` (x1)
  Common guards: `forbid_message`, `check_image_version_pattern`
  Flags/conditions: `custom_images_audit_log_events`

### policies.rb (6 missing)

- POST `/repositories/:repository_id/releases/:release_id/assets/policies` (policies.rb:34), op `:internal`, access `edit_release`, statuses 201/404/422
- POST `/user-attachments/assets/policies` (policies.rb:91), op `:internal`, access `authenticated_user`, statuses 201/404/422
- POST `/migrations/:migration_id/archive/policies` (policies.rb:195), op `:internal`, access `write_migration`, statuses 201/404/422
- POST `/organizations/:organization_id/gei/archive/policies` (policies.rb:239), op `:internal`, statuses 201/403/404/422
- POST `/businesses/:slug/user-accounts-uploads/policies` (policies.rb:297), op `:internal`, statuses 201/404/422
- POST `/repositories/:repository_id/code-scanning/codeql/databases/:language/policies` (policies.rb:345), op `:internal`, access `write_codeql_database`, statuses 201/404/422

  Side effects in this group: metric `GitVault.dogstats.increment` (x1)
  Common guards: `forbid_message`, `check_authorization`, `ensure_read_access_and_code_scanning_enabled!`
  Flags/conditions: `storage_cluster_enabled?`, `enterprise?`

### dependabot_secrets.rb (5 missing)

- GET `/repositories/:repository_id/dependabot/secrets/public-key` (dependabot_secrets.rb:16), op `dependabot/get-repo-public-key`, access `read_dependabot_secrets`
- GET `/repositories/:repository_id/dependabot/secrets` (dependabot_secrets.rb:38), op `dependabot/list-repo-secrets`, access `read_dependabot_secrets`, statuses 200
- GET `/repositories/:repository_id/dependabot/secrets/:name` (dependabot_secrets.rb:65), op `dependabot/get-repo-secret`, access `read_dependabot_secrets`, statuses 200/404
- DELETE `/repositories/:repository_id/dependabot/secrets/:name` (dependabot_secrets.rb:90), op `dependabot/delete-repo-secret`, access `write_dependabot_secrets`, statuses 404
- PUT `/repositories/:repository_id/dependabot/secrets/:name` (dependabot_secrets.rb:117), op `dependabot/create-or-update-repo-secret`, access `write_dependabot_secrets`, statuses 422

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### enterprise_larger_github_runners.rb (5 missing)

- GET `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/:runner_id` (enterprise_larger_github_runners.rb:11), op `:internal`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` (enterprise_larger_github_runners.rb:36), op `:internal`, access `read_enterprise_self_hosted_runners`, statuses 200
- GET `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` (enterprise_larger_github_runners.rb:60), op `:internal`, access `read_enterprise_self_hosted_runners`, statuses 200
- POST `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` (enterprise_larger_github_runners.rb:86), op `:internal`, access `write_enterprise_self_hosted_runners`, statuses 201
- DELETE `/enterprises/:enterprise_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` (enterprise_larger_github_runners.rb:116), op `:internal`, access `write_enterprise_self_hosted_runners`, statuses 204/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_tenant_and_confirm_api_enabled!`

### organization_larger_github_runners.rb (5 missing)

- GET `/organizations/:organization_id/actions/gitvault-hosted-runners/:runner_id` (organization_larger_github_runners.rb:11), op `:internal`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` (organization_larger_github_runners.rb:36), op `:internal`, access `read_org_larger_runners`, statuses 200
- GET `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` (organization_larger_github_runners.rb:62), op `:internal`, access `read_org_larger_runners`, statuses 200
- POST `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions` (organization_larger_github_runners.rb:88), op `:internal`, access `write_org_larger_runners`, statuses 201
- DELETE `/organizations/:organization_id/actions/gitvault-hosted-runners/images/custom/:image_definition_id/versions/:image_version` (organization_larger_github_runners.rb:119), op `:internal`, access `write_org_larger_runners`, statuses 204/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `ensure_tenant_and_confirm_api_enabled!`

### jobs.rb (4 missing)

- GET `/repositories/:repository_id/actions/runs/:run_id/attempts/:attempt_number/jobs` (jobs.rb:38), op `actions/list-jobs-for-workflow-run-attempt`, access `read_actions`, statuses 200/404
- GET `/repositories/:repository_id/actions/jobs/:job_id/debugger` (jobs.rb:75), op `actions/get-job-debugger-for-workflow-run`, access `read_actions`, statuses 404
- GET `/repositories/:repository_id/actions/jobs/:job_id/logs` (jobs.rb:115), op `actions/download-job-logs-for-workflow-run`, access `read_actions_downloads`, statuses 404/410/500
- POST `/repositories/:repository_id/actions/jobs/:job_id/rerun` (jobs.rb:178), op `actions/re-run-job-for-workflow-run`, access `write_actions`, statuses 201/403/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_suite`, `check_run`

### workflow_runs.rb (4 missing)

- GET `/repositories/:repository_id/actions/required_workflows/:required_workflow_id/runs` (workflow_runs.rb:158), op `actions/list-required-workflow-runs`, access `read_actions`, statuses 200/400/404
- GET `/repositories/:repository_id/actions/runs/:run_id/attempts/:attempt_number` (workflow_runs.rb:258), op `actions/get-workflow-run-attempt`, access `read_actions`, statuses 200/404
- GET `/repositories/:repository_id/actions/runs/:run_id/timing` (workflow_runs.rb:640), op `actions/get-workflow-run-usage`, access `read_actions`, statuses 404
- GET `/repositories/:repository_id/actions/runs/:run_id/approvals` (workflow_runs.rb:672), op `actions/get-reviews-for-run`, access `read_actions`, statuses 200/404

  Side effects in this group: instrument `workflow_runs` (x1)
  Common guards: `check_suite`, `check_suite_id`, `check_suite_id_param_invalid?`, `check_runs`
  Flags/conditions: `enterprise?`

### concurrency_groups.rb (3 missing)

- GET `/repositories/:repository_id/actions/concurrency_groups` (concurrency_groups.rb:9), op `actions/list-concurrency-groups-for-repository`, access `read_actions`, statuses 200/422
- GET `/repositories/:repository_id/actions/concurrency_groups/:group_name` (concurrency_groups.rb:49), op `actions/get-concurrency-group-for-repository`, access `read_actions`, statuses 200/404/422
- GET `/repositories/:repository_id/actions/runs/:run_id/concurrency_groups` (concurrency_groups.rb:128), op `actions/list-concurrency-groups-for-workflow-run`, access `read_actions`, statuses 200

  Side effects in this group: metric `GitVault.dogstats.distribution` (x1)
  Common guards: `ensure_concurrency_queue_available!`, `ensure_non_conflicting_cursor_params!`

### enterprise_oidc_custom_property_inclusion_api.rb (3 missing)

- GET `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo` (enterprise_oidc_custom_property_inclusion_api.rb:7), op `oidc/list-oidc-custom-property-inclusions-for-enterprise`, access `read_enterprise_oidc_custom_property_inclusion`, statuses 200/400/404
- POST `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo` (enterprise_oidc_custom_property_inclusion_api.rb:23), op `oidc/create-oidc-custom-property-inclusion-for-enterprise`, access `write_enterprise_oidc_custom_property_inclusion`, statuses 201/400/404/422
- DELETE `/enterprises/:enterprise_id/actions/oidc/customization/properties/repo/:custom_property_name` (enterprise_oidc_custom_property_inclusion_api.rb:52), op `oidc/delete-oidc-custom-property-inclusion-for-enterprise`, access `write_enterprise_oidc_custom_property_inclusion`, statuses 204/400/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`
  Flags/conditions: `actions_oidc_custom_repo_properties`

### organization_oidc_custom_property_inclusion_api.rb (3 missing)

- GET `/organizations/:organization_id/actions/oidc/customization/properties/repo` (organization_oidc_custom_property_inclusion_api.rb:7), op `oidc/list-oidc-custom-property-inclusions-for-org`, access `read_org_oidc_custom_property_inclusion`, statuses 200/400/404
- POST `/organizations/:organization_id/actions/oidc/customization/properties/repo` (organization_oidc_custom_property_inclusion_api.rb:23), op `oidc/create-oidc-custom-property-inclusion-for-org`, access `write_org_oidc_custom_property_inclusion`, statuses 201/400/404/422
- DELETE `/organizations/:organization_id/actions/oidc/customization/properties/repo/:custom_property_name` (organization_oidc_custom_property_inclusion_api.rb:52), op `oidc/delete-oidc-custom-property-inclusion-for-org`, access `write_org_oidc_custom_property_inclusion`, statuses 204/400/404

  Side effects in this group: none called directly in handler bodies.

### repository_runners.rb (3 missing)

- POST `/repositories/:repository_id/actions/runners/generate-jitconfig` (repository_runners.rb:53), op `actions/generate-runner-jitconfig-for-repo`, access `write_actions_runners_repo`, statuses 201/403/404/409
- GET `/repositories/:repository_id/actions/runners/deprecations/:version` (repository_runners.rb:146), op `actions/get-runner-version-deprecation-for-repo`, access `read_actions_runners_repo`, statuses 200/404
- GET `/repositories/:repository_id/actions/runners/downloads` (repository_runners.rb:171), op `actions/list-runner-applications-for-repo`, access `read_actions_runners_repo`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`, `ensure_tenant!`
  Flags/conditions: `actions_runner_version_deprecation_api`

### actions_dynamic_workflows.rb (2 missing)

- POST `/repositories/:repository_id/actions/dynamic` (actions_dynamic_workflows.rb:8), op `actions/run-dynamic-workflow`, access `run_dynamic_workflow`, statuses 200/201/404/422
- GET `/repositories/:repository_id/actions/dynamic/:execution_id` (actions_dynamic_workflows.rb:71), op `:internal`, access `run_dynamic_workflow`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_suite`
  Flags/conditions: `actions_block_public_dynamic_workflows_api`

### actions_runner_registration.rb (2 missing)

- POST `/actions/runner-registration` (actions_runner_registration.rb:46), op `:internal`, access `register_actions_runner_org`, `register_actions_runner_business`, `write_actions_runners_repo`, statuses 200/404/422
- POST `/actions/runners/register` (actions_runner_registration.rb:166), op `:internal`, access `register_actions_runner_org`, `register_actions_runner_business`, `write_actions_runners_repo`, statuses 200/404/422

  Side effects in this group: metric `GitVault.dogstats.increment` (x1)
  Flags/conditions: `actions_enabled?`, `actions_runner_registration_version_requirement_evaluate`, `actions_runner_registration_version_requirement_enforce`, `actions_runner_registration_version_requirement_allowlist`, `actions_scalesets_use_shim_apis`, `single_tenant_enterprise?`

### organization_oidc_custom_sub_claim_template_api.rb (2 missing)

- GET `/organizations/:organization_id/actions/oidc/customization/sub` (organization_oidc_custom_sub_claim_template_api.rb:8), op `oidc/get-oidc-custom-sub-template-for-org`, access `read_org_oidc_sub_template`, statuses 200/400/404
- PUT `/organizations/:organization_id/actions/oidc/customization/sub` (organization_oidc_custom_sub_claim_template_api.rb:34), op `oidc/update-oidc-custom-sub-template-for-org`, access `write_org_oidc_sub_template`, statuses 201/400/422

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `actions_oidc_immutable_subject_claim`

### repository_actions_releases_migration.rb (2 missing)

- POST `/repositories/:repository_id/immutable-actions/migrate-semver-releases` (repository_actions_releases_migration.rb:6), op `repos/migrate-semver-releases`, access `migrate_semver_releases_to_immutable_actions`, statuses 202/403
- GET `/repositories/:repository_id/immutable-actions/migration-status` (repository_actions_releases_migration.rb:25), op `repos/migrate-semver-releases-status`, access `migrate_semver_releases_to_immutable_actions`, statuses 200/403

  Side effects in this group: job `MigrateSemverReleasesToImmutableActionsJob` (x1)
  Flags/conditions: `migrate_to_immutable_actions`

### repository_oidc_custom_sub_claim_template.rb (2 missing)

- GET `/repositories/:repository_id/actions/oidc/customization/sub` (repository_oidc_custom_sub_claim_template.rb:9), op `actions/get-custom-oidc-sub-claim-for-repo`, access `read_actions`, statuses 200/400
- PUT `/repositories/:repository_id/actions/oidc/customization/sub` (repository_oidc_custom_sub_claim_template.rb:50), op `actions/set-custom-oidc-sub-claim-for-repo`, access `write_actions`, statuses 201/400

  Side effects in this group: metric `GitVault.dogstats.distribution` (x1)
  Flags/conditions: `actions_oidc_immutable_subject_claim`

### actions_resolve.rb (1 missing)

- GET `/repositories/:repository_id/actions/resolve/:ref` (actions_resolve.rb:9), op `:internal`, access `resolve_actions`, statuses 404

  Side effects in this group: metric `GitVault.dogstats.increment` (x1)
  Common guards: `require_authentication!`
  Flags/conditions: `serve_immutable_actions_over_connect_gves`, `serve_immutable_actions_over_connect_proxima`, `multi_tenant_enterprise?`, `actions_enabled?`, `enterprise?`

### actions_secrets.rb (1 missing)

- GET `/repositories/:repository_id/actions/organization-secrets` (actions_secrets.rb:68), op `actions/list-repo-organization-secrets`, access `read_actions_secrets_repo`, statuses 200/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### actions_variables.rb (1 missing)

- GET `/repositories/:repository_id/actions/organization-variables` (actions_variables.rb:45), op `actions/list-repo-organization-variables`, access `read_actions_variables_repo`, statuses 200/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### actions_verified_owners.rb (1 missing)

- POST `/marketplace/actions/verified_owners` (actions_verified_owners.rb:11), op `:internal`, access `check_verified_owners`, statuses 200/404/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_verified_owners`
  Flags/conditions: `actions_marketplace_verified_owners_extra_telemetry`, `actions_enabled?`

### artifacts.rb (1 missing)

- GET `/repositories/:repository_id/actions/artifacts/:artifact_id/zip` (artifacts.rb:142), op `actions/download-artifact`, access `read_actions_downloads`, statuses 404/410/500

  Side effects in this group: metric `GitVault.dogstats.increment` (x1)
  Common guards: `forbid_message`, `check_suite`
  Flags/conditions: `enterprise?`

### enterprise_actions_oidc_custom_issuer_api.rb (1 missing)

- PUT `/enterprises/:enterprise_id/actions/oidc/customization/issuer` (enterprise_actions_oidc_custom_issuer_api.rb:6), op `actions/set-actions-oidc-custom-issuer-policy-for-enterprise`, access `write_enterprise_actions_oidc_custom_issuer`, statuses 204

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### enterprise_installation_actions_job_executions.rb (1 missing)

- POST `/enterprise-installation/usage-metrics/actions-job-executions` (enterprise_installation_actions_job_executions.rb:12), op `:internal`, access `enterprise_usage_metrics`, statuses 204/413/422

  Side effects in this group: instrument `gves_actions_job_execution.event` (x1), hydro event `gves_actions_job_execution.event` (x1)
  Common guards: `require_enterprise_installation!`, `check_suite_id`, `check_run_id`

### internal/actions.rb (1 missing)

- POST `/internal/actions/abuse-batch-info` (internal/actions.rb:19), op `:internal`, statuses 422/500

  Side effects in this group: none called directly in handler bodies.

### internal/actions_dynamic_workflows.rb (1 missing)

- POST `/internal/repositories/:repository_id/actions/dynamic` (internal/actions_dynamic_workflows.rb:31), op `actions/run-dynamic-workflow-internal`, access `run_dynamic_workflow`, statuses 200/201/403/422

  Side effects in this group: none called directly in handler bodies.

### internal/actions_job_summary.rb (1 missing)

- GET `/internal/repositories/:repository_id/actions/runs/:run_id/jobs/:job_id/summary` (internal/actions_job_summary.rb:33), op `actions/get-job-summary-internal`, access `read_actions`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.

### internal/immutable_actions.rb (1 missing)

- GET `/internal/immutable-actions/:action_owner/:action_name/download/:version_sha` (internal/immutable_actions.rb:19), op `:internal`, statuses 401/500

  Side effects in this group: none called directly in handler bodies.

### repository_actions_runners.rb (1 missing)

- POST `/repositories/:repository_id/actions-runners/registration` (repository_actions_runners.rb:30), op `:internal`, access `register_actions_runner_repo`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `actions_enabled?`

### repository_runner_groups.rb (1 missing)

- GET `/repositories/:repository_id/actions/runner-groups` (repository_runner_groups.rb:19), op `:internal`, access `read_actions_runners_repo`, statuses 200/403/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### workflows.rb (1 missing)

- GET `/repositories/:repository_id/actions/workflows/:workflow_id/timing` (workflows.rb:38), op `actions/get-workflow-usage`, access `read_actions`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

