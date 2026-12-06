# REST gap inventory: users-orgs-teams

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **279**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 55
- partial (unmounted): 1
- missing: 223

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `/orgs/{org}/announcement` | `/organizations/:organization_id/announcement` | announcement_banners.rb:56 | missing | - |
| PATCH | `/orgs/{org}/announcement` | `/organizations/:organization_id/announcement` | announcement_banners.rb:69 | missing | - |
| DELETE | `/orgs/{org}/announcement` | `/organizations/:organization_id/announcement` | announcement_banners.rb:82 | missing | - |
| GET | `/orgs/{org}/audit-log` | `/organizations/:organization_id/audit-log` | audit_log/organization.rb:8 | ported-unmounted | crates/api/gitvault-api-audit/src/lib.rs:103 |
| GET | `same` | `/schedule_reminders/organizations/:organization_id/teams/search` | github_chatops.rb:352 | missing | - |
| GET | `/repos/{owner}/{repo}/interaction-limits` | `/repositories/:repository_id/interaction-limits` | interaction_limits.rb:16 | missing | - |
| PUT | `/repos/{owner}/{repo}/interaction-limits` | `/repositories/:repository_id/interaction-limits` | interaction_limits.rb:31 | missing | - |
| DELETE | `/repos/{owner}/{repo}/interaction-limits` | `/repositories/:repository_id/interaction-limits` | interaction_limits.rb:70 | missing | - |
| GET | `/orgs/{org}/interaction-limits` | `/organizations/:organization_id/interaction-limits` | interaction_limits.rb:106 | missing | - |
| PUT | `/orgs/{org}/interaction-limits` | `/organizations/:organization_id/interaction-limits` | interaction_limits.rb:119 | missing | - |
| DELETE | `/orgs/{org}/interaction-limits` | `/organizations/:organization_id/interaction-limits` | interaction_limits.rb:149 | missing | - |
| GET | `/orgs/{org}/interaction-limits/pulls/creation-cap` | `/organizations/:organization_id/interaction-limits/pulls/creation-cap` | interaction_limits.rb:178 | missing | - |
| PATCH | `/orgs/{org}/interaction-limits/pulls/creation-cap` | `/organizations/:organization_id/interaction-limits/pulls/creation-cap` | interaction_limits.rb:192 | missing | - |
| GET | `same` | `/user/interaction-limits` | interaction_limits.rb:219 | missing | - |
| PUT | `same` | `/user/interaction-limits` | interaction_limits.rb:231 | missing | - |
| DELETE | `same` | `/user/interaction-limits` | interaction_limits.rb:262 | missing | - |
| GET | `/repos/{owner}/{repo}/interaction-limits/pulls/bypass-list` | `/repositories/:repository_id/interaction-limits/pulls/bypass-list` | interaction_limits.rb:290 | missing | - |
| PUT | `/repos/{owner}/{repo}/interaction-limits/pulls/bypass-list` | `/repositories/:repository_id/interaction-limits/pulls/bypass-list` | interaction_limits.rb:310 | missing | - |
| DELETE | `/repos/{owner}/{repo}/interaction-limits/pulls/bypass-list` | `/repositories/:repository_id/interaction-limits/pulls/bypass-list` | interaction_limits.rb:351 | missing | - |
| GET | `/repos/{owner}/{repo}/interaction-limits/pulls/creation-cap` | `/repositories/:repository_id/interaction-limits/pulls/creation-cap` | interaction_limits.rb:379 | missing | - |
| PATCH | `/repos/{owner}/{repo}/interaction-limits/pulls/creation-cap` | `/repositories/:repository_id/interaction-limits/pulls/creation-cap` | interaction_limits.rb:398 | missing | - |
| GET | `/internal/users/{username}/avatars` | `/internal/user/:user_id/avatars` | internal/avatars.rb:14 | missing | - |
| GET | `same` | `/internal/oauth-applications/:app_id/avatars` | internal/avatars.rb:20 | missing | - |
| GET | `same` | `/internal/integrations/:integration_id/avatars` | internal/avatars.rb:28 | missing | - |
| GET | `/internal/orgs/{org}/avatars` | `/internal/organizations/:org_id/avatars` | internal/avatars.rb:36 | missing | - |
| GET | `same` | `/internal/teams/:team_id/avatars` | internal/avatars.rb:42 | missing | - |
| GET | `same` | `/internal/businesses/:business_id/avatars` | internal/avatars.rb:49 | missing | - |
| GET | `same` | `/internal/user/avatars` | internal/avatars.rb:56 | missing | - |
| PATCH | `same` | `/internal/user-attachments/assets/:guid` | internal/user_attachments.rb:5 | missing | - |
| GET | `same` | `/internal/user-attachments/assets/:guid` | internal/user_attachments.rb:72 | missing | - |
| POST | `/orgs/{org}/migrations` | `/organizations/:organization_id/migrations` | migrations.rb:18 | missing | - |
| POST | `same` | `/user/migrations` | migrations.rb:60 | missing | - |
| GET | `/orgs/{org}/migrations` | `/organizations/:organization_id/migrations` | migrations.rb:99 | missing | - |
| GET | `same` | `/user/migrations` | migrations.rb:111 | missing | - |
| GET | `/orgs/{org}/migrations/:migration_id` | `/organizations/:organization_id/migrations/:migration_id` | migrations.rb:123 | missing | - |
| GET | `same` | `/user/migrations/:migration_id` | migrations.rb:134 | missing | - |
| GET | `/orgs/{org}/migrations/:migration_id/repositories` | `/organizations/:organization_id/migrations/:migration_id/repositories` | migrations.rb:145 | missing | - |
| GET | `same` | `/user/migrations/:migration_id/repositories` | migrations.rb:157 | missing | - |
| GET | `/orgs/{org}/migrations/:migration_id/archive` | `/organizations/:organization_id/migrations/:migration_id/archive` | migrations.rb:169 | missing | - |
| GET | `same` | `/user/migrations/:migration_id/archive` | migrations.rb:181 | missing | - |
| PATCH | `/orgs/{org}/migrations/:migration_id/archive` | `/organizations/:organization_id/migrations/:migration_id/archive` | migrations.rb:193 | missing | - |
| DELETE | `/orgs/{org}/migrations/:migration_id/archive` | `/organizations/:organization_id/migrations/:migration_id/archive` | migrations.rb:227 | missing | - |
| DELETE | `same` | `/user/migrations/:migration_id/archive` | migrations.rb:244 | missing | - |
| DELETE | `/orgs/{org}/migrations/:migration_id/repos/:repo/lock` | `/organizations/:organization_id/migrations/:migration_id/repos/:repo/lock` | migrations.rb:258 | missing | - |
| DELETE | `same` | `/user/migrations/:migration_id/repos/:repo/lock` | migrations.rb:281 | missing | - |
| PATCH | `/orgs/{org}/gei/archive/:guid` | `/organizations/:organization_id/gei/archive/:guid` | octoshift_migration_archives.rb:15 | missing | - |
| GET | `/orgs/{org}/insights/api/summary-stats/users/:user_id` | `/organizations/:organization_id/insights/api/summary-stats/users/:user_id` | organization_api_insights.rb:5 | missing | - |
| GET | `/orgs/{org}/insights/api/summary-stats/:actor_type/:actor_id` | `/organizations/:organization_id/insights/api/summary-stats/:actor_type/:actor_id` | organization_api_insights.rb:21 | missing | - |
| GET | `/orgs/{org}/insights/api/summary-stats` | `/organizations/:organization_id/insights/api/summary-stats` | organization_api_insights.rb:51 | missing | - |
| GET | `/orgs/{org}/insights/api/time-stats/users/:user_id` | `/organizations/:organization_id/insights/api/time-stats/users/:user_id` | organization_api_insights.rb:67 | missing | - |
| GET | `/orgs/{org}/insights/api/time-stats/:actor_type/:actor_id` | `/organizations/:organization_id/insights/api/time-stats/:actor_type/:actor_id` | organization_api_insights.rb:84 | missing | - |
| GET | `/orgs/{org}/insights/api/time-stats` | `/organizations/:organization_id/insights/api/time-stats` | organization_api_insights.rb:114 | missing | - |
| GET | `/orgs/{org}/insights/api/subject-stats` | `/organizations/:organization_id/insights/api/subject-stats` | organization_api_insights.rb:130 | missing | - |
| GET | `/orgs/{org}/insights/api/user-stats/:user_id` | `/organizations/:organization_id/insights/api/user-stats/:user_id` | organization_api_insights.rb:150 | missing | - |
| GET | `/orgs/{org}/insights/api/route-stats/:actor_type/:actor_id` | `/organizations/:organization_id/insights/api/route-stats/:actor_type/:actor_id` | organization_api_insights.rb:170 | missing | - |
| POST | `/orgs/{org}/artifacts/metadata/storage-record` | `/organizations/:organization_id/artifacts/metadata/storage-record` | organization_artifacts_metadata.rb:11 | missing | - |
| GET | `/orgs/{org}/artifacts/:subject_digest/metadata/storage-records` | `/organizations/:organization_id/artifacts/:subject_digest/metadata/storage-records` | organization_artifacts_metadata.rb:51 | missing | - |
| POST | `/orgs/{org}/artifacts/metadata/deployment-record` | `/organizations/:organization_id/artifacts/metadata/deployment-record` | organization_artifacts_metadata.rb:79 | missing | - |
| GET | `/orgs/{org}/artifacts/:subject_digest/metadata/deployment-records` | `/organizations/:organization_id/artifacts/:subject_digest/metadata/deployment-records` | organization_artifacts_metadata.rb:125 | missing | - |
| POST | `/orgs/{org}/artifacts/metadata/deployment-record/cluster/:cluster` | `/organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster` | organization_artifacts_metadata.rb:156 | missing | - |
| POST | `/orgs/{org}/artifacts/metadata/deployment-record/cluster/:cluster/jobs` | `/organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster/jobs` | organization_artifacts_metadata.rb:270 | missing | - |
| GET | `/orgs/{org}/artifacts/metadata/deployment-record/cluster/:cluster/jobs/:job_id` | `/organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster/jobs/:job_id` | organization_artifacts_metadata.rb:445 | missing | - |
| GET | `/orgs/{org}/organization-roles` | `/organizations/:organization_id/organization-roles` | organization_custom_org_roles.rb:7 | missing | - |
| GET | `/orgs/{org}/organization-roles/:role_id` | `/organizations/:organization_id/organization-roles/:role_id` | organization_custom_org_roles.rb:58 | missing | - |
| POST | `/orgs/{org}/organization-roles` | `/organizations/:organization_id/organization-roles` | organization_custom_org_roles.rb:96 | missing | - |
| PATCH | `/orgs/{org}/organization-roles/:role_id` | `/organizations/:organization_id/organization-roles/:role_id` | organization_custom_org_roles.rb:147 | missing | - |
| DELETE | `/orgs/{org}/organization-roles/:role_id` | `/organizations/:organization_id/organization-roles/:role_id` | organization_custom_org_roles.rb:226 | missing | - |
| GET | `/orgs/{org}/custom_roles` | `/organizations/:organization_id/custom_roles` | organization_custom_roles.rb:7 | missing | - |
| GET | `/orgs/{org}/custom-repository-roles` | `/organizations/:organization_id/custom-repository-roles` | organization_custom_roles.rb:26 | missing | - |
| GET | `/orgs/{org}/custom_roles/:role_id` | `/organizations/:organization_id/custom_roles/:role_id` | organization_custom_roles.rb:47 | missing | - |
| GET | `/orgs/{org}/custom-repository-roles/:role_id` | `/organizations/:organization_id/custom-repository-roles/:role_id` | organization_custom_roles.rb:65 | missing | - |
| POST | `/orgs/{org}/custom_roles` | `/organizations/:organization_id/custom_roles` | organization_custom_roles.rb:82 | missing | - |
| POST | `/orgs/{org}/custom-repository-roles` | `/organizations/:organization_id/custom-repository-roles` | organization_custom_roles.rb:100 | missing | - |
| DELETE | `/orgs/{org}/custom_roles/:role_id` | `/organizations/:organization_id/custom_roles/:role_id` | organization_custom_roles.rb:147 | missing | - |
| DELETE | `/orgs/{org}/custom-repository-roles/:role_id` | `/organizations/:organization_id/custom-repository-roles/:role_id` | organization_custom_roles.rb:166 | missing | - |
| PATCH | `/orgs/{org}/custom_roles/:role_id` | `/organizations/:organization_id/custom_roles/:role_id` | organization_custom_roles.rb:192 | missing | - |
| PATCH | `/orgs/{org}/custom-repository-roles/:role_id` | `/organizations/:organization_id/custom-repository-roles/:role_id` | organization_custom_roles.rb:211 | missing | - |
| GET | `/orgs/{org}/elm-exporter/secrets/public-key` | `/organizations/:organization_id/elm-exporter/secrets/public-key` | organization_elm_exporter_secrets.rb:15 | missing | - |
| GET | `/orgs/{org}/elm-exporter/secrets/:name` | `/organizations/:organization_id/elm-exporter/secrets/:name` | organization_elm_exporter_secrets.rb:49 | missing | - |
| PUT | `/orgs/{org}/elm-exporter/secrets/:name` | `/organizations/:organization_id/elm-exporter/secrets/:name` | organization_elm_exporter_secrets.rb:79 | missing | - |
| GET | `/orgs/{org}/external-groups` | `/organizations/:organization_id/external-groups` | organization_external_groups.rb:23 | missing | - |
| GET | `/orgs/{org}/external-group/:group_id` | `/organizations/:organization_id/external-group/:group_id` | organization_external_groups.rb:53 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/external-groups` | `/organizations/:org_id/team/:team_id/external-groups` | organization_external_groups.rb:83 | missing | - |
| PATCH | `/orgs/{org}/teams/{team_slug}/external-groups` | `/organizations/:org_id/team/:team_id/external-groups` | organization_external_groups.rb:119 | missing | - |
| DELETE | `/orgs/{org}/teams/{team_slug}/external-groups` | `/organizations/:org_id/team/:team_id/external-groups` | organization_external_groups.rb:156 | missing | - |
| GET | `/orgs/{org}/organization-fine-grained-permissions` | `/organizations/:organization_id/organization-fine-grained-permissions` | organization_fine_grained_org_permissions.rb:7 | missing | - |
| GET | `/orgs/{org}/fine_grained_permissions` | `/organizations/:organization_id/fine_grained_permissions` | organization_fine_grained_permissions.rb:7 | missing | - |
| GET | `/orgs/{org}/repository-fine-grained-permissions` | `/organizations/:organization_id/repository-fine-grained-permissions` | organization_fine_grained_permissions.rb:29 | missing | - |
| GET | `/orgs/{org}/settings/immutable-releases` | `/organizations/:organization_id/settings/immutable-releases` | organization_immutable_releases_settings.rb:8 | missing | - |
| PUT | `/orgs/{org}/settings/immutable-releases` | `/organizations/:organization_id/settings/immutable-releases` | organization_immutable_releases_settings.rb:31 | missing | - |
| GET | `/orgs/{org}/settings/immutable-releases/repositories` | `/organizations/:organization_id/settings/immutable-releases/repositories` | organization_immutable_releases_settings.rb:69 | missing | - |
| PUT | `/orgs/{org}/settings/immutable-releases/repositories` | `/organizations/:organization_id/settings/immutable-releases/repositories` | organization_immutable_releases_settings.rb:91 | missing | - |
| PUT | `/orgs/{org}/settings/immutable-releases/repositories/:repository_id` | `/organizations/:organization_id/settings/immutable-releases/repositories/:repository_id` | organization_immutable_releases_settings.rb:120 | missing | - |
| DELETE | `/orgs/{org}/settings/immutable-releases/repositories/:repository_id` | `/organizations/:organization_id/settings/immutable-releases/repositories/:repository_id` | organization_immutable_releases_settings.rb:143 | missing | - |
| GET | `/orgs/{org}/invitations` | `/organizations/:organization_id/invitations` | organization_invitations.rb:8 | missing | - |
| GET | `/orgs/{org}/failed_invitations` | `/organizations/:organization_id/failed_invitations` | organization_invitations.rb:58 | missing | - |
| POST | `/orgs/{org}/invitations` | `/organizations/:organization_id/invitations` | organization_invitations.rb:86 | missing | - |
| DELETE | `/orgs/{org}/invitations/:invitation_id` | `/organizations/:organization_id/invitations/:invitation_id` | organization_invitations.rb:184 | missing | - |
| GET | `/orgs/{org}/invitations/:invitation_id/teams` | `/organizations/:organization_id/invitations/:invitation_id/teams` | organization_invitations.rb:235 | missing | - |
| GET | `/orgs/{org}/members` | `/organizations/:organization_id/members` | organization_members.rb:10 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:107 |
| GET | `/orgs/{org}/public_members` | `/organizations/:organization_id/public_members` | organization_members.rb:54 | missing | - |
| GET | `/orgs/{org}/members/:username` | `/organizations/:organization_id/members/:username` | organization_members.rb:71 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:109 |
| GET | `/orgs/{org}/members/:username/permissions` | `/organizations/:organization_id/members/:username/permissions` | organization_members.rb:96 | missing | - |
| GET | `/orgs/{org}/public_members/:username` | `/organizations/:organization_id/public_members/:username` | organization_members.rb:125 | missing | - |
| PUT | `/orgs/{org}/public_members/:username` | `/organizations/:organization_id/public_members/:username` | organization_members.rb:146 | missing | - |
| DELETE | `/orgs/{org}/members/:username` | `/organizations/:organization_id/members/:username` | organization_members.rb:179 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:109 |
| DELETE | `/orgs/{org}/public_members/:username` | `/organizations/:organization_id/public_members/:username` | organization_members.rb:210 | missing | - |
| PUT | `/orgs/{org}/memberships/:username` | `/organizations/:organization_id/memberships/:username` | organization_members.rb:239 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:114 |
| GET | `/orgs/{org}/memberships/:username` | `/organizations/:organization_id/memberships/:username` | organization_members.rb:394 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:114 |
| DELETE | `/orgs/{org}/memberships/:username` | `/organizations/:organization_id/memberships/:username` | organization_members.rb:413 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:114 |
| GET | `/orgs/{org}/settings/network-configurations` | `/organizations/:organization_id/settings/network-configurations` | organization_network_configurations.rb:12 | missing | - |
| GET | `/orgs/{org}/settings/network-configurations/:network_configuration_id` | `/organizations/:organization_id/settings/network-configurations/:network_configuration_id` | organization_network_configurations.rb:45 | missing | - |
| POST | `/orgs/{org}/settings/network-configurations` | `/organizations/:organization_id/settings/network-configurations` | organization_network_configurations.rb:69 | missing | - |
| PATCH | `/orgs/{org}/settings/network-configurations/:network_configuration_id` | `/organizations/:organization_id/settings/network-configurations/:network_configuration_id` | organization_network_configurations.rb:161 | missing | - |
| DELETE | `/orgs/{org}/settings/network-configurations/:network_configuration_id` | `/organizations/:organization_id/settings/network-configurations/:network_configuration_id` | organization_network_configurations.rb:303 | missing | - |
| GET | `/orgs/{org}/settings/network-settings/:network_settings_id` | `/organizations/:organization_id/settings/network-settings/:network_settings_id` | organization_network_configurations.rb:342 | missing | - |
| GET | `/orgs/{org}/outside_collaborators` | `/organizations/:organization_id/outside_collaborators` | organization_outside_collaborators.rb:8 | missing | - |
| PUT | `/orgs/{org}/outside_collaborators/:username` | `/organizations/:organization_id/outside_collaborators/:username` | organization_outside_collaborators.rb:29 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:121 |
| DELETE | `/orgs/{org}/outside_collaborators/:username` | `/organizations/:organization_id/outside_collaborators/:username` | organization_outside_collaborators.rb:85 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:121 |
| GET | `/orgs/{org}/organization-roles/:role_id/users` | `/organizations/:organization_id/organization-roles/:role_id/users` | organization_role_assignment.rb:7 | missing | - |
| GET | `/orgs/{org}/organization-roles/:role_id/teams` | `/organizations/:organization_id/organization-roles/:role_id/teams` | organization_role_assignment.rb:24 | missing | - |
| PUT | `/orgs/{org}/organization-roles/users/:username/:role_id` | `/organizations/:organization_id/organization-roles/users/:username/:role_id` | organization_role_assignment.rb:45 | missing | - |
| PUT | `/orgs/{org}/organization-roles/team/:team_id/:role_id` | `/organizations/:organization_id/organization-roles/team/:team_id/:role_id` | organization_role_assignment.rb:72 | missing | - |
| DELETE | `/orgs/{org}/organization-roles/users/:username/:role_id` | `/organizations/:organization_id/organization-roles/users/:username/:role_id` | organization_role_assignment.rb:94 | missing | - |
| DELETE | `/orgs/{org}/organization-roles/team/:team_id/:role_id` | `/organizations/:organization_id/organization-roles/team/:team_id/:role_id` | organization_role_assignment.rb:118 | missing | - |
| DELETE | `/orgs/{org}/organization-roles/users/:username` | `/organizations/:organization_id/organization-roles/users/:username` | organization_role_assignment.rb:139 | missing | - |
| DELETE | `/orgs/{org}/organization-roles/team/:team_id` | `/organizations/:organization_id/organization-roles/team/:team_id` | organization_role_assignment.rb:161 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/repos` | `/organizations/:org_id/team/:team_id/repos` | organization_team_repositories.rb:21 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/repos/{owner}/{repo}` | `/organizations/:org_id/team/:team_id/repositories/:repository_id` | organization_team_repositories.rb:91 | partial (unmounted) | crates/api/gitvault-api-accounts/src/lib.rs:135 |
| PUT | `/orgs/{org}/teams/{team_slug}/repos/{owner}/{repo}` | `/organizations/:org_id/team/:team_id/repositories/:repository_id` | organization_team_repositories.rb:131 | missing | - |
| DELETE | `/orgs/{org}/teams/{team_slug}/repos/{owner}/{repo}` | `/organizations/:org_id/team/:team_id/repositories/:repository_id` | organization_team_repositories.rb:245 | missing | - |
| GET | `/orgs/{org}/team-sync/groups` | `/organizations/:organization_id/team-sync/groups` | organization_team_sync.rb:15 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/team-sync/group-mappings` | `/organizations/:org_id/team/:team_id/team-sync/group-mappings` | organization_team_sync.rb:67 | missing | - |
| PATCH | `/orgs/{org}/teams/{team_slug}/team-sync/group-mappings` | `/organizations/:org_id/team/:team_id/team-sync/group-mappings` | organization_team_sync.rb:94 | missing | - |
| PATCH | `/orgs/{org}/teams/{team_slug}/team-sync/group-mappings-state` | `/organizations/:org_id/team/:team_id/team-sync/group-mappings-state` | organization_team_sync.rb:127 | missing | - |
| GET | `/orgs/{org}/teams` | `/organizations/:organization_id/teams` | organization_teams.rb:28 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:126 |
| GET | `same` | `/user/teams` | organization_teams.rb:62 | missing | - |
| POST | `/orgs/{org}/teams` | `/organizations/:organization_id/teams` | organization_teams.rb:103 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:126 |
| GET | `/orgs/{org}/teams/{team_slug}` | `/organizations/:organization_id/team/:team_id` | organization_teams.rb:256 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:128 |
| PATCH | `/orgs/{org}/teams/{team_slug}` | `/organizations/:org_id/team/:team_id` | organization_teams.rb:273 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:128 |
| DELETE | `/orgs/{org}/teams/{team_slug}` | `/organizations/:org_id/team/:team_id` | organization_teams.rb:413 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:128 |
| GET | `/orgs/{org}/teams/{team_slug}/teams` | `/organizations/:org_id/team/:team_id/teams` | organization_teams.rb:469 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:133 |
| GET | `/orgs/{org}/teams/{team_slug}/permissions` | `/organizations/:organization_id/team/:team_id/permissions` | organization_teams.rb:496 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/members` | `/organizations/:org_id/team/:team_id/members` | organization_teams.rb:522 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/invitations` | `/organizations/:org_id/team/:team_id/invitations` | organization_teams.rb:558 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/members/:username` | `/organizations/:org_id/team/:team_id/members/:username` | organization_teams.rb:580 | missing | - |
| PUT | `/orgs/{org}/teams/{team_slug}/members/:username` | `/organizations/:org_id/team/:team_id/members/:username` | organization_teams.rb:599 | missing | - |
| DELETE | `/orgs/{org}/teams/{team_slug}/members/:username` | `/organizations/:org_id/team/:team_id/members/:username` | organization_teams.rb:637 | missing | - |
| PUT | `/orgs/{org}/teams/{team_slug}/memberships/:username` | `/organizations/:org_id/team/:team_id/memberships/:username` | organization_teams.rb:659 | missing | - |
| GET | `/orgs/{org}/teams/{team_slug}/memberships/:username` | `/organizations/:org_id/team/:team_id/memberships/:username` | organization_teams.rb:891 | missing | - |
| DELETE | `/orgs/{org}/teams/{team_slug}/memberships/:username` | `/organizations/:org_id/team/:team_id/memberships/:username` | organization_teams.rb:916 | missing | - |
| GET | `same` | `/user/orgs` | organizations.rb:11 | missing | - |
| GET | `same` | `/user/memberships/orgs` | organizations.rb:27 | missing | - |
| GET | `/user/memberships/orgs/{org}` | `/user/memberships/organizations/:organization_id` | organizations.rb:67 | missing | - |
| PATCH | `/user/memberships/orgs/{org}` | `/user/memberships/organizations/:organization_id` | organizations.rb:86 | missing | - |
| GET | `/users/{username}/orgs` | `/user/:user_id/orgs` | organizations.rb:164 | missing | - |
| GET | `/orgs/{org}` | `/organizations/:organization_id` | organizations.rb:182 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:105 |
| GET | `/orgs/{org}/installations` | `/organizations/:organization_id/installations` | organizations.rb:214 | missing | - |
| POST | `/orgs/{org}/:security_feature/:enablement` | `/organizations/:organization_id/:security_feature/:enablement` | organizations.rb:233 | missing | - |
| PATCH | `/orgs/{org}` | `/organizations/:organization_id` | organizations.rb:294 | missing | - |
| POST | `/orgs/{org}` | `/organizations/:organization_id` | organizations.rb:294 | missing | - |
| DELETE | `/orgs/{org}` | `/organizations/:organization_id` | organizations.rb:382 | missing | - |
| GET | `same` | `/organizations` | organizations.rb:449 | missing | - |
| GET | `/enterprises/{enterprise}/org-properties/schema` | `/enterprises/:enterprise_id/org-properties/schema` | organizations/custom_properties/enterprise_schema.rb:8 | missing | - |
| PATCH | `/enterprises/{enterprise}/org-properties/schema` | `/enterprises/:enterprise_id/org-properties/schema` | organizations/custom_properties/enterprise_schema.rb:20 | missing | - |
| GET | `/enterprises/{enterprise}/org-properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/org-properties/schema/:custom_property_name` | organizations/custom_properties/enterprise_schema.rb:46 | missing | - |
| PUT | `/enterprises/{enterprise}/org-properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/org-properties/schema/:custom_property_name` | organizations/custom_properties/enterprise_schema.rb:61 | missing | - |
| DELETE | `/enterprises/{enterprise}/org-properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/org-properties/schema/:custom_property_name` | organizations/custom_properties/enterprise_schema.rb:82 | missing | - |
| GET | `/enterprises/{enterprise}/org-properties/values` | `/enterprises/:enterprise_id/org-properties/values` | organizations/custom_properties/enterprise_values.rb:8 | missing | - |
| PATCH | `/enterprises/{enterprise}/org-properties/values` | `/enterprises/:enterprise_id/org-properties/values` | organizations/custom_properties/enterprise_values.rb:36 | missing | - |
| GET | `/orgs/{org}/org-properties/values` | `/organizations/:organization_id/org-properties/values` | organizations/custom_properties/organization_values.rb:8 | missing | - |
| PATCH | `/orgs/{org}/org-properties/values` | `/organizations/:organization_id/org-properties/values` | organizations/custom_properties/organization_values.rb:22 | missing | - |
| GET | `/users/{username}/projectsV2` | `/user/:user_id/projectsV2` | projects_v2.rb:10 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:139 |
| GET | `/orgs/{org}/projectsV2/:project_number/items/:item_id` | `/organizations/:organization_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:46 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| GET | `/users/{username}/projectsV2/:project_number/items/:item_id` | `/user/:user_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:98 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| GET | `/orgs/{org}/projectsV2` | `/organizations/:organization_id/projectsV2` | projects_v2.rb:149 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:139 |
| GET | `/users/{username}/projectsV2/:project_number` | `/user/:user_id/projectsV2/:project_number` | projects_v2.rb:191 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:140 |
| GET | `/orgs/{org}/projectsV2/:project_number` | `/organizations/:organization_id/projectsV2/:project_number` | projects_v2.rb:211 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:140 |
| GET | `/users/{username}/projectsV2/:project_number/fields/:field_id` | `/user/:user_id/projectsV2/:project_number/fields/:field_id` | projects_v2.rb:232 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:142 |
| GET | `/orgs/{org}/projectsV2/:project_number/fields/:field_id` | `/organizations/:organization_id/projectsV2/:project_number/fields/:field_id` | projects_v2.rb:250 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:142 |
| GET | `/users/{username}/projectsV2/:project_number/fields` | `/user/:user_id/projectsV2/:project_number/fields` | projects_v2.rb:269 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:141 |
| GET | `/orgs/{org}/projectsV2/:project_number/fields` | `/organizations/:organization_id/projectsV2/:project_number/fields` | projects_v2.rb:288 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:141 |
| DELETE | `/users/{username}/projectsV2/:project_number/items/:item_id` | `/user/:user_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:308 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| DELETE | `/orgs/{org}/projectsV2/:project_number/items/:item_id` | `/organizations/:organization_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:332 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| GET | `/users/{username}/projectsV2/:project_number/items` | `/user/:user_id/projectsV2/:project_number/items` | projects_v2.rb:358 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:143 |
| GET | `/orgs/{org}/projectsV2/:project_number/items` | `/organizations/:organization_id/projectsV2/:project_number/items` | projects_v2.rb:425 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:143 |
| GET | `/users/{username}/projectsV2/:project_number/views/:view_number/items` | `/user/:user_id/projectsV2/:project_number/views/:view_number/items` | projects_v2.rb:493 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:150 |
| GET | `/orgs/{org}/projectsV2/:project_number/views/:view_number/items` | `/organizations/:organization_id/projectsV2/:project_number/views/:view_number/items` | projects_v2.rb:562 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:150 |
| POST | `/users/{username}/projectsV2/:project_number/items` | `/user/:user_id/projectsV2/:project_number/items` | projects_v2.rb:632 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:143 |
| POST | `/orgs/{org}/projectsV2/:project_number/items` | `/organizations/:organization_id/projectsV2/:project_number/items` | projects_v2.rb:680 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:143 |
| POST | `/users/{username}/projectsV2/:project_number/drafts` | `/user/:user_id/projectsV2/:project_number/drafts` | projects_v2.rb:730 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:148 |
| POST | `/orgs/{org}/projectsV2/:project_number/drafts` | `/organizations/:organization_id/projectsV2/:project_number/drafts` | projects_v2.rb:768 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:148 |
| PATCH | `/users/{username}/projectsV2/:project_number/items/:item_id` | `/user/:user_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:808 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| PATCH | `/orgs/{org}/projectsV2/:project_number/items/:item_id` | `/organizations/:organization_id/projectsV2/:project_number/items/:item_id` | projects_v2.rb:890 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:144 |
| POST | `/users/{username}/projectsV2/:project_number/fields` | `/user/:user_id/projectsV2/:project_number/fields` | projects_v2.rb:974 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:141 |
| POST | `/orgs/{org}/projectsV2/:project_number/fields` | `/organizations/:organization_id/projectsV2/:project_number/fields` | projects_v2.rb:1005 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:141 |
| POST | `/users/{username}/projectsV2/:project_number/views` | `/user/:user_id/projectsV2/:project_number/views` | projects_v2.rb:1038 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:149 |
| POST | `/orgs/{org}/projectsV2/:project_number/views` | `/organizations/:organization_id/projectsV2/:project_number/views` | projects_v2.rb:1090 | ported-unmounted | crates/api/gitvault-api-projects/src/lib.rs:149 |
| GET | `/enterprises/{enterprise}/properties/schema` | `/enterprises/:enterprise_id/properties/schema` | repositories/custom_properties/enterprise_schema.rb:8 | missing | - |
| PATCH | `/enterprises/{enterprise}/properties/schema` | `/enterprises/:enterprise_id/properties/schema` | repositories/custom_properties/enterprise_schema.rb:19 | missing | - |
| GET | `/enterprises/{enterprise}/properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/properties/schema/:custom_property_name` | repositories/custom_properties/enterprise_schema.rb:42 | missing | - |
| PUT | `/enterprises/{enterprise}/properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/properties/schema/:custom_property_name` | repositories/custom_properties/enterprise_schema.rb:56 | missing | - |
| PUT | `/enterprises/{enterprise}/properties/schema/organizations/:org/:custom_property_name/promote` | `/enterprises/:enterprise_id/properties/schema/organizations/:org/:custom_property_name/promote` | repositories/custom_properties/enterprise_schema.rb:73 | missing | - |
| DELETE | `/enterprises/{enterprise}/properties/schema/:custom_property_name` | `/enterprises/:enterprise_id/properties/schema/:custom_property_name` | repositories/custom_properties/enterprise_schema.rb:99 | missing | - |
| GET | `/orgs/{org}/properties/schema` | `/organizations/:organization_id/properties/schema` | repositories/custom_properties/organization_schema.rb:9 | missing | - |
| GET | `/orgs/{org}/properties/schema/:custom_property_name` | `/organizations/:organization_id/properties/schema/:custom_property_name` | repositories/custom_properties/organization_schema.rb:22 | missing | - |
| PATCH | `/orgs/{org}/properties/schema` | `/organizations/:organization_id/properties/schema` | repositories/custom_properties/organization_schema.rb:40 | missing | - |
| PUT | `/orgs/{org}/properties/schema/:custom_property_name` | `/organizations/:organization_id/properties/schema/:custom_property_name` | repositories/custom_properties/organization_schema.rb:75 | missing | - |
| DELETE | `/orgs/{org}/properties/schema/:custom_property_name` | `/organizations/:organization_id/properties/schema/:custom_property_name` | repositories/custom_properties/organization_schema.rb:92 | missing | - |
| GET | `/orgs/{org}/properties/values` | `/organizations/:organization_id/properties/values` | repositories/custom_properties/organization_values.rb:9 | missing | - |
| PATCH | `/orgs/{org}/properties/values` | `/organizations/:organization_id/properties/values` | repositories/custom_properties/organization_values.rb:47 | missing | - |
| GET | `/repos/{owner}/{repo}/properties/values` | `/repositories/:repository_id/properties/values` | repositories/custom_properties/repository_values.rb:8 | missing | - |
| PATCH | `/repos/{owner}/{repo}/properties/values` | `/repositories/:repository_id/properties/values` | repositories/custom_properties/repository_values.rb:25 | missing | - |
| GET | `/orgs/{org}/properties/installations` | `/organizations/:organization_id/properties/installations` | repositories/external_properties/organization_installations.rb:8 | missing | - |
| POST | `/orgs/{org}/properties/installations` | `/organizations/:organization_id/properties/installations` | repositories/external_properties/organization_installations.rb:47 | missing | - |
| GET | `/orgs/{org}/properties/installations/schema` | `/organizations/:organization_id/properties/installations/schema` | repositories/external_properties/organization_schema.rb:9 | missing | - |
| PATCH | `/orgs/{org}/properties/installations/values` | `/organizations/:organization_id/properties/installations/values` | repositories/external_properties/organization_values.rb:9 | missing | - |
| PATCH | `/orgs/{org}/properties/installations/values/:property_name` | `/organizations/:organization_id/properties/installations/values/:property_name` | repositories/external_properties/organization_values.rb:50 | missing | - |
| DELETE | `/orgs/{org}/properties/installations/values/:property_name` | `/organizations/:organization_id/properties/installations/values/:property_name` | repositories/external_properties/organization_values.rb:94 | missing | - |
| GET | `/repos/{owner}/{repo}/invitations` | `/repositories/:repository_id/invitations` | repository_invitations.rb:8 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:177 |
| DELETE | `/repos/{owner}/{repo}/invitations/:invitation_id` | `/repositories/:repository_id/invitations/:invitation_id` | repository_invitations.rb:24 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:179 |
| PATCH | `/repos/{owner}/{repo}/invitations/:invitation_id` | `/repositories/:repository_id/invitations/:invitation_id` | repository_invitations.rb:44 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:179 |
| GET | `same` | `/user/repository_invitations` | repository_invitations.rb:64 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:186 |
| PATCH | `same` | `/user/repository_invitations/:invitation_id` | repository_invitations.rb:90 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:188 |
| DELETE | `same` | `/user/repository_invitations/:invitation_id` | repository_invitations.rb:125 | ported-unmounted | crates/api/gitvault-api-repo-admin/src/lib.rs:188 |
| GET | `same` | `/user/blocks` | user_blocking.rb:8 | missing | - |
| GET | `same` | `/user/blocks/:username` | user_blocking.rb:20 | missing | - |
| PUT | `same` | `/user/blocks/:username` | user_blocking.rb:37 | missing | - |
| DELETE | `same` | `/user/blocks/:username` | user_blocking.rb:62 | missing | - |
| GET | `/orgs/{org}/blocks` | `/organizations/:organization_id/blocks` | user_blocking.rb:79 | missing | - |
| GET | `/orgs/{org}/blocks/:username` | `/organizations/:organization_id/blocks/:username` | user_blocking.rb:92 | missing | - |
| PUT | `/orgs/{org}/blocks/:username` | `/organizations/:organization_id/blocks/:username` | user_blocking.rb:110 | missing | - |
| DELETE | `/orgs/{org}/blocks/:username` | `/organizations/:organization_id/blocks/:username` | user_blocking.rb:137 | missing | - |
| GET | `same` | `/user/emails` | user_emails.rb:8 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:98 |
| GET | `same` | `/user/public_emails` | user_emails.rb:27 | missing | - |
| POST | `same` | `/user/emails` | user_emails.rb:53 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:98 |
| DELETE | `same` | `/user/emails` | user_emails.rb:110 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:98 |
| PATCH | `same` | `/user/email/visibility` | user_emails.rb:158 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:103 |
| GET | `/users/{username}/followers` | `/user/:user_id/followers` | user_followers.rb:8 | missing | - |
| GET | `same` | `/user/followers` | user_followers.rb:23 | missing | - |
| GET | `/users/{username}/following` | `/user/:user_id/following` | user_followers.rb:38 | missing | - |
| GET | `same` | `/user/following` | user_followers.rb:49 | missing | - |
| GET | `same` | `/user/following/:username` | user_followers.rb:60 | missing | - |
| GET | `/users/{username}/following/:target_user` | `/user/:user_id/following/:target_user` | user_followers.rb:77 | missing | - |
| PUT | `same` | `/user/following/:username` | user_followers.rb:99 | missing | - |
| DELETE | `same` | `/user/following/:username` | user_followers.rb:138 | missing | - |
| GET | `same` | `/user/gpg_keys` | user_gpg_keys.rb:8 | missing | - |
| GET | `same` | `/user/gpg_keys/:gpg_key_id` | user_gpg_keys.rb:23 | missing | - |
| POST | `same` | `/user/gpg_keys` | user_gpg_keys.rb:38 | missing | - |
| DELETE | `same` | `/user/gpg_keys/:gpg_key_id` | user_gpg_keys.rb:70 | missing | - |
| GET | `/users/{username}/gpg_keys` | `/user/:user_id/gpg_keys` | user_gpg_keys.rb:98 | missing | - |
| GET | `/users/{username}/hovercard` | `/user/:user_id/hovercard` | user_hovercards.rb:21 | missing | - |
| GET | `same` | `/user/keys` | user_public_keys.rb:11 | missing | - |
| GET | `same` | `/user/keys/:key_id` | user_public_keys.rb:25 | missing | - |
| POST | `same` | `/user/keys` | user_public_keys.rb:40 | missing | - |
| DELETE | `same` | `/user/keys/:key_id` | user_public_keys.rb:87 | missing | - |
| GET | `/users/{username}/keys` | `/user/:user_id/keys` | user_public_keys.rb:113 | missing | - |
| GET | `same` | `/user/social_accounts` | user_social_accounts.rb:8 | missing | - |
| GET | `/users/{username}/social_accounts` | `/user/:user_id/social_accounts` | user_social_accounts.rb:22 | missing | - |
| POST | `same` | `/user/social_accounts` | user_social_accounts.rb:36 | missing | - |
| DELETE | `same` | `/user/social_accounts` | user_social_accounts.rb:66 | missing | - |
| GET | `same` | `/user/ssh_signing_keys` | user_ssh_signing_keys.rb:8 | missing | - |
| GET | `same` | `/user/ssh_signing_keys/:ssh_signing_key_id` | user_ssh_signing_keys.rb:21 | missing | - |
| POST | `same` | `/user/ssh_signing_keys` | user_ssh_signing_keys.rb:34 | missing | - |
| DELETE | `same` | `/user/ssh_signing_keys/:ssh_signing_key_id` | user_ssh_signing_keys.rb:57 | missing | - |
| GET | `/users/{username}/ssh_signing_keys` | `/user/:user_id/ssh_signing_keys` | user_ssh_signing_keys.rb:69 | missing | - |
| GET | `same` | `/user` | users.rb:19 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:94 |
| PATCH | `same` | `/user` | users.rb:53 | missing | - |
| POST | `same` | `/user` | users.rb:53 | missing | - |
| GET | `same` | `/user/marketplace_purchases` | users.rb:104 | missing | - |
| GET | `same` | `/user/marketplace_purchases/stubbed` | users.rb:136 | missing | - |
| GET | `same` | `/user/installations` | users.rb:151 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:188 |
| GET | `same` | `/user/sessions/active` | users.rb:191 | missing | - |
| GET | `same` | `/users` | users.rb:207 | missing | - |
| GET | `/users/{username}` | `/user/:user_id` | users.rb:230 | ported-unmounted | crates/api/gitvault-api-accounts/src/lib.rs:96 |
| PUT | `/users/{username}/site_admin` | `/user/:user_id/site_admin` | users.rb:263 | missing | - |
| DELETE | `/users/{username}/site_admin` | `/user/:user_id/site_admin` | users.rb:288 | missing | - |
| PUT | `/users/{username}/suspended` | `/user/:user_id/suspended` | users.rb:314 | missing | - |
| DELETE | `/users/{username}/suspended` | `/user/:user_id/suspended` | users.rb:365 | missing | - |

## Partial routes: what is missing

- **GET /organizations/:org_id/team/:team_id/repositories/:repository_id** (partial (unmounted)). Rust gap: the repository+json media variant (200 with body) is not ported; always 204 (crates/api/gitvault-api-accounts/src/teams.rs:391-393). Legacy handler: op `["teams/check-permissions-for-repo-in-org", "teams/check-permissions-for-repo-legacy"]`; access `get_team_repo`; looks up `find_team!`; statuses 200/204/404; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_repositories.rb:91-128`)

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### interaction_limits.rb (16 missing)

- **GET /repositories/:repository_id/interaction-limits**: op `interactions/get-restrictions-for-repo`; access `read_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:16-28`)
- **PUT /repositories/:repository_id/interaction-limits**: op `interactions/set-restrictions-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; validation `receive_with_schema`; statuses 200/409/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:31-67`)
- **DELETE /repositories/:repository_id/interaction-limits**: op `interactions/remove-restrictions-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; validation `receive_with_schema`; statuses 204/409/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:70-103`)
- **GET /organizations/:organization_id/interaction-limits**: op `interactions/get-restrictions-for-org`; access `read_organization_interaction_limits`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:106-116`)
- **PUT /organizations/:organization_id/interaction-limits**: op `interactions/set-restrictions-for-org`; access `set_organization_interaction_limits`; looks up `find_org!`; validation `receive_with_schema`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:119-146`)
- **DELETE /organizations/:organization_id/interaction-limits**: op `interactions/remove-restrictions-for-org`; access `set_organization_interaction_limits`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:149-175`)
- **GET /organizations/:organization_id/interaction-limits/pulls/creation-cap**: op `interactions/get-pull-request-creation-cap-for-org`; access `set_organization_interaction_limits`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:178-189`)
- **PATCH /organizations/:organization_id/interaction-limits/pulls/creation-cap**: op `interactions/update-pull-request-creation-cap-for-org`; access `set_organization_interaction_limits`; looks up `find_org!`; statuses 200/422; writes `config.set_pull_request_creation_cap(`; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:192-216`)
- **GET /user/interaction-limits**: op `interactions/get-restrictions-for-authenticated-user`; access `read_user_interaction_limits`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:219-228`)
- **PUT /user/interaction-limits**: op `interactions/set-restrictions-for-authenticated-user`; access `write_user_interaction_limits`; validation `receive_with_schema`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:231-259`)
- **DELETE /user/interaction-limits**: op `interactions/remove-restrictions-for-authenticated-user`; access `write_user_interaction_limits`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:262-287`)
- **GET /repositories/:repository_id/interaction-limits/pulls/bypass-list**: op `interactions/get-pull-request-bypass-list-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:290-307`)
- **PUT /repositories/:repository_id/interaction-limits/pulls/bypass-list**: op `interactions/set-pull-request-bypass-list-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 204/422; errors 422 "You can add a maximum of #{SIZE_LIMIT} users per request."; 422 "Could not find all specified users."; 422 "The bypass list can hold a maximum of #{max} users. "; writes `config.add_pull_request_creation_cap_bypass_users(users: users)`; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:310-348`)
- **DELETE /repositories/:repository_id/interaction-limits/pulls/bypass-list**: op `interactions/remove-pull-request-bypass-list-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 204/422; errors 422 "You can remove a maximum of #{SIZE_LIMIT} users per request."; 422 "Could not find all specified users."; writes `config.remove_pull_request_creation_cap_bypass_users(users: users)`; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:351-376`)
- **GET /repositories/:repository_id/interaction-limits/pulls/creation-cap**: op `interactions/get-pull-request-creation-cap-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:379-395`)
- **PATCH /repositories/:repository_id/interaction-limits/pulls/creation-cap**: op `interactions/update-pull-request-creation-cap-for-repo`; access `set_repository_interaction_limits`; looks up `find_repo!`; guards `ensure_public_repo!`; statuses 200/422; writes `config.set_pull_request_creation_cap(`; no instrumentation/webhook/job call in the handler body (`app/api/interaction_limits.rb:398-424`)

### migrations.rb (15 missing)

- **POST /organizations/:organization_id/migrations**: op `migrations/start-for-org`; access `migration_export`; looks up `find_org!`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:18-58`)
- **POST /user/migrations**: op `migrations/start-for-authenticated-user`; access `migration_export`; looks up `find_owner!`; validation `receive_with_schema`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:60-97`)
- **GET /organizations/:organization_id/migrations**: op `migrations/list-for-org`; access `migration_export`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:99-109`)
- **GET /user/migrations**: op `migrations/list-for-authenticated-user`; access `migration_export`; looks up `find_owner!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:111-121`)
- **GET /organizations/:organization_id/migrations/:migration_id**: op `migrations/get-status-for-org`; access `migration_export`; looks up `find_org!`, `find_migration!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:123-132`)
- **GET /user/migrations/:migration_id**: op `migrations/get-status-for-authenticated-user`; access `migration_export`; looks up `find_owner!`, `find_migration!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:134-143`)
- **GET /organizations/:organization_id/migrations/:migration_id/repositories**: op `migrations/list-repos-for-org`; access `migration_export`; looks up `find_org!`, `find_migration!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:145-155`)
- **GET /user/migrations/:migration_id/repositories**: op `migrations/list-repos-for-authenticated-user`; access `migration_export`; looks up `find_owner!`, `find_migration!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:157-167`)
- **GET /organizations/:organization_id/migrations/:migration_id/archive**: op `migrations/download-archive-for-org`; access `migration_export`; looks up `find_org!`, `find_migration!`, `find_migration_file!`; statuses 302; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:169-179`)
- **GET /user/migrations/:migration_id/archive**: op `migrations/get-archive-for-authenticated-user`; access `migration_export`; looks up `find_owner!`, `find_migration!`, `find_migration_file!`; statuses 302; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:181-191`)
- **PATCH /organizations/:organization_id/migrations/:migration_id/archive**: op `:internal`; access `write_migration`; looks up `find_org!`, `find_migration!`, `find_migration_file!`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:193-225`)
- **DELETE /organizations/:organization_id/migrations/:migration_id/archive**: op `migrations/delete-archive-for-org`; access `migration_export`; looks up `find_org!`, `find_migration!`, `find_migration_file!`; validation `receive_with_schema`; statuses 204; side effects job `MigrationDestroyFileJob` (`app/api/migrations.rb:227-242`)
- **DELETE /user/migrations/:migration_id/archive**: op `migrations/delete-archive-for-authenticated-user`; access `migration_export`; looks up `find_owner!`, `find_migration!`, `find_migration_file!`; validation `receive_with_schema`; statuses 204; side effects job `MigrationDestroyFileJob` (`app/api/migrations.rb:244-256`)
- **DELETE /organizations/:organization_id/migrations/:migration_id/repos/:repo/lock**: op `migrations/unlock-repo-for-org`; access `migration_export`; looks up `find_org!`, `find_migration!`; validation `receive_with_schema`; statuses 204/400; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:258-279`)
- **DELETE /user/migrations/:migration_id/repos/:repo/lock**: op `migrations/unlock-repo-for-authenticated-user`; access `migration_repo_unlock`; looks up `find_owner!`, `find_migration!`; validation `receive_with_schema`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/migrations.rb:281-296`)

### organizations.rb (11 missing)

- **GET /user/orgs**: op `orgs/list-for-authenticated-user`; access `list_current_user_accessible_orgs`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:11-24`)
- **GET /user/memberships/orgs**: op `orgs/list-memberships-for-authenticated-user`; access `get_current_user_org_membership`; statuses 200/422; errors 422 "If you pass a state to this endpoint, it must be either 'pending' or 'active'."; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:27-64`)
- **GET /user/memberships/organizations/:organization_id**: op `orgs/get-membership-for-authenticated-user`; access `get_current_user_org_membership`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:67-83`)
- **PATCH /user/memberships/organizations/:organization_id**: op `orgs/update-membership-for-authenticated-user`; access `update_current_user_org_membership`; looks up `find_org!`; validation `receive_with_schema`; statuses 403/404/422; errors 422 "You can only update an organization membership's state to 'active'."; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:86-161`)
- **GET /user/:user_id/orgs**: op `orgs/list-for-user`; access `public_site_information`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:164-179`)
- **GET /organizations/:organization_id/installations**: op `orgs/list-app-installations`; access `view_org_installations`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:214-231`)
- **POST /organizations/:organization_id/:security_feature/:enablement**: op `orgs/enable-or-disable-security-product-on-all-org-repos`; access `manage_org_security_products`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/404/422; side effects metric `GitVault.dogstats.increment` (`app/api/organizations.rb:233-291`)
- **POST /organizations/:organization_id**: op `orgs/update`; access `manage_org_security_products`, `update_org`; looks up `find_org!`; validation `receive_with_schema`; statuses 404/422; writes `attributes.update(attr(data, :name, { prefix: "display_" }))`; `attributes.update(T.unsafe(self).attr(data, *no_prefix_keys))`; `attributes.update(org_permission_extras_attributes(org, data))`; `attributes.update(attr(data, :billing_email, :description))`; side effects metric `GitVault.dogstats.increment` (`app/api/organizations.rb:294-379`)
- **PATCH /organizations/:organization_id**: op `orgs/update`; access `manage_org_security_products`, `update_org`; looks up `find_org!`; validation `receive_with_schema`; statuses 404/422; writes `attributes.update(attr(data, :name, { prefix: "display_" }))`; `attributes.update(T.unsafe(self).attr(data, *no_prefix_keys))`; `attributes.update(org_permission_extras_attributes(org, data))`; `attributes.update(attr(data, :billing_email, :description))`; side effects metric `GitVault.dogstats.increment` (`app/api/organizations.rb:294-379`)
- **DELETE /organizations/:organization_id**: op `orgs/delete`; looks up `find_org!`; statuses 202/403/404; errors 403 "#{org.safe_profile_name} cannot be deleted. It’s the owner of some trusted applications."; 403 "#{org.safe_profile_name} cannot be deleted."; no instrumentation/webhook/job call in the handler body (`app/api/organizations.rb:382-433`)
- **GET /organizations**: op `orgs/list`; access `public_site_information`; statuses 200; writes `@links.add_dump_pagination(orgs.last)`; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organizations.rb:449-475`)

### organization_custom_roles.rb (10 missing)

- **GET /organizations/:organization_id/custom_roles**: op `orgs/list-custom-roles`; access `read_org_custom_repo_roles`; looks up `find_org!`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:7-24`)
- **GET /organizations/:organization_id/custom-repository-roles**: op `orgs/list-custom-repo-roles`; access `read_org_custom_repo_roles`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:26-35`)
- **GET /organizations/:organization_id/custom_roles/:role_id**: op `orgs/get-custom-role`; access `read_org_custom_repo_roles`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:47-63`)
- **GET /organizations/:organization_id/custom-repository-roles/:role_id**: op `orgs/get-custom-repo-role`; access `read_org_custom_repo_roles`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:65-74`)
- **POST /organizations/:organization_id/custom_roles**: op `orgs/create-custom-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:82-98`)
- **POST /organizations/:organization_id/custom-repository-roles**: op `orgs/create-custom-repo-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:100-109`)
- **DELETE /organizations/:organization_id/custom_roles/:role_id**: op `orgs/delete-custom-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:147-164`)
- **DELETE /organizations/:organization_id/custom-repository-roles/:role_id**: op `orgs/delete-custom-repo-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:166-176`)
- **PATCH /organizations/:organization_id/custom_roles/:role_id**: op `orgs/update-custom-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:192-209`)
- **PATCH /organizations/:organization_id/custom-repository-roles/:role_id**: op `orgs/update-custom-repo-role`; access `modify_org_custom_repo_role`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_roles.rb:211-221`)

### organization_teams.rb (10 missing)

- **GET /user/teams**: op `teams/list-for-authenticated-user`; access `list_all_user_teams`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organization_teams.rb:62-100`)
- **GET /organizations/:organization_id/team/:team_id/permissions**: op `orgs/get-team-permissions`; access `get_team`; looks up `find_team!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:496-515`)
- **GET /organizations/:org_id/team/:team_id/members**: op `["teams/list-members-in-org", "teams/list-members-legacy"]`; access `get_team`; looks up `find_team!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:522-555`)
- **GET /organizations/:org_id/team/:team_id/invitations**: op `["teams/list-pending-invitations-in-org", "teams/list-pending-invitations-legacy"]`; access `list_team_invitations`; looks up `find_team!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organization_teams.rb:558-577`)
- **GET /organizations/:org_id/team/:team_id/members/:username**: op `teams/get-member-legacy`; access `get_team`; looks up `find_team!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:580-596`)
- **PUT /organizations/:org_id/team/:team_id/members/:username**: op `teams/add-member-legacy`; access `admin_team_membership`; looks up `find_team!`; guards `ensure_not_blocked!`; statuses 204/422; writes `team.add_member(user, adder: current_user)`; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_teams.rb:599-634`)
- **DELETE /organizations/:org_id/team/:team_id/members/:username**: op `teams/remove-member-legacy`; access `admin_team_membership`; looks up `find_team!`; statuses 204; writes `team.remove_member this_user`; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:637-652`)
- **PUT /organizations/:org_id/team/:team_id/memberships/:username**: access `admin_team_membership`; looks up `find_team!`; guards `ensure_not_blocked!`, `forbid_organization_invites`; validation `receive_with_schema`; statuses 422/451; writes `team.add_member(this_user, adder: current_user)`; `created.add_team(team, inviter: current_user, role: team_role)`; side effects metric `GitVault.dogstats.increment`; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_teams.rb:659-888`)
- **GET /organizations/:org_id/team/:team_id/memberships/:username**: op `["teams/get-membership-for-user-in-org", "teams/get-membership-for-user-legacy"]`; access `get_team_membership`; looks up `find_team!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:891-914`)
- **DELETE /organizations/:org_id/team/:team_id/memberships/:username**: op `["teams/remove-membership-for-user-in-org", "teams/remove-membership-for-user-legacy"]`; access `delete_team_membership`; looks up `find_team!`; validation `receive_with_schema`; statuses 204; writes `team.remove_member(user)`; `invitation.remove_team(team)`; no instrumentation/webhook/job call in the handler body (`app/api/organization_teams.rb:916-962`)

### users.rb (10 missing)

- **PATCH /user**: op `users/update-authenticated`; access `update_user_profile`; validation `receive_with_schema`; statuses 200/422; writes `attributes.update(attr(data, :name, { prefix: "display_" }))`; `if current_user.update(attributes)`; `err = errors.delete(:display_name)`; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:53-102`)
- **POST /user**: op `users/update-authenticated`; access `update_user_profile`; validation `receive_with_schema`; statuses 200/422; writes `attributes.update(attr(data, :name, { prefix: "display_" }))`; `if current_user.update(attributes)`; `err = errors.delete(:display_name)`; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:53-102`)
- **GET /user/marketplace_purchases**: op `apps/list-subscriptions-for-authenticated-user`; access `read_user`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:104-133`)
- **GET /user/marketplace_purchases/stubbed**: op `apps/list-subscriptions-for-authenticated-user-stubbed`; access `read_user`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:136-148`)
- **GET /user/sessions/active**: op `:internal`; access `read_user`; guards `check_authorization`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:191-205`)
- **GET /users**: op `users/list`; access `read_user_public`; guards `reject_emu_users`; statuses 200; writes `@links.add_dump_pagination(users.last)`; no instrumentation/webhook/job call in the handler body (`app/api/users.rb:207-227`)
- **PUT /user/:user_id/site_admin**: op `enterprise-admin/promote-user-to-be-site-administrator`; access `promote_dotcom_user`; looks up `find_user!`; statuses 204/403/404; errors 403 "Whoa there. You can't revoke your own admin privileges."; no instrumentation/webhook/job call in the handler body; flags/conditions `dotcom_request?` (`app/api/users.rb:263-285`)
- **DELETE /user/:user_id/site_admin**: op `enterprise-admin/demote-site-administrator`; access `demote_site_admin`; looks up `find_user!`; statuses 204/403/404; errors 403 "Whoa there. You can't revoke your own admin privileges."; no instrumentation/webhook/job call in the handler body; flags/conditions `dotcom_request?` (`app/api/users.rb:288-311`)
- **PUT /user/:user_id/suspended**: op `enterprise-admin/suspend-user`; access `suspend`; looks up `find_user!`; validation `receive_with_schema`; statuses 204/403/404/422; errors 403 "You can't suspend yourself. "; 422 "Organizations cannot be suspended."; 403 "Account suspension is managed by SCIM. "; 403 "Account suspension is managed by Active Directory. "; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/users.rb:314-362`)
- **DELETE /user/:user_id/suspended**: op `enterprise-admin/unsuspend-user`; access `unsuspend`; looks up `find_user!`; validation `receive_with_schema`; statuses 204/403/404; errors 403 "Account suspension is managed by SCIM. "; 403 "Account suspension is managed by Active Directory. "; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/users.rb:365-403`)

### organization_api_insights.rb (9 missing)

- **GET /organizations/:organization_id/insights/api/summary-stats/users/:user_id**: op `api-insights/get-summary-stats-by-user`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:5-19`)
- **GET /organizations/:organization_id/insights/api/summary-stats/:actor_type/:actor_id**: op `api-insights/get-summary-stats-by-actor`; access `view_org_api_insights`; looks up `find_org!`; statuses 200/422; errors 422 "Invalid actor type"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:21-49`)
- **GET /organizations/:organization_id/insights/api/summary-stats**: op `api-insights/get-summary-stats`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:51-65`)
- **GET /organizations/:organization_id/insights/api/time-stats/users/:user_id**: op `api-insights/get-time-stats-by-user`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:67-82`)
- **GET /organizations/:organization_id/insights/api/time-stats/:actor_type/:actor_id**: op `api-insights/get-time-stats-by-actor`; access `view_org_api_insights`; looks up `find_org!`; statuses 200/422; errors 422 "Invalid actor type"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:84-112`)
- **GET /organizations/:organization_id/insights/api/time-stats**: op `api-insights/get-time-stats`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:114-128`)
- **GET /organizations/:organization_id/insights/api/subject-stats**: op `api-insights/get-subject-stats`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:130-148`)
- **GET /organizations/:organization_id/insights/api/user-stats/:user_id**: op `api-insights/get-user-stats`; access `view_org_api_insights`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:150-168`)
- **GET /organizations/:organization_id/insights/api/route-stats/:actor_type/:actor_id**: op `api-insights/get-route-stats-by-actor`; access `view_org_api_insights`; looks up `find_org!`; statuses 200/422; errors 422 "Invalid actor type"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/organization_api_insights.rb:170-203`)

### organization_role_assignment.rb (8 missing)

- **GET /organizations/:organization_id/organization-roles/:role_id/users**: op `orgs/list-org-role-users`; access `read_org_role_assignments`; looks up `find_org!`, `find_org_role!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:7-22`)
- **GET /organizations/:organization_id/organization-roles/:role_id/teams**: op `orgs/list-org-role-teams`; access `read_org_role_assignments`; looks up `find_org!`, `find_org_role!`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organization_role_assignment.rb:24-43`)
- **PUT /organizations/:organization_id/organization-roles/users/:username/:role_id**: op `orgs/assign-user-to-org-role`; access `manage_org_role_assignments`; looks up `find_org!`, `find_org_role!`; statuses 204/422/500; errors 422 "Assignees must be users, not organizations."; 500 "Failed to grant role #{role.name} to user #{user.login_for_api}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:45-70`)
- **PUT /organizations/:organization_id/organization-roles/team/:team_id/:role_id**: op `orgs/assign-team-to-org-role`; access `manage_org_role_assignments`; looks up `find_org!`, `find_team!`, `find_org_role!`; statuses 204/404/500; errors 500 "Failed to grant role #{role.name} to user #{team}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:72-92`)
- **DELETE /organizations/:organization_id/organization-roles/users/:username/:role_id**: op `orgs/revoke-org-role-user`; access `manage_org_role_assignments`; looks up `find_org!`, `find_org_role!`; statuses 204/400/422; errors 422 "Only users are supported: #{user.login_for_api} is an organization."; 400 "Failed to revoke role #{role.name} from user: #{user.login_for_api}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:94-116`)
- **DELETE /organizations/:organization_id/organization-roles/team/:team_id/:role_id**: op `orgs/revoke-org-role-team`; access `manage_org_role_assignments`; looks up `find_org!`, `find_team!`, `find_org_role!`; statuses 204/400/404; errors 400 "Failed to revoke role #{role.name} from team: #{team}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:118-137`)
- **DELETE /organizations/:organization_id/organization-roles/users/:username**: op `orgs/revoke-all-org-roles-user`; access `manage_org_role_assignments`; looks up `find_org!`; statuses 204/400/422; errors 422 "Only users are supported: #{user.login_for_api} is an organization."; 400 "Failed to revoke all roles from user: #{user.login_for_api}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:139-159`)
- **DELETE /organizations/:organization_id/organization-roles/team/:team_id**: op `orgs/revoke-all-org-roles-team`; access `manage_org_role_assignments`; looks up `find_org!`, `find_team!`; statuses 204/400/404; errors 400 "Failed to revoke all roles from team: #{team}."; no instrumentation/webhook/job call in the handler body (`app/api/organization_role_assignment.rb:161-178`)

### user_blocking.rb (8 missing)

- **GET /user/blocks**: op `users/list-blocked-by-authenticated-user`; access `read_blocks`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:8-17`)
- **GET /user/blocks/:username**: op `users/check-blocked`; access `read_blocks`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:20-34`)
- **PUT /user/blocks/:username**: op `users/block`; access `block`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:37-59`)
- **DELETE /user/blocks/:username**: op `users/unblock`; access `unblock`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:62-76`)
- **GET /organizations/:organization_id/blocks**: op `orgs/list-blocked-users`; access `read_org_blocks`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:79-89`)
- **GET /organizations/:organization_id/blocks/:username**: op `orgs/check-blocked-user`; access `read_org_blocks`; looks up `find_org!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:92-107`)
- **PUT /organizations/:organization_id/blocks/:username**: op `orgs/block-user`; access `manage_org_blocks`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:110-134`)
- **DELETE /organizations/:organization_id/blocks/:username**: op `orgs/unblock-user`; access `manage_org_blocks`; looks up `find_org!`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/user_blocking.rb:137-150`)

### user_followers.rb (8 missing)

- **GET /user/:user_id/followers**: op `users/list-followers-for-user`; access `read_user_public`; looks up `find_user!`; statuses 200; writes `pagination_opts = pagination.update(total_entries: user.followers_count_for_viewer(current_user))`; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:8-20`)
- **GET /user/followers**: op `users/list-followers-for-authenticated-user`; access `read_user_followers`; statuses 200; writes `pagination_opts = pagination.update(total_entries: current_user.followers_count_for_viewer(current_user))`; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:23-35`)
- **GET /user/:user_id/following**: op `users/list-following-for-user`; access `read_user_public`; looks up `find_user!`; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:38-46`)
- **GET /user/following**: op `users/list-followed-by-authenticated-user`; access `read_user_following`; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:49-57`)
- **GET /user/following/:username**: op `users/check-person-is-followed-by-authenticated`; access `read_user_following`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:60-74`)
- **GET /user/:user_id/following/:target_user**: op `users/check-following-for-user`; access `read_user_public`; looks up `find_user!`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:77-96`)
- **PUT /user/following/:username**: op `users/follow`; access `follow`; validation `receive_with_schema`; statuses 204/422/429; errors 429 "You can't perform that action at this time"; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:99-135`)
- **DELETE /user/following/:username**: op `users/unfollow`; access `unfollow`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/user_followers.rb:138-150`)

### internal/avatars.rb (7 missing)

- **GET /internal/user/:user_id/avatars**: op `:internal`; looks up `find_user!`; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:14-17`)
- **GET /internal/oauth-applications/:app_id/avatars**: op `:internal`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:20-25`)
- **GET /internal/integrations/:integration_id/avatars**: op `:internal`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:28-33`)
- **GET /internal/organizations/:org_id/avatars**: op `:internal`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:36-39`)
- **GET /internal/teams/:team_id/avatars**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:42-46`)
- **GET /internal/businesses/:business_id/avatars**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:49-53`)
- **GET /internal/user/avatars**: op `:internal`; no instrumentation/webhook/job call in the handler body (`app/api/internal/avatars.rb:56-62`)

### organization_artifacts_metadata.rb (7 missing)

- **POST /organizations/:organization_id/artifacts/metadata/storage-record**: op `orgs/create-artifact-storage-record`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 200; writes `span.add_event("creating storage records by org and subject digest", attributes: { "gh.repo.attestation.subjec`; no instrumentation/webhook/job call in the handler body (`app/api/organization_artifacts_metadata.rb:11-48`)
- **GET /organizations/:organization_id/artifacts/:subject_digest/metadata/storage-records**: op `orgs/list-artifact-storage-records`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 200; writes `span.add_event("fetching storage records by org and subject digest", attributes: { "gh.repo.attestation.subjec`; no instrumentation/webhook/job call in the handler body (`app/api/organization_artifacts_metadata.rb:51-77`)
- **POST /organizations/:organization_id/artifacts/metadata/deployment-record**: op `orgs/create-artifact-deployment-record`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 200/400; writes `span.add_event("creating deployment record by org and subject digest", attributes: { "gh.repo.attestation.subj`; no instrumentation/webhook/job call in the handler body (`app/api/organization_artifacts_metadata.rb:79-123`)
- **GET /organizations/:organization_id/artifacts/:subject_digest/metadata/deployment-records**: op `orgs/list-artifact-deployment-records`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 200; writes `span.add_event("fetching deployment records by org and subject digest", attributes: { "gh.repo.attestation.sub`; no instrumentation/webhook/job call in the handler body (`app/api/organization_artifacts_metadata.rb:125-154`)
- **POST /organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster**: op `orgs/set-cluster-deployment-records`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 400/422; errors 422 "Invalid request.\n\ncluster must be no longer than 128 characters"; writes `span.add_event("set deployment records by org and cluster", attributes: common_log_fields("gh.org.id" => org.i`; side effects job `SetArtifactProvenanceAttestationJob`, job `HydroDeploymentRecordStatusChangeJob` (`app/api/organization_artifacts_metadata.rb:156-267`)
- **POST /organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster/jobs**: op `orgs/create-cluster-deployment-records-job`; access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 202/400/403/409/422/500; errors 422 "Invalid request.\n\ncluster must be no longer than 128 characters"; 422 "Invalid request.\n\nlogical_environment must be no longer than 128 characters"; 422 "Invalid request.\n\nphysical_environment must be no longer than 128 characters"; 403 "no repositories authorized"; writes `span.add_event("created cluster deployment records job", attributes: common_log_fields(`; side effects job `SetClusterDeploymentRecordsJob` (`app/api/organization_artifacts_metadata.rb:270-442`)
- **GET /organizations/:organization_id/artifacts/metadata/deployment-record/cluster/:cluster/jobs/:job_id**: access `authenticated_user`; looks up `find_org!`; guards `reject_on_gves!`; statuses 404; errors 404 "Not Found"; no instrumentation/webhook/job call in the handler body (`app/api/organization_artifacts_metadata.rb:445-478`)

### organization_immutable_releases_settings.rb (6 missing)

- **GET /organizations/:organization_id/settings/immutable-releases**: op `orgs/get-immutable-releases-settings`; access `view_org_settings`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:8-28`)
- **PUT /organizations/:organization_id/settings/immutable-releases**: op `orgs/set-immutable-releases-settings`; access `update_org`; looks up `find_org!`; statuses 204/422; writes `config.set_immutable_releases_policy(enforced_repositories, actor: current_user)`; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:31-66`)
- **GET /organizations/:organization_id/settings/immutable-releases/repositories**: op `orgs/get-immutable-releases-settings-repositories`; access `view_org_settings`; looks up `find_org!`; guards `check_policy_selected!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:69-89`)
- **PUT /organizations/:organization_id/settings/immutable-releases/repositories**: op `orgs/set-immutable-releases-settings-repositories`; access `write_org_immutable_releases_settings`; looks up `find_org!`; guards `check_policy_selected!`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:91-117`)
- **PUT /organizations/:organization_id/settings/immutable-releases/repositories/:repository_id**: op `orgs/enable-selected-repository-immutable-releases-organization`; access `write_org_immutable_releases_settings`; looks up `find_org!`, `find_and_check_repo!`; guards `check_policy_selected!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:120-140`)
- **DELETE /organizations/:organization_id/settings/immutable-releases/repositories/:repository_id**: op `orgs/disable-selected-repository-immutable-releases-organization`; access `write_org_immutable_releases_settings`; looks up `find_org!`, `find_and_check_repo!`; guards `check_policy_selected!`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/organization_immutable_releases_settings.rb:143-163`)

### organization_network_configurations.rb (6 missing)

- **GET /organizations/:organization_id/settings/network-configurations**: op `hosted-compute/list-network-configurations-for-org`; access `read_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_network_configurations.rb:12-42`)
- **GET /organizations/:organization_id/settings/network-configurations/:network_configuration_id**: op `hosted-compute/get-network-configuration-for-org`; access `read_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_network_configurations.rb:45-66`)
- **POST /organizations/:organization_id/settings/network-configurations**: op `hosted-compute/create-network-configuration-for-org`; access `write_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; no instrumentation/webhook/job call in the handler body (`app/api/organization_network_configurations.rb:69-88`)
- **PATCH /organizations/:organization_id/settings/network-configurations/:network_configuration_id**: op `hosted-compute/update-network-configuration-for-org`; access `write_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; no instrumentation/webhook/job call in the handler body (`app/api/organization_network_configurations.rb:161-180`)
- **DELETE /organizations/:organization_id/settings/network-configurations/:network_configuration_id**: op `hosted-compute/delete-network-configuration-from-org`; access `write_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; statuses 204/422; errors 422 "Network settings with ID #{ns.id} does not exist."; side effects instrument `delete` (`app/api/organization_network_configurations.rb:303-339`)
- **GET /organizations/:organization_id/settings/network-settings/:network_settings_id**: op `hosted-compute/get-network-settings-for-org`; access `read_org_network_configurations`; looks up `find_org!`; guards `forbid_message`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_network_configurations.rb:342-359`)

### repositories/custom_properties/enterprise_schema.rb (6 missing)

- **GET /enterprises/:enterprise_id/properties/schema**: op `enterprise-admin/custom-properties-for-repos-get-enterprise-definitions`; access `read_enterprise_custom_properties`; looks up `find_enterprise!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:8-17`)
- **PATCH /enterprises/:enterprise_id/properties/schema**: op `enterprise-admin/custom-properties-for-repos-create-or-update-enterprise-definitions`; access `manage_enterprise_custom_properties_definitions`; looks up `find_enterprise!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:19-40`)
- **GET /enterprises/:enterprise_id/properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-repos-get-enterprise-definition`; access `read_enterprise_custom_properties`; looks up `find_enterprise!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:42-54`)
- **PUT /enterprises/:enterprise_id/properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-repos-create-or-update-enterprise-definition`; access `manage_enterprise_custom_properties_definitions`; looks up `find_enterprise!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:56-71`)
- **PUT /enterprises/:enterprise_id/properties/schema/organizations/:org/:custom_property_name/promote**: op `enterprise-admin/custom-properties-for-repos-promote-definition-to-enterprise`; access `manage_enterprise_custom_properties_definitions`; looks up `find_enterprise!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:73-97`)
- **DELETE /enterprises/:enterprise_id/properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-repos-delete-enterprise-definition`; access `manage_enterprise_custom_properties_definitions`; looks up `find_enterprise!`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/enterprise_schema.rb:99-114`)

### organization_custom_org_roles.rb (5 missing)

- **GET /organizations/:organization_id/organization-roles**: op `orgs/list-org-roles`; access `standard_authorization`, `read_org_custom_org_role`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_org_roles.rb:7-56`)
- **GET /organizations/:organization_id/organization-roles/:role_id**: op `orgs/get-org-role`; access `standard_authorization`, `read_org_custom_org_role`; looks up `find_org!`, `find_org_role!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_org_roles.rb:58-94`)
- **POST /organizations/:organization_id/organization-roles**: op `orgs/create-custom-organization-role`; access `modify_org_custom_org_role`; looks up `find_org!`; statuses 201/422; errors 422 "The base_role field must be one of: #{OrganizationRole::VALID_BASE_ROLES.join("; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_org_roles.rb:96-145`)
- **PATCH /organizations/:organization_id/organization-roles/:role_id**: op `orgs/patch-custom-organization-role`; access `modify_org_custom_org_role`; looks up `find_org!`, `find_custom_org_role!`; statuses 200/404/422/500; errors 422 "The base_role field must be one of: #{OrganizationRole::VALID_BASE_ROLES.join("; 500 "Role not updated."; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_org_roles.rb:147-224`)
- **DELETE /organizations/:organization_id/organization-roles/:role_id**: op `orgs/delete-custom-organization-role`; access `modify_org_custom_org_role`; looks up `find_org!`, `find_custom_org_role!`; statuses 204/404/500; errors 500 "Role not deleted."; no instrumentation/webhook/job call in the handler body (`app/api/organization_custom_org_roles.rb:226-247`)

### organization_external_groups.rb (5 missing)

- **GET /organizations/:organization_id/external-groups**: op `teams/list-external-idp-groups-for-org`; access `admin_team`; looks up `find_org!`; statuses 400; no instrumentation/webhook/job call in the handler body (`app/api/organization_external_groups.rb:23-40`)
- **GET /organizations/:organization_id/external-group/:group_id**: op `teams/external-idp-group-info-for-org`; access `admin_team`; looks up `find_org!`; statuses 200/400/404; writes `members_count = serialized_group.delete(:members_count)`; no instrumentation/webhook/job call in the handler body (`app/api/organization_external_groups.rb:53-78`)
- **GET /organizations/:org_id/team/:team_id/external-groups**: op `teams/list-linked-external-idp-groups-to-team-for-org`; access `admin_team`; looks up `find_team!`; statuses 200/400/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_external_groups.rb:83-114`)
- **PATCH /organizations/:org_id/team/:team_id/external-groups**: op `teams/link-external-idp-group-to-team-for-org`; access `admin_team`; looks up `find_team!`; validation `receive_with_schema`; statuses 200/400/404/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_external_groups.rb:119-151`)
- **DELETE /organizations/:org_id/team/:team_id/external-groups**: op `teams/unlink-external-idp-group-from-team-for-org`; access `admin_team`; looks up `find_team!`; validation `receive_with_schema`; statuses 204/400/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_external_groups.rb:156-182`)

### organization_invitations.rb (5 missing)

- **GET /organizations/:organization_id/invitations**: op `orgs/list-pending-invitations`; access `read_org_invitations`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_invitations.rb:8-56`)
- **GET /organizations/:organization_id/failed_invitations**: op `orgs/list-failed-invitations`; access `read_org_invitations`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_invitations.rb:58-83`)
- **POST /organizations/:organization_id/invitations**: op `orgs/create-invitation`; access `create_organization_invitation`; looks up `find_org!`; validation `receive_with_schema`; statuses 201/404/422; errors 422 "Invalid invitee_id"; 422 "No previous privileges to reinstate"; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_invitations.rb:86-181`)
- **DELETE /organizations/:organization_id/invitations/:invitation_id**: op `orgs/cancel-invitation`; access `cancel_organization_invitation`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/404/422; errors 422 "You cannot cancel an accepted invitation."; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_invitations.rb:184-217`)
- **GET /organizations/:organization_id/invitations/:invitation_id/teams**: op `orgs/list-invitation-teams`; access `list_organization_invitation_teams`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body; flags/conditions `bypass_org_invites_enabled?` (`app/api/organization_invitations.rb:235-263`)

### organization_members.rb (5 missing)

- **GET /organizations/:organization_id/public_members**: op `orgs/list-public-members`; access `list_public_members`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_members.rb:54-68`)
- **GET /organizations/:organization_id/members/:username/permissions**: op `orgs/get-member-permissions`; access `read_org_member_permissions`; looks up `find_org!`; statuses 200/404; errors 404 "User does not exist or is not a member of the organization"; no instrumentation/webhook/job call in the handler body (`app/api/organization_members.rb:96-122`)
- **GET /organizations/:organization_id/public_members/:username**: op `orgs/check-public-membership-for-user`; access `get_public_member`; looks up `find_org!`; statuses 204/404; errors 404 "User does not exist or is not a public member of the organization"; no instrumentation/webhook/job call in the handler body (`app/api/organization_members.rb:125-143`)
- **PUT /organizations/:organization_id/public_members/:username**: op `orgs/set-public-membership-for-authenticated-user`; access `publicize_membership`; looks up `find_org!`; guards `forbid_unless_self`; validation `receive_with_schema`; statuses 204/403; errors 403 "You cannot publicize membership because private membership is enforced."; no instrumentation/webhook/job call in the handler body; flags/conditions `private_org_membership_visibility_enforced?` (`app/api/organization_members.rb:146-170`)
- **DELETE /organizations/:organization_id/public_members/:username**: op `orgs/remove-public-membership-for-authenticated-user`; access `conceal_membership`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/403; errors 403 "You cannot conceal membership because public membership is enforced."; no instrumentation/webhook/job call in the handler body; flags/conditions `public_org_membership_visibility_enforced?` (`app/api/organization_members.rb:210-236`)

### organizations/custom_properties/enterprise_schema.rb (5 missing)

- **GET /enterprises/:enterprise_id/org-properties/schema**: op `enterprise-admin/custom-properties-for-orgs-get-enterprise-definitions`; access `standard_authorization`; looks up `find_enterprise!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_schema.rb:8-18`)
- **PATCH /enterprises/:enterprise_id/org-properties/schema**: op `enterprise-admin/custom-properties-for-orgs-create-or-update-enterprise-definitions`; access `standard_authorization`; looks up `find_enterprise!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_schema.rb:20-44`)
- **GET /enterprises/:enterprise_id/org-properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-orgs-get-enterprise-definition`; access `standard_authorization`; looks up `find_enterprise!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_schema.rb:46-59`)
- **PUT /enterprises/:enterprise_id/org-properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-orgs-create-or-update-enterprise-definition`; access `standard_authorization`; looks up `find_enterprise!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_schema.rb:61-80`)
- **DELETE /enterprises/:enterprise_id/org-properties/schema/:custom_property_name**: op `enterprise-admin/custom-properties-for-orgs-delete-enterprise-definition`; access `standard_authorization`; looks up `find_enterprise!`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_schema.rb:82-101`)

### repositories/custom_properties/organization_schema.rb (5 missing)

- **GET /organizations/:organization_id/properties/schema**: op `orgs/custom-properties-for-repos-get-organization-definitions`; access `read_org_custom_properties`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_schema.rb:9-20`)
- **GET /organizations/:organization_id/properties/schema/:custom_property_name**: op `orgs/custom-properties-for-repos-get-organization-definition`; access `read_org_custom_properties`; looks up `find_org!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_schema.rb:22-38`)
- **PATCH /organizations/:organization_id/properties/schema**: op `orgs/custom-properties-for-repos-create-or-update-organization-definitions`; access `manage_org_custom_properties_definitions`; looks up `find_org!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_schema.rb:40-73`)
- **PUT /organizations/:organization_id/properties/schema/:custom_property_name**: op `orgs/custom-properties-for-repos-create-or-update-organization-definition`; access `manage_org_custom_properties_definitions`; looks up `find_org!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_schema.rb:75-90`)
- **DELETE /organizations/:organization_id/properties/schema/:custom_property_name**: op `orgs/custom-properties-for-repos-delete-organization-definition`; access `manage_org_custom_properties_definitions`; looks up `find_org!`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_schema.rb:92-107`)

### user_gpg_keys.rb (5 missing)

- **GET /user/gpg_keys**: op `users/list-gpg-keys-for-authenticated-user`; access `list_gpg_keys`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_gpg_keys.rb:8-20`)
- **GET /user/gpg_keys/:gpg_key_id**: op `users/get-gpg-key-for-authenticated-user`; access `read_gpg_key`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_gpg_keys.rb:23-35`)
- **POST /user/gpg_keys**: op `users/create-gpg-key-for-authenticated-user`; access `add_gpg_key`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/user_gpg_keys.rb:38-67`)
- **DELETE /user/gpg_keys/:gpg_key_id**: op `users/delete-gpg-key-for-authenticated-user`; access `remove_gpg_key`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/user_gpg_keys.rb:70-96`)
- **GET /user/:user_id/gpg_keys**: op `users/list-gpg-keys-for-user`; access `read_user_public`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_gpg_keys.rb:98-110`)

### user_public_keys.rb (5 missing)

- **GET /user/keys**: op `users/list-public-ssh-keys-for-authenticated-user`; access `list_public_keys`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_public_keys.rb:11-22`)
- **GET /user/keys/:key_id**: op `users/get-public-ssh-key-for-authenticated-user`; access `read_public_key`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_public_keys.rb:25-37`)
- **POST /user/keys**: op `users/create-public-ssh-key-for-authenticated-user`; access `add_public_key`; validation `receive_with_schema`; statuses 201/422; errors 422 "Validation failed: Key is already in use"; no instrumentation/webhook/job call in the handler body (`app/api/user_public_keys.rb:40-84`)
- **DELETE /user/keys/:key_id**: op `users/delete-public-ssh-key-for-authenticated-user`; access `remove_public_key`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/user_public_keys.rb:87-111`)
- **GET /user/:user_id/keys**: op `users/list-public-keys-for-user`; access `read_user_public`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_public_keys.rb:113-121`)

### user_ssh_signing_keys.rb (5 missing)

- **GET /user/ssh_signing_keys**: op `users/list-ssh-signing-keys-for-authenticated-user`; access `list_ssh_signing_keys`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_ssh_signing_keys.rb:8-18`)
- **GET /user/ssh_signing_keys/:ssh_signing_key_id**: op `users/get-ssh-signing-key-for-authenticated-user`; access `read_ssh_signing_key`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_ssh_signing_keys.rb:21-31`)
- **POST /user/ssh_signing_keys**: op `users/create-ssh-signing-key-for-authenticated-user`; access `add_ssh_signing_key`; statuses 201/422; writes `signing_key = current_user.git_signing_ssh_public_keys.create \`; no instrumentation/webhook/job call in the handler body (`app/api/user_ssh_signing_keys.rb:34-54`)
- **DELETE /user/ssh_signing_keys/:ssh_signing_key_id**: op `users/delete-ssh-signing-key-for-authenticated-user`; access `remove_ssh_signing_key`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/user_ssh_signing_keys.rb:57-67`)
- **GET /user/:user_id/ssh_signing_keys**: op `users/list-ssh-signing-keys-for-user`; access `read_user_public`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_ssh_signing_keys.rb:69-80`)

### organization_team_sync.rb (4 missing)

- **GET /organizations/:organization_id/team-sync/groups**: op `teams/list-idp-groups-for-org`; access `manage_org_users`; looks up `find_org!`; statuses 200/400/401/403/404/429/500; errors 429 "API call exceeded rate limit due to too many requests"; 401 "Invalid token provided."; 500 "An error occurred while fetching group data, please try again"; writes `@links.add_current({ page: response.data.next_page_token }, rel: "next") if response.data.next_page_token.pres`; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_sync.rb:15-65`)
- **GET /organizations/:org_id/team/:team_id/team-sync/group-mappings**: op `["teams/list-idp-groups-in-org", "teams/list-idp-groups-for-legacy"]`; access `manage_team_sync_mappings`; looks up `find_team!`; statuses 200/403/404/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_sync.rb:67-90`)
- **PATCH /organizations/:org_id/team/:team_id/team-sync/group-mappings**: op `["teams/create-or-update-idp-group-connections-in-org", "teams/create-or-update-idp-group-connections-legacy"]`; access `manage_team_sync_mappings`; looks up `find_team!`; validation `receive_with_schema`; statuses 200/403/422; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_sync.rb:94-125`)
- **PATCH /organizations/:org_id/team/:team_id/team-sync/group-mappings-state**: op `:internal`; access `update_group_mappings_state`; looks up `find_team!`; validation `receive_with_schema`; statuses 204/403; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_sync.rb:127-144`)

### user_social_accounts.rb (4 missing)

- **GET /user/social_accounts**: op `users/list-social-accounts-for-authenticated-user`; access `read_user`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_social_accounts.rb:8-19`)
- **GET /user/:user_id/social_accounts**: op `users/list-social-accounts-for-user`; access `read_user_public`; looks up `find_user!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/user_social_accounts.rb:22-33`)
- **POST /user/social_accounts**: op `users/add-social-account-for-authenticated-user`; access `update_user_profile`; statuses 201/422; writes `SocialAccount.create(key: "generic", url:).recognize(defer_expensive: true)`; side effects job `RecognizeSocialAccountJob` (`app/api/user_social_accounts.rb:36-63`)
- **DELETE /user/social_accounts**: op `users/delete-social-account-for-authenticated-user`; access `update_user_profile`; statuses 204/422; errors 422 "Account not found"; no instrumentation/webhook/job call in the handler body (`app/api/user_social_accounts.rb:66-98`)

### announcement_banners.rb (3 missing)

- **GET /organizations/:organization_id/announcement**: op `announcement-banners/get-announcement-banner-for-org`; access `read_announcement_banner`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:56-67`)
- **PATCH /organizations/:organization_id/announcement**: op `announcement-banners/set-announcement-banner-for-org`; access `write_announcement_banner`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:69-80`)
- **DELETE /organizations/:organization_id/announcement**: op `announcement-banners/remove-announcement-banner-for-org`; access `write_announcement_banner`; looks up `find_org!`; no instrumentation/webhook/job call in the handler body (`app/api/announcement_banners.rb:82-93`)

### organization_elm_exporter_secrets.rb (3 missing)

- **GET /organizations/:organization_id/elm-exporter/secrets/public-key**: op `elm-exporter/get-org-public-key`; access `read_elm_exporter_secrets_org`; looks up `find_org!`; statuses 404; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organization_elm_exporter_secrets.rb:15-47`)
- **GET /organizations/:organization_id/elm-exporter/secrets/:name**: op `elm-exporter/get-org-secret`; access `read_elm_exporter_secrets_org`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/organization_elm_exporter_secrets.rb:49-77`)
- **PUT /organizations/:organization_id/elm-exporter/secrets/:name**: op `elm-exporter/create-or-update-org-secret`; access `write_elm_exporter_secrets_org`; looks up `find_org!`; statuses 404/422; no instrumentation/webhook/job call in the handler body; flags/conditions `enterprise?` (`app/api/organization_elm_exporter_secrets.rb:79-132`)

### organization_team_repositories.rb (3 missing)

- **GET /organizations/:org_id/team/:team_id/repos**: op `["teams/list-repos-in-org", "teams/list-repos-legacy"]`; access `list_team_repos`; looks up `find_team!`; statuses 200; writes `span.set_attribute("gh.team.id", team.id)`; `span.set_attribute("gh.org.id", @current_org.id) if @current_org`; `span.set_attribute("gh.business.id", @current_org.business_id) if @current_org&.business_id`; `span.set_attribute("gh.actor.id", current_user.id) if current_user`; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_repositories.rb:21-88`)
- **PUT /organizations/:org_id/team/:team_id/repositories/:repository_id**: op `["teams/add-or-update-repo-permissions-in-org", "teams/add-or-update-repo-permissions-legacy"]`; access `add_team_repo`; looks up `find_team!`, `find_repo!`; validation `receive_with_schema`; statuses 204/403/422/429; errors 429 "Rate Limit Exceeded"; 403 "Repository must be owned by the business."; 422 "Invalid permission specified."; 422 "Could not update team repository permission."; writes `team.add_or_update_repository(repo, permission)`; side effects metric `GitVault.dogstats.increment` (`app/api/organization_team_repositories.rb:131-242`)
- **DELETE /organizations/:org_id/team/:team_id/repositories/:repository_id**: op `["teams/remove-repo-in-org", "teams/remove-repo-legacy"]`; access `remove_team_repo`; looks up `find_team!`, `find_repo!`; validation `receive_with_schema`; statuses 204/403/429; errors 429 "Rate Limit Exceeded"; 403 "You cannot remove repositories managed by group settings."; writes `team.remove_repository repo`; no instrumentation/webhook/job call in the handler body (`app/api/organization_team_repositories.rb:245-298`)

### repositories/external_properties/organization_values.rb (3 missing)

- **PATCH /organizations/:organization_id/properties/installations/values**: op `orgs/external-properties-for-repos-create-or-update-organization-values`; access `edit_org_external_properties_for_repos_values`; looks up `find_org!`; statuses 204/404/422; errors 422 "Updated properties must be unique, found duplicates: #{duplicate_properties.join(', ')}"; 422 "Repository name not found: #{missing_names.join(', ')}"; writes `Repositories.domain.custom_properties.set_external_properties_for(current_integration_installation, repos, pro`; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_values.rb:9-47`)
- **PATCH /organizations/:organization_id/properties/installations/values/:property_name**: op `orgs/external-properties-for-repos-create-or-update-values-for-organization-property`; access `edit_org_external_properties_for_repos_values`; looks up `find_org!`; statuses 204/404/422; errors 422 "Repository names must be unique, found duplicates: #{duplicate_names.join(', ')}"; 422 "Repository name not found: #{missing_names.join(', ')}"; writes `Repositories.domain.custom_properties.set_external_property_values_for_targets(current_integration_installatio`; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_values.rb:50-92`)
- **DELETE /organizations/:organization_id/properties/installations/values/:property_name**: op `orgs/external-properties-for-repos-delete-organization-values`; access `edit_org_external_properties_for_repos_values`; looks up `find_org!`; statuses 204/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_values.rb:94-115`)

### internal/user_attachments.rb (2 missing)

- **PATCH /internal/user-attachments/assets/:guid**: op `:internal`; access `authenticated_user`; statuses 201/404/422; errors 404 "Not Found"; 422 "Only uploaded states can be changed."; no instrumentation/webhook/job call in the handler body (`app/api/internal/user_attachments.rb:5-70`)
- **GET /internal/user-attachments/assets/:guid**: op `:internal`; access `authenticated_user`; statuses 200/404; errors 404 "Not Found"; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?` (`app/api/internal/user_attachments.rb:72-121`)

### organization_fine_grained_permissions.rb (2 missing)

- **GET /organizations/:organization_id/fine_grained_permissions**: op `orgs/list-fine-grained-permissions`; access `read_org_custom_repo_roles`; looks up `find_org!`; statuses 404; errors 404 "Feature not available for the #{org.login_for_api} organization."; no instrumentation/webhook/job call in the handler body (`app/api/organization_fine_grained_permissions.rb:7-27`)
- **GET /organizations/:organization_id/repository-fine-grained-permissions**: op `orgs/list-repo-fine-grained-permissions`; access `read_org_custom_repo_roles`; looks up `find_org!`; statuses 404; errors 404 "Feature not available for the #{org.login_for_api} organization."; no instrumentation/webhook/job call in the handler body (`app/api/organization_fine_grained_permissions.rb:29-42`)

### organizations/custom_properties/enterprise_values.rb (2 missing)

- **GET /enterprises/:enterprise_id/org-properties/values**: op `enterprise-admin/custom-properties-for-orgs-get-enterprise-values`; access `standard_authorization`; looks up `find_enterprise!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_values.rb:8-34`)
- **PATCH /enterprises/:enterprise_id/org-properties/values**: op `enterprise-admin/custom-properties-for-orgs-create-or-update-enterprise-values`; access `standard_authorization`; looks up `find_enterprise!`; statuses 204/422; errors 422 "Updated properties must be unique, found duplicates: #{duplicate_properties.join(', ')}"; 422 "Organization login not found: #{missing_logins.sort.join(', ')}"; writes `Orgs.domain.custom_properties.set_properties_for(business, orgs, properties, actor: current_user)`; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/enterprise_values.rb:36-69`)

### organizations/custom_properties/organization_values.rb (2 missing)

- **GET /organizations/:organization_id/org-properties/values**: op `orgs/custom-properties-for-orgs-get-organization-values`; access `standard_authorization`; looks up `find_org!`; guards `ensure_org_belongs_to_business!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/organization_values.rb:8-20`)
- **PATCH /organizations/:organization_id/org-properties/values**: op `orgs/custom-properties-for-orgs-create-or-update-organization-values`; access `standard_authorization`; looks up `find_org!`; guards `ensure_org_belongs_to_business!`; statuses 204/422; errors 422 "Updated properties must be unique, found duplicates: #{duplicate_properties.join(', ')}"; writes `Orgs.domain.custom_properties.set_properties_for(organization.business, [organization], properties, actor: cur`; no instrumentation/webhook/job call in the handler body (`app/api/organizations/custom_properties/organization_values.rb:22-50`)

### repositories/custom_properties/organization_values.rb (2 missing)

- **GET /organizations/:organization_id/properties/values**: op `orgs/custom-properties-for-repos-get-organization-values`; access `read_org_custom_properties`; looks up `find_org!`; statuses 200/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_values.rb:9-44`)
- **PATCH /organizations/:organization_id/properties/values**: op `orgs/custom-properties-for-repos-create-or-update-organization-values`; access `edit_org_custom_properties_values`; looks up `find_org!`; statuses 204/422; errors 422 "Updated properties must be unique, found duplicates: #{duplicate_properties.join(', ')}"; 422 "Repository name not found: #{missing_names.join(', ')}"; writes `Repositories.domain.custom_properties.set_properties_for(org, repos, properties, actor: current_actor)`; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/organization_values.rb:47-77`)

### repositories/custom_properties/repository_values.rb (2 missing)

- **GET /repositories/:repository_id/properties/values**: op `repos/custom-properties-for-repos-get-repository-values`; access `read_repository_custom_properties`; guards `ensure_repo_properties!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/repository_values.rb:8-23`)
- **PATCH /repositories/:repository_id/properties/values**: op `repos/custom-properties-for-repos-create-or-update-repository-values`; access `edit_repo_custom_properties_values`; guards `ensure_repo_properties!`; statuses 204/422; errors 422 "Updated properties must be unique, found duplicates: #{duplicate_properties.join(', ')}"; writes `Repositories.domain.custom_properties.set_properties_for(current_repo.owner, [current_repo], properties, actor`; no instrumentation/webhook/job call in the handler body (`app/api/repositories/custom_properties/repository_values.rb:25-49`)

### repositories/external_properties/organization_installations.rb (2 missing)

- **GET /organizations/:organization_id/properties/installations**: op `orgs/external-properties-for-repos-get-organization-app-installations`; access `standard_authorization`; looks up `find_org!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_installations.rb:8-45`)
- **POST /organizations/:organization_id/properties/installations**: op `orgs/external-properties-for-repos-register-organization-app-installation`; access `standard_authorization`; looks up `find_org!`; statuses 201/404/422; errors 422 "installation_id is required."; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_installations.rb:47-101`)

### github_chatops.rb (1 missing)

- **GET /schedule_reminders/organizations/:organization_id/teams/search**: op `:internal`; access `read_user_reminders`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/github_chatops.rb:352-365`)

### octoshift_migration_archives.rb (1 missing)

- **PATCH /organizations/:organization_id/gei/archive/:guid**: op `:internal`; looks up `find_org!`, `find_octoshift_migration_archive!`; guards `forbid_message`; statuses 201/404/422; errors 422 "Only GEI archive states can be changed."; no instrumentation/webhook/job call in the handler body (`app/api/octoshift_migration_archives.rb:15-54`)

### organization_fine_grained_org_permissions.rb (1 missing)

- **GET /organizations/:organization_id/organization-fine-grained-permissions**: op `orgs/list-organization-fine-grained-permissions`; access `read_org_custom_org_role`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_fine_grained_org_permissions.rb:7-20`)

### organization_outside_collaborators.rb (1 missing)

- **GET /organizations/:organization_id/outside_collaborators**: op `orgs/list-outside-collaborators`; access `list_outside_collaborators`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_outside_collaborators.rb:8-27`)

### repositories/external_properties/organization_schema.rb (1 missing)

- **GET /organizations/:organization_id/properties/installations/schema**: op `orgs/external-properties-for-repos-get-organization-definitions`; access `read_org_external_custom_properties_for_repos`; looks up `find_org!`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/repositories/external_properties/organization_schema.rb:9-32`)

### user_emails.rb (1 missing)

- **GET /user/public_emails**: op `users/list-public-emails-for-authenticated-user`; access `list_user_public_emails`; guards `check_email_claimed`; statuses 200; no instrumentation/webhook/job call in the handler body; flags/conditions `multi_tenant_enterprise?`, `enterprise?` (`app/api/user_emails.rb:27-49`)

### user_hovercards.rb (1 missing)

- **GET /user/:user_id/hovercard**: op `users/get-context-for-user`; access `read_user_hovercard`; looks up `find_user!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/user_hovercards.rb:21-54`)

