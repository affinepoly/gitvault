# REST gap inventory: enterprise-scim

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **289**
- ported+mounted: 0
- partial (mounted): 0
- ported-unmounted: 1
- partial (unmounted): 0
- missing: 288

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| POST | `same` | `/admin/repos/:owner/:repo/elm-migration-state` | admin/elm_migration_state.rb:13 | missing | - |
| GET | `same` | `/admin/keys` | admin/keys.rb:6 | missing | - |
| DELETE | `same` | `/admin/keys/:key_id` | admin/keys.rb:15 | missing | - |
| PATCH | `/admin/ldap/users/{username}/mapping` | `/admin/ldap/user/:user_id/mapping` | admin/ldap.rb:7 | missing | - |
| PATCH | `same` | `/admin/ldap/teams/:team_id/mapping` | admin/ldap.rb:24 | missing | - |
| POST | `/admin/ldap/users/{username}/sync` | `/admin/ldap/user/:user_id/sync` | admin/ldap.rb:40 | missing | - |
| POST | `same` | `/admin/ldap/teams/:team_id/sync` | admin/ldap.rb:53 | missing | - |
| POST | `same` | `/admin/organizations` | admin/orgs_manager.rb:6 | missing | - |
| PATCH | `/admin/organizations/{org}` | `/admin/organization/:org_id` | admin/orgs_manager.rb:36 | missing | - |
| POST | `/admin/organizations/{org}` | `/admin/organization/:org_id` | admin/orgs_manager.rb:42 | missing | - |
| GET | `same` | `/admin/pre-receive-environments` | admin/pre_receive_environments.rb:7 | missing | - |
| GET | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id` | admin/pre_receive_environments.rb:15 | missing | - |
| POST | `same` | `/admin/pre-receive-environments` | admin/pre_receive_environments.rb:22 | missing | - |
| PATCH | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id` | admin/pre_receive_environments.rb:33 | missing | - |
| POST | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id` | admin/pre_receive_environments.rb:39 | missing | - |
| GET | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id/downloads/latest` | admin/pre_receive_environments.rb:45 | missing | - |
| POST | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id/downloads` | admin/pre_receive_environments.rb:52 | missing | - |
| DELETE | `same` | `/admin/pre-receive-environments/:pre_receive_environment_id` | admin/pre_receive_environments.rb:61 | missing | - |
| GET | `same` | `/admin/pre-receive-hooks` | admin/pre_receive_hooks.rb:6 | missing | - |
| GET | `same` | `/admin/pre-receive-hooks/:pre_receive_hook_id` | admin/pre_receive_hooks.rb:14 | missing | - |
| POST | `same` | `/admin/pre-receive-hooks` | admin/pre_receive_hooks.rb:21 | missing | - |
| PATCH | `same` | `/admin/pre-receive-hooks/:pre_receive_hook_id` | admin/pre_receive_hooks.rb:31 | missing | - |
| POST | `same` | `/admin/pre-receive-hooks/:pre_receive_hook_id` | admin/pre_receive_hooks.rb:37 | missing | - |
| DELETE | `same` | `/admin/pre-receive-hooks/:pre_receive_hook_id` | admin/pre_receive_hooks.rb:43 | missing | - |
| GET | `same` | `/admin/tokens` | admin/tokens.rb:7 | missing | - |
| DELETE | `same` | `/admin/tokens/:token_id` | admin/tokens.rb:23 | missing | - |
| POST | `same` | `/admin/users` | admin/users_manager.rb:8 | missing | - |
| POST | `/admin/users/{username}/authorizations` | `/admin/user/:user_id/authorizations` | admin/users_manager.rb:34 | missing | - |
| DELETE | `/admin/users/{username}/authorizations` | `/admin/user/:user_id/authorizations` | admin/users_manager.rb:67 | missing | - |
| PATCH | `/admin/users/{username}` | `/admin/user/:user_id` | admin/users_manager.rb:84 | missing | - |
| POST | `/admin/users/{username}` | `/admin/user/:user_id` | admin/users_manager.rb:90 | missing | - |
| DELETE | `/admin/users/{username}` | `/admin/user/:user_id` | admin/users_manager.rb:96 | missing | - |
| GET | `same` | `/admin/hooks` | admin/webhooks.rb:5 | missing | - |
| GET | `same` | `/admin/hooks/:hook_id` | admin/webhooks.rb:12 | missing | - |
| POST | `same` | `/admin/hooks/:hook_id/pings` | admin/webhooks.rb:19 | missing | - |
| POST | `same` | `/admin/hooks` | admin/webhooks.rb:26 | missing | - |
| PATCH | `same` | `/admin/hooks/:hook_id` | admin/webhooks.rb:44 | missing | - |
| POST | `same` | `/admin/hooks/:hook_id` | admin/webhooks.rb:44 | missing | - |
| DELETE | `same` | `/admin/hooks/:hook_id` | admin/webhooks.rb:62 | missing | - |
| GET | `/enterprises/{enterprise}/announcement` | `/enterprises/:enterprise_id/announcement` | announcement_banners.rb:97 | missing | - |
| PATCH | `/enterprises/{enterprise}/announcement` | `/enterprises/:enterprise_id/announcement` | announcement_banners.rb:111 | missing | - |
| DELETE | `/enterprises/{enterprise}/announcement` | `/enterprises/:enterprise_id/announcement` | announcement_banners.rb:125 | missing | - |
| GET | `/enterprises/{enterprise}/audit-log` | `/enterprises/:enterprise_id/audit-log` | audit_log/enterprise.rb:8 | ported-unmounted | crates/api/gitvault-api-audit/src/lib.rs:105 |
| GET | `/enterprises/{enterprise}/audit-log/streams` | `/enterprises/:enterprise_id/audit-log/streams` | audit_log/streams.rb:41 | missing | - |
| GET | `/enterprises/{enterprise}/audit-log/stream-key` | `/enterprises/:enterprise_id/audit-log/stream-key` | audit_log/streams.rb:58 | missing | - |
| GET | `/enterprises/{enterprise}/audit-log/streams/:stream_id` | `/enterprises/:enterprise_id/audit-log/streams/:stream_id` | audit_log/streams.rb:80 | missing | - |
| DELETE | `/enterprises/{enterprise}/audit-log/streams/:stream_id` | `/enterprises/:enterprise_id/audit-log/streams/:stream_id` | audit_log/streams.rb:96 | missing | - |
| PUT | `/enterprises/{enterprise}/audit-log/streams/:stream_id` | `/enterprises/:enterprise_id/audit-log/streams/:stream_id` | audit_log/streams.rb:114 | missing | - |
| POST | `/enterprises/{enterprise}/audit-log/streams` | `/enterprises/:enterprise_id/audit-log/streams` | audit_log/streams.rb:144 | missing | - |
| GET | `same` | `/businesses/:business_id/user-accounts-uploads/:upload_id` | business_enterprise_installation_user_accounts_uploads.rb:26 | missing | - |
| PATCH | `same` | `/businesses/:business_id/user-accounts-uploads/:upload_id` | business_enterprise_installation_user_accounts_uploads.rb:41 | missing | - |
| PATCH | `same` | `/businesses/:business_id/user-accounts-uploads/:upload_id/sync` | business_enterprise_installation_user_accounts_uploads.rb:69 | missing | - |
| POST | `same` | `/enterprise/actions-token` | enterprise/actions.rb:11 | missing | - |
| GET | `same` | `/enterprise/announcement` | enterprise/announcement.rb:11 | missing | - |
| PATCH | `same` | `/enterprise/announcement` | enterprise/announcement.rb:28 | missing | - |
| DELETE | `same` | `/enterprise/announcement` | enterprise/announcement.rb:55 | missing | - |
| GET | `same` | `/enterprise/avatars/u/e` | enterprise/avatars.rb:25 | missing | - |
| GET | `same` | `/enterprise/avatars/u/:user_id` | enterprise/avatars.rb:38 | missing | - |
| GET | `same` | `/enterprise/avatars/:login` | enterprise/avatars.rb:51 | missing | - |
| GET | `same` | `/enterprise/avatars/oa/:app_id` | enterprise/avatars.rb:64 | missing | - |
| GET | `same` | `/enterprise/avatars/in/:integration_id` | enterprise/avatars.rb:77 | missing | - |
| GET | `same` | `/enterprise/avatars/t/:team_id` | enterprise/avatars.rb:90 | missing | - |
| GET | `same` | `/enterprise/avatars/b/:business_id` | enterprise/avatars.rb:103 | missing | - |
| GET | `same` | `/enterprise/contractors` | enterprise/contractors.rb:6 | missing | - |
| PUT | `same` | `/enterprise/contractors/:user_id` | enterprise/contractors.rb:37 | missing | - |
| DELETE | `same` | `/enterprise/contractors/:user_id` | enterprise/contractors.rb:61 | missing | - |
| GET | `same` | `/enterprise/contractors/:user_id` | enterprise/contractors.rb:81 | missing | - |
| GET | `same` | `/enterprise/live-migrations` | enterprise/live_migrations.rb:79 | missing | - |
| POST | `same` | `/enterprise/live-migrations` | enterprise/live_migrations.rb:116 | missing | - |
| GET | `same` | `/enterprise/live-migrations/:migration_id` | enterprise/live_migrations.rb:171 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/start` | enterprise/live_migrations.rb:220 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/pause` | enterprise/live_migrations.rb:275 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/resume` | enterprise/live_migrations.rb:328 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/cancel` | enterprise/live_migrations.rb:367 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/cutover` | enterprise/live_migrations.rb:407 | missing | - |
| POST | `same` | `/enterprise/live-migrations/:migration_id/revert-cutover` | enterprise/live_migrations.rb:460 | missing | - |
| POST | `same` | `/enterprise/migration/create` | enterprise/migrations.rb:53 | missing | - |
| GET | `same` | `/enterprise/migration/list` | enterprise/migrations.rb:103 | missing | - |
| GET | `same` | `/enterprise/migration/quota` | enterprise/migrations.rb:142 | missing | - |
| GET | `same` | `/enterprise/migration/:migration_id/status` | enterprise/migrations.rb:172 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/abort` | enterprise/migrations.rb:202 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/pause` | enterprise/migrations.rb:234 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/resume` | enterprise/migrations.rb:266 | missing | - |
| POST | `same` | `/enterprise/migration/events` | enterprise/migrations.rb:298 | missing | - |
| POST | `same` | `/enterprise/migration/resources` | enterprise/migrations.rb:347 | missing | - |
| POST | `same` | `/enterprise/migration/create-signed-upload-url` | enterprise/migrations.rb:399 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/mark-all-resources-sent` | enterprise/migrations.rb:430 | missing | - |
| GET | `same` | `/enterprise/migration/:migration_id/nodes` | enterprise/migrations.rb:462 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/reports` | enterprise/migrations.rb:497 | missing | - |
| GET | `same` | `/enterprise/migration/:migration_id/reports/status` | enterprise/migrations.rb:528 | missing | - |
| GET | `same` | `/enterprise/migration/:migration_id/reports/url` | enterprise/migrations.rb:557 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/update-repository-state` | enterprise/migrations.rb:592 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/mark-repository-locked` | enterprise/migrations.rb:626 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/report-git-sync` | enterprise/migrations.rb:658 | missing | - |
| POST | `same` | `/enterprise/migration/:migration_id/update-destination-repository-state` | enterprise/migrations.rb:711 | missing | - |
| GET | `same` | `/enterprise/gitvault/environment` | enterprise/settings.rb:5 | missing | - |
| GET | `same` | `/enterprise/gitvault/action_mailer` | enterprise/settings.rb:23 | missing | - |
| GET | `same` | `/enterprise/settings/smtp` | enterprise/settings.rb:51 | missing | - |
| GET | `same` | `/enterprise/settings/license` | enterprise/settings.rb:72 | missing | - |
| GET | `same` | `/enterprise/settings/auth` | enterprise/settings.rb:90 | missing | - |
| GET | `same` | `/enterprise/settings/ldap` | enterprise/settings.rb:114 | missing | - |
| GET | `same` | `/enterprise/settings/cas` | enterprise/settings.rb:127 | missing | - |
| GET | `same` | `/enterprise/stats/all` | enterprise/stats.rb:36 | missing | - |
| GET | `same` | `/enterprise/stats/repos` | enterprise/stats.rb:58 | missing | - |
| GET | `same` | `/enterprise/stats/hooks` | enterprise/stats.rb:69 | missing | - |
| GET | `same` | `/enterprise/stats/pages` | enterprise/stats.rb:80 | missing | - |
| GET | `same` | `/enterprise/stats/orgs` | enterprise/stats.rb:91 | missing | - |
| GET | `same` | `/enterprise/stats/users` | enterprise/stats.rb:102 | missing | - |
| GET | `same` | `/enterprise/stats/pulls` | enterprise/stats.rb:113 | missing | - |
| GET | `same` | `/enterprise/stats/issues` | enterprise/stats.rb:124 | missing | - |
| GET | `same` | `/enterprise/stats/milestones` | enterprise/stats.rb:135 | missing | - |
| GET | `same` | `/enterprise/stats/gists` | enterprise/stats.rb:146 | missing | - |
| GET | `same` | `/enterprise/stats/comments` | enterprise/stats.rb:157 | missing | - |
| GET | `same` | `/enterprise/stats/security-products` | enterprise/stats/security_products.rb:10 | missing | - |
| POST | `same` | `/enterprise/tokens` | enterprise/tokens.rb:12 | missing | - |
| POST | `/enterprises/{enterprise}/access-restrictions/enable` | `/enterprises/:enterprise_id/access-restrictions/enable` | enterprise_access_restrictions.rb:8 | missing | - |
| POST | `/enterprises/{enterprise}/access-restrictions/disable` | `/enterprises/:enterprise_id/access-restrictions/disable` | enterprise_access_restrictions.rb:31 | missing | - |
| PUT | `/enterprises/{enterprise}/advanced-security/permissions/organizations/:organization_id` | `/enterprises/:enterprise_id/advanced-security/permissions/organizations/:organization_id` | enterprise_advanced_security.rb:5 | missing | - |
| DELETE | `/enterprises/{enterprise}/advanced-security/permissions/organizations/:organization_id` | `/enterprises/:enterprise_id/advanced-security/permissions/organizations/:organization_id` | enterprise_advanced_security.rb:35 | missing | - |
| GET | `/enterprises/{enterprise}/apps/installable_organizations` | `/enterprises/:enterprise_id/apps/installable_organizations` | enterprise_apps.rb:5 | missing | - |
| GET | `/enterprises/{enterprise}/apps/organizations/:org/installations` | `/enterprises/:enterprise_id/apps/organizations/:org/installations` | enterprise_apps.rb:18 | missing | - |
| GET | `/enterprises/{enterprise}/apps/organizations/:org/installations/:installation_id/repositories` | `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories` | enterprise_apps.rb:42 | missing | - |
| POST | `/enterprises/{enterprise}/apps/organizations/:org/installations` | `/enterprises/:enterprise_id/apps/organizations/:org/installations` | enterprise_apps.rb:61 | missing | - |
| GET | `/enterprises/{enterprise}/apps/installable_organizations/:org/accessible_repositories` | `/enterprises/:enterprise_id/apps/installable_organizations/:org/accessible_repositories` | enterprise_apps.rb:146 | missing | - |
| PATCH | `/enterprises/{enterprise}/apps/organizations/:org/installations/:installation_id/repositories/add` | `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories/add` | enterprise_apps.rb:162 | missing | - |
| PATCH | `/enterprises/{enterprise}/apps/organizations/:org/installations/:installation_id/repositories/remove` | `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories/remove` | enterprise_apps.rb:209 | missing | - |
| PATCH | `/enterprises/{enterprise}/apps/organizations/:org/installations/:installation_id/repositories` | `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories` | enterprise_apps.rb:260 | missing | - |
| DELETE | `/enterprises/{enterprise}/apps/organizations/:org/installations/:installation_id` | `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id` | enterprise_apps.rb:304 | missing | - |
| GET | `/enterprises/{enterprise}/code-scanning/alerts` | `/enterprises/:enterprise_id/code-scanning/alerts` | enterprise_code_scanning.rb:7 | missing | - |
| GET | `/enterprises/{enterprise}/code-security/configurations/defaults` | `/enterprises/:enterprise_id/code-security/configurations/defaults` | enterprise_code_security_configurations.rb:13 | missing | - |
| GET | `/enterprises/{enterprise}/code-security/configurations` | `/enterprises/:enterprise_id/code-security/configurations` | enterprise_code_security_configurations.rb:35 | missing | - |
| GET | `/enterprises/{enterprise}/code-security/configurations/:configuration_id` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` | enterprise_code_security_configurations.rb:52 | missing | - |
| POST | `/enterprises/{enterprise}/code-security/configurations` | `/enterprises/:enterprise_id/code-security/configurations` | enterprise_code_security_configurations.rb:68 | missing | - |
| PATCH | `/enterprises/{enterprise}/code-security/configurations/:configuration_id` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` | enterprise_code_security_configurations.rb:114 | missing | - |
| DELETE | `/enterprises/{enterprise}/code-security/configurations/:configuration_id` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` | enterprise_code_security_configurations.rb:186 | missing | - |
| GET | `/enterprises/{enterprise}/code-security/configurations/:configuration_id/repositories` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/repositories` | enterprise_code_security_configurations.rb:216 | missing | - |
| PUT | `/enterprises/{enterprise}/code-security/configurations/:configuration_id/defaults` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/defaults` | enterprise_code_security_configurations.rb:263 | missing | - |
| POST | `/enterprises/{enterprise}/code-security/configurations/:configuration_id/attach` | `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/attach` | enterprise_code_security_configurations.rb:311 | missing | - |
| POST | `/enterprises/{enterprise}/credential-authorizations` | `/enterprises/:enterprise_id/credential-authorizations` | enterprise_credential_authorizations.rb:10 | missing | - |
| DELETE | `/enterprises/{enterprise}/credential-authorizations` | `/enterprises/:enterprise_id/credential-authorizations` | enterprise_credential_authorizations.rb:58 | missing | - |
| POST | `/enterprises/{enterprise}/credential-authorizations/revoke-all` | `/enterprises/:enterprise_id/credential-authorizations/revoke-all` | enterprise_credential_authorizations.rb:92 | missing | - |
| POST | `/enterprises/{enterprise}/credential-authorizations/:username/revoke` | `/enterprises/:enterprise_id/credential-authorizations/:username/revoke` | enterprise_credential_authorizations.rb:136 | missing | - |
| POST | `/enterprises/{enterprise}/credential-authorizations/revoke-credential-type` | `/enterprises/:enterprise_id/credential-authorizations/revoke-credential-type` | enterprise_credential_authorizations.rb:199 | missing | - |
| POST | `/enterprises/{enterprise}/credential-authorizations/:username/revoke-credential-type` | `/enterprises/:enterprise_id/credential-authorizations/:username/revoke-credential-type` | enterprise_credential_authorizations.rb:256 | missing | - |
| GET | `/enterprises/{enterprise}/enterprise-roles` | `/enterprises/:enterprise_id/enterprise-roles` | enterprise_custom_enterprise_roles.rb:5 | missing | - |
| GET | `/enterprises/{enterprise}/enterprise-roles/:role_id` | `/enterprises/:enterprise_id/enterprise-roles/:role_id` | enterprise_custom_enterprise_roles.rb:22 | missing | - |
| GET | `/enterprises/{enterprise}/dependabot/alerts` | `/enterprises/:enterprise_id/dependabot/alerts` | enterprise_dependabot_alerts.rb:7 | missing | - |
| GET | `/enterprises/{enterprise}/dependabot/repository-access` | `/enterprises/:enterprise_id/dependabot/repository-access` | enterprise_dependabot_repository_access.rb:5 | missing | - |
| PATCH | `/enterprises/{enterprise}/dependabot/repository-access` | `/enterprises/:enterprise_id/dependabot/repository-access` | enterprise_dependabot_repository_access.rb:29 | missing | - |
| PUT | `/enterprises/{enterprise}/dependabot/repository-access/default-level` | `/enterprises/:enterprise_id/dependabot/repository-access/default-level` | enterprise_dependabot_repository_access.rb:73 | missing | - |
| GET | `/scim/v2/enterprises/{enterprise}/Groups` | `/scim/v2/enterprises/:enterprise_id/Groups` | enterprise_groups_scim.rb:15 | missing | - |
| GET | `/scim/v2/enterprises/{enterprise}/Groups/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` | enterprise_groups_scim.rb:56 | missing | - |
| PUT | `/scim/v2/enterprises/{enterprise}/Groups/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` | enterprise_groups_scim.rb:86 | missing | - |
| PATCH | `/scim/v2/enterprises/{enterprise}/Groups/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` | enterprise_groups_scim.rb:164 | missing | - |
| POST | `/scim/v2/enterprises/{enterprise}/Groups` | `/scim/v2/enterprises/:enterprise_id/Groups` | enterprise_groups_scim.rb:296 | missing | - |
| DELETE | `/scim/v2/enterprises/{enterprise}/Groups/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` | enterprise_groups_scim.rb:374 | missing | - |
| POST | `same` | `/enterprise-installation` | enterprise_installation.rb:14 | missing | - |
| PUT | `same` | `/enterprise-installation` | enterprise_installation.rb:37 | missing | - |
| DELETE | `same` | `/enterprise-installation` | enterprise_installation.rb:58 | missing | - |
| GET | `same` | `/enterprise-installation/application` | enterprise_installation.rb:71 | missing | - |
| POST | `same` | `/enterprise-installation/contributions` | enterprise_installation.rb:109 | missing | - |
| DELETE | `same` | `/enterprise-installation/user/contributions` | enterprise_installation.rb:132 | missing | - |
| DELETE | `same` | `/enterprise-installation/contributions` | enterprise_installation.rb:146 | missing | - |
| POST | `same` | `/enterprise-installation/permissions` | enterprise_installation.rb:160 | missing | - |
| POST | `same` | `/enterprise-installation/usage-metrics` | enterprise_installation.rb:179 | missing | - |
| POST | `same` | `/enterprise-installation/usage_metrics` | enterprise_installation.rb:228 | missing | - |
| GET | `same` | `/enterprise-installation/vulnerabilities` | enterprise_installation.rb:286 | missing | - |
| GET | `same` | `/enterprise-installation/:enterprise_or_org/server-statistics` | enterprise_installation.rb:314 | missing | - |
| GET | `/enterprises/{enterprise}/license-sync-status` | `/enterprises/:enterprise_id/license-sync-status` | enterprise_license_sync.rb:9 | missing | - |
| GET | `/enterprises/{enterprise}/consumed-licenses` | `/enterprises/:enterprise_id/consumed-licenses` | enterprise_licensing.rb:9 | missing | - |
| GET | `/enterprises/{enterprise}/visual-studio-subscriptions` | `/enterprises/:enterprise_id/visual-studio-subscriptions` | enterprise_licensing.rb:24 | missing | - |
| PUT | `/enterprises/{enterprise}/visual-studio-subscriptions/:visual_studio_subscription_id` | `/enterprises/:enterprise_id/visual-studio-subscriptions/:visual_studio_subscription_id` | enterprise_licensing.rb:44 | missing | - |
| DELETE | `/enterprises/{enterprise}/visual-studio-subscriptions/:visual_studio_subscription_id` | `/enterprises/:enterprise_id/visual-studio-subscriptions/:visual_studio_subscription_id` | enterprise_licensing.rb:94 | missing | - |
| GET | `/enterprises/{enterprise}/network-configurations` | `/enterprises/:enterprise_id/network-configurations` | enterprise_network_configurations.rb:10 | missing | - |
| GET | `/enterprises/{enterprise}/network-configurations/:network_configuration_id` | `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` | enterprise_network_configurations.rb:38 | missing | - |
| POST | `/enterprises/{enterprise}/network-configurations` | `/enterprises/:enterprise_id/network-configurations` | enterprise_network_configurations.rb:62 | missing | - |
| PATCH | `/enterprises/{enterprise}/network-configurations/:network_configuration_id` | `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` | enterprise_network_configurations.rb:154 | missing | - |
| DELETE | `/enterprises/{enterprise}/network-configurations/:network_configuration_id` | `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` | enterprise_network_configurations.rb:296 | missing | - |
| GET | `/enterprises/{enterprise}/network-settings/:network_settings_id` | `/enterprises/:enterprise_id/network-settings/:network_settings_id` | enterprise_network_configurations.rb:335 | missing | - |
| GET | `/enterprises/{enterprise}/enterprise-roles/:role_id/teams` | `/enterprises/:enterprise_id/enterprise-roles/:role_id/teams` | enterprise_role_assignments.rb:5 | missing | - |
| GET | `/enterprises/{enterprise}/enterprise-roles/:role_id/users` | `/enterprises/:enterprise_id/enterprise-roles/:role_id/users` | enterprise_role_assignments.rb:34 | missing | - |
| PUT | `/enterprises/{enterprise}/enterprise-roles/users/:username/:role_id` | `/enterprises/:enterprise_id/enterprise-roles/users/:username/:role_id` | enterprise_role_assignments.rb:57 | missing | - |
| PUT | `/enterprises/{enterprise}/enterprise-roles/teams/:team_slug/:role_id` | `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug/:role_id` | enterprise_role_assignments.rb:80 | missing | - |
| DELETE | `/enterprises/{enterprise}/enterprise-roles/teams/:team_slug/:role_id` | `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug/:role_id` | enterprise_role_assignments.rb:104 | missing | - |
| DELETE | `/enterprises/{enterprise}/enterprise-roles/users/:username/:role_id` | `/enterprises/:enterprise_id/enterprise-roles/users/:username/:role_id` | enterprise_role_assignments.rb:128 | missing | - |
| DELETE | `/enterprises/{enterprise}/enterprise-roles/users/:username` | `/enterprises/:enterprise_id/enterprise-roles/users/:username` | enterprise_role_assignments.rb:151 | missing | - |
| DELETE | `/enterprises/{enterprise}/enterprise-roles/teams/:team_slug` | `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug` | enterprise_role_assignments.rb:173 | missing | - |
| GET | `/enterprises/{enterprise}/secret-scanning/alerts` | `/enterprises/:enterprise_id/secret-scanning/alerts` | enterprise_secret_scanning.rb:11 | missing | - |
| GET | `/enterprises/{enterprise}/secret-scanning/public-monitoring-alerts/:alert_number` | `/enterprises/:enterprise_id/secret-scanning/public-monitoring-alerts/:alert_number` | enterprise_secret_scanning.rb:151 | missing | - |
| GET | `/enterprises/{enterprise}/secret-scanning/public-monitoring-alerts` | `/enterprises/:enterprise_id/secret-scanning/public-monitoring-alerts` | enterprise_secret_scanning.rb:194 | missing | - |
| GET | `/enterprises/{enterprise}/code_security_and_analysis` | `/enterprises/:enterprise_id/code_security_and_analysis` | enterprise_secret_scanning.rb:246 | missing | - |
| PATCH | `/enterprises/{enterprise}/code_security_and_analysis` | `/enterprises/:enterprise_id/code_security_and_analysis` | enterprise_secret_scanning.rb:265 | missing | - |
| POST | `/enterprises/{enterprise}/:security_feature/:enablement` | `/enterprises/:enterprise_id/:security_feature/:enablement` | enterprise_secret_scanning.rb:332 | missing | - |
| DELETE | `/enterprises/{enterprise}/memberships/:username` | `/enterprises/:enterprise_id/memberships/:username` | enterprise_self_removal.rb:35 | missing | - |
| GET | `/enterprises/{enterprise}/members/:username/teams` | `/enterprises/:enterprise_id/members/:username/teams` | enterprise_team_memberships.rb:13 | missing | - |
| GET | `/enterprises/{enterprise}/teams/{team_slug}/memberships` | `/enterprises/:enterprise_id/teams/:team_id/memberships` | enterprise_team_memberships.rb:32 | missing | - |
| GET | `/enterprises/{enterprise}/teams/{team_slug}/memberships/:username` | `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` | enterprise_team_memberships.rb:62 | missing | - |
| DELETE | `/enterprises/{enterprise}/teams/{team_slug}/memberships/:username` | `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` | enterprise_team_memberships.rb:84 | missing | - |
| PUT | `/enterprises/{enterprise}/teams/{team_slug}/memberships/:username` | `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` | enterprise_team_memberships.rb:117 | missing | - |
| POST | `/enterprises/{enterprise}/teams/{team_slug}/memberships/add` | `/enterprises/:enterprise_id/teams/:team_id/memberships/add` | enterprise_team_memberships.rb:143 | missing | - |
| POST | `/enterprises/{enterprise}/teams/{team_slug}/memberships/remove` | `/enterprises/:enterprise_id/teams/:team_id/memberships/remove` | enterprise_team_memberships.rb:155 | missing | - |
| GET | `/enterprises/{enterprise}/teams/{team_slug}/organizations/:org` | `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` | enterprise_team_organizations.rb:9 | missing | - |
| GET | `/enterprises/{enterprise}/teams/{team_slug}/organizations` | `/enterprises/:enterprise_id/teams/:team_id/organizations` | enterprise_team_organizations.rb:27 | missing | - |
| DELETE | `/enterprises/{enterprise}/teams/{team_slug}/organizations/:org` | `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` | enterprise_team_organizations.rb:41 | missing | - |
| PUT | `/enterprises/{enterprise}/teams/{team_slug}/organizations/:org` | `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` | enterprise_team_organizations.rb:60 | missing | - |
| POST | `/enterprises/{enterprise}/teams/{team_slug}/organizations/add` | `/enterprises/:enterprise_id/teams/:team_id/organizations/add` | enterprise_team_organizations.rb:88 | missing | - |
| POST | `/enterprises/{enterprise}/teams/{team_slug}/organizations/remove` | `/enterprises/:enterprise_id/teams/:team_id/organizations/remove` | enterprise_team_organizations.rb:131 | missing | - |
| POST | `/enterprises/{enterprise}/teams` | `/enterprises/:enterprise_id/teams` | enterprise_teams.rb:13 | missing | - |
| GET | `/enterprises/{enterprise}/teams` | `/enterprises/:enterprise_id/teams` | enterprise_teams.rb:82 | missing | - |
| GET | `/enterprises/{enterprise}/teams/{team_slug}` | `/enterprises/:enterprise_id/teams/:team_id` | enterprise_teams.rb:104 | missing | - |
| DELETE | `/enterprises/{enterprise}/teams/{team_slug}` | `/enterprises/:enterprise_id/teams/:team_id` | enterprise_teams.rb:128 | missing | - |
| PATCH | `/enterprises/{enterprise}/teams/{team_slug}` | `/enterprises/:enterprise_id/teams/:team_id` | enterprise_teams.rb:154 | missing | - |
| GET | `/enterprises/{enterprise}/credentials` | `/enterprises/:enterprise_id/credentials` | enterprise_token_inventory.rb:24 | missing | - |
| GET | `/enterprises/{enterprise}/credentials/:inventory_id` | `/enterprises/:enterprise_id/credentials/:inventory_id` | enterprise_token_inventory.rb:65 | missing | - |
| POST | `/enterprises/{enterprise}/credentials/exports` | `/enterprises/:enterprise_id/credentials/exports` | enterprise_token_inventory.rb:95 | missing | - |
| GET | `/enterprises/{enterprise}/credentials/exports/:export_id` | `/enterprises/:enterprise_id/credentials/exports/:export_id` | enterprise_token_inventory.rb:115 | missing | - |
| GET | `/scim/v2/enterprises/{enterprise}/Users` | `/scim/v2/enterprises/:enterprise_id/Users` | enterprise_users_scim.rb:18 | missing | - |
| GET | `/scim/v2/enterprises/{enterprise}/Users/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` | enterprise_users_scim.rb:66 | missing | - |
| POST | `/scim/v2/enterprises/{enterprise}/Users` | `/scim/v2/enterprises/:enterprise_id/Users` | enterprise_users_scim.rb:98 | missing | - |
| PUT | `/scim/v2/enterprises/{enterprise}/Users/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` | enterprise_users_scim.rb:186 | missing | - |
| PATCH | `/scim/v2/enterprises/{enterprise}/Users/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` | enterprise_users_scim.rb:269 | missing | - |
| DELETE | `/scim/v2/enterprises/{enterprise}/Users/:external_identity_guid` | `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` | enterprise_users_scim.rb:350 | missing | - |
| GET | `/scim/v2/organizations/{org}/Users` | `/scim/v2/organizations/:organization_id/Users` | organizations_scim.rb:18 | missing | - |
| GET | `/scim/v2/organizations/{org}/Users/:external_identity_guid` | `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` | organizations_scim.rb:51 | missing | - |
| POST | `/scim/v2/organizations/{org}/Users` | `/scim/v2/organizations/:organization_id/Users` | organizations_scim.rb:68 | missing | - |
| PUT | `/scim/v2/organizations/{org}/Users/:external_identity_guid` | `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` | organizations_scim.rb:121 | missing | - |
| PATCH | `/scim/v2/organizations/{org}/Users/:external_identity_guid` | `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` | organizations_scim.rb:170 | missing | - |
| DELETE | `/scim/v2/organizations/{org}/Users/:external_identity_guid` | `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` | organizations_scim.rb:239 | missing | - |
| GET | `same` | `/staff/audit_log/` | staff/audit_log.rb:10 | missing | - |
| POST | `same` | `/staff/code_quality_trial/enterprises/:enterprise` | staff/code_quality_trials.rb:23 | missing | - |
| GET | `same` | `/staff/code_quality_trial/enterprises/:enterprise` | staff/code_quality_trials.rb:30 | missing | - |
| PATCH | `same` | `/staff/code_quality_trial/enterprises/:enterprise` | staff/code_quality_trials.rb:40 | missing | - |
| DELETE | `same` | `/staff/code_quality_trial/enterprises/:enterprise` | staff/code_quality_trials.rb:50 | missing | - |
| POST | `same` | `/staff/code_quality_trial/organizations/:org` | staff/code_quality_trials.rb:60 | missing | - |
| GET | `same` | `/staff/code_quality_trial/organizations/:org` | staff/code_quality_trials.rb:67 | missing | - |
| PATCH | `same` | `/staff/code_quality_trial/organizations/:org` | staff/code_quality_trials.rb:77 | missing | - |
| DELETE | `same` | `/staff/code_quality_trial/organizations/:org` | staff/code_quality_trials.rb:87 | missing | - |
| POST | `same` | `/staff/code_security_trial/enterprises/:enterprise` | staff/code_security_trials.rb:15 | missing | - |
| GET | `same` | `/staff/code_security_trial/enterprises/:enterprise` | staff/code_security_trials.rb:22 | missing | - |
| DELETE | `same` | `/staff/code_security_trial/enterprises/:enterprise` | staff/code_security_trials.rb:32 | missing | - |
| PATCH | `same` | `/staff/code_security_trial/enterprises/:enterprise` | staff/code_security_trials.rb:42 | missing | - |
| POST | `same` | `/staff/code_security_trial/organizations/:org` | staff/code_security_trials.rb:52 | missing | - |
| GET | `same` | `/staff/code_security_trial/organizations/:org` | staff/code_security_trials.rb:59 | missing | - |
| DELETE | `same` | `/staff/code_security_trial/organizations/:org` | staff/code_security_trials.rb:69 | missing | - |
| PATCH | `same` | `/staff/code_security_trial/organizations/:org` | staff/code_security_trials.rb:79 | missing | - |
| GET | `same` | `/staff/emails/:email` | staff/emails.rb:7 | missing | - |
| GET | `/staff/users/{username}/emails` | `/staff/user/:user_id/emails` | staff/emails.rb:18 | missing | - |
| POST | `same` | `/staff/enterprises/emu/validate` | staff/enterprises.rb:12 | missing | - |
| POST | `same` | `/staff/enterprises/classic/validate` | staff/enterprises.rb:30 | missing | - |
| POST | `same` | `/staff/enterprises/classic/create` | staff/enterprises.rb:48 | missing | - |
| POST | `same` | `/staff/enterprises/emu/create` | staff/enterprises.rb:88 | missing | - |
| POST | `same` | `/staff/enterprises/emu/:slug/first-admin` | staff/enterprises.rb:127 | missing | - |
| POST | `same` | `/staff/enterprises/classic/:slug/first-admin` | staff/enterprises.rb:159 | missing | - |
| POST | `same` | `/staff/enterprises/emu/:slug/reset-first-admin` | staff/enterprises.rb:209 | missing | - |
| POST | `same` | `/staff/enterprises/classic/:slug/reset-first-admin` | staff/enterprises.rb:231 | missing | - |
| GET | `same` | `/staff/stafftools/accesses` | staff/entitlements.rb:11 | missing | - |
| PUT | `same` | `/staff/stafftools/accesses` | staff/entitlements.rb:18 | missing | - |
| PUT | `same` | `/staff/stafftools/accesses/:username` | staff/entitlements.rb:35 | missing | - |
| DELETE | `same` | `/staff/stafftools/accesses/:username` | staff/entitlements.rb:52 | missing | - |
| GET | `same` | `/staff/stafftools/roles` | staff/entitlements.rb:63 | missing | - |
| GET | `same` | `/staff/stafftools/roles/:rolename/accesses` | staff/entitlements.rb:69 | missing | - |
| PUT | `same` | `/staff/stafftools/roles/:rolename/accesses` | staff/entitlements.rb:80 | missing | - |
| PUT | `same` | `/staff/stafftools/roles/:rolename/accesses/:username` | staff/entitlements.rb:100 | missing | - |
| DELETE | `same` | `/staff/stafftools/roles/:rolename/accesses/:username` | staff/entitlements.rb:120 | missing | - |
| POST | `same` | `/staff/ghas_trial/enterprises/:enterprise_id` | staff/ghas_trials.rb:11 | missing | - |
| DELETE | `same` | `/staff/ghas_trial/enterprises/:enterprise_id` | staff/ghas_trials.rb:31 | missing | - |
| PATCH | `same` | `/staff/ghas_trial/enterprises/:enterprise_id` | staff/ghas_trials.rb:43 | missing | - |
| GET | `same` | `/staff/ghas_trial/enterprises/:enterprise_id` | staff/ghas_trials.rb:58 | missing | - |
| POST | `same` | `/staff/ghas_trial/organizations/:organization_id` | staff/ghas_trials.rb:66 | missing | - |
| DELETE | `same` | `/staff/ghas_trial/organizations/:organization_id` | staff/ghas_trials.rb:89 | missing | - |
| PATCH | `same` | `/staff/ghas_trial/organizations/:organization_id` | staff/ghas_trials.rb:105 | missing | - |
| GET | `same` | `/staff/ghas_trial/organizations/:organization_id` | staff/ghas_trials.rb:123 | missing | - |
| GET | `same` | `/staff/ghas_unbundle_transitions/:business_slug` | staff/ghas_unbundle_transitions.rb:9 | missing | - |
| POST | `same` | `/staff/ghas_unbundle_transitions/:business_slug` | staff/ghas_unbundle_transitions.rb:21 | missing | - |
| PATCH | `same` | `/staff/ghas_unbundle_transitions/:business_slug` | staff/ghas_unbundle_transitions.rb:55 | missing | - |
| GET | `same` | `/staff/licensing_model_transitions/:business_slug` | staff/licensing_model_transitions.rb:9 | missing | - |
| POST | `same` | `/staff/licensing_model_transitions/:business_slug` | staff/licensing_model_transitions.rb:25 | missing | - |
| PATCH | `same` | `/staff/licensing_model_transitions/:business_slug` | staff/licensing_model_transitions.rb:67 | missing | - |
| GET | `same` | `/staff/repos/:user/:repo/pages/builds/latest` | staff/repositories.rb:8 | missing | - |
| GET | `same` | `/staff/repos/:user/:repo/pages` | staff/repositories.rb:20 | missing | - |
| POST | `same` | `/staff/repos/:user/:repo/pages/builds` | staff/repositories.rb:31 | missing | - |
| POST | `same` | `/staff/secret_protection_trial/enterprises/:enterprise` | staff/secret_protection_trials.rb:15 | missing | - |
| GET | `same` | `/staff/secret_protection_trial/enterprises/:enterprise` | staff/secret_protection_trials.rb:22 | missing | - |
| PATCH | `same` | `/staff/secret_protection_trial/enterprises/:enterprise` | staff/secret_protection_trials.rb:32 | missing | - |
| DELETE | `same` | `/staff/secret_protection_trial/enterprises/:enterprise` | staff/secret_protection_trials.rb:42 | missing | - |
| POST | `same` | `/staff/secret_protection_trial/organizations/:org` | staff/secret_protection_trials.rb:52 | missing | - |
| GET | `same` | `/staff/secret_protection_trial/organizations/:org` | staff/secret_protection_trials.rb:59 | missing | - |
| PATCH | `same` | `/staff/secret_protection_trial/organizations/:org` | staff/secret_protection_trials.rb:69 | missing | - |
| DELETE | `same` | `/staff/secret_protection_trial/organizations/:org` | staff/secret_protection_trials.rb:79 | missing | - |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### enterprise/migrations.rb (19 missing)

- POST `/enterprise/migration/create` (enterprise/migrations.rb:53), op `enterprise-admin/migration-create`, access `standard_authorization`, statuses 201/404
- GET `/enterprise/migration/list` (enterprise/migrations.rb:103), op `enterprise-admin/migration-list`, access `standard_authorization`, statuses 200/400/404
- GET `/enterprise/migration/quota` (enterprise/migrations.rb:142), op `enterprise-admin/migration-quota`, access `standard_authorization`, statuses 200/404
- GET `/enterprise/migration/:migration_id/status` (enterprise/migrations.rb:172), op `enterprise-admin/migration-status`, access `standard_authorization`, statuses 200/404
- POST `/enterprise/migration/:migration_id/abort` (enterprise/migrations.rb:202), op `enterprise-admin/migration-abort`, access `standard_authorization`, statuses 204/404
- POST `/enterprise/migration/:migration_id/pause` (enterprise/migrations.rb:234), op `enterprise-admin/migration-pause`, access `standard_authorization`, statuses 204/404
- POST `/enterprise/migration/:migration_id/resume` (enterprise/migrations.rb:266), op `enterprise-admin/migration-resume`, access `standard_authorization`, statuses 204/404
- POST `/enterprise/migration/events` (enterprise/migrations.rb:298), op `enterprise-admin/migration-events`, access `standard_authorization`, statuses 202/404
- POST `/enterprise/migration/resources` (enterprise/migrations.rb:347), op `enterprise-admin/migration-resources`, access `standard_authorization`, statuses 202/404
- POST `/enterprise/migration/create-signed-upload-url` (enterprise/migrations.rb:399), op `enterprise-admin/migration-create-signed-upload-url`, access `standard_authorization`, statuses 404
- POST `/enterprise/migration/:migration_id/mark-all-resources-sent` (enterprise/migrations.rb:430), op `enterprise-admin/migration-mark-all-resources-sent`, access `standard_authorization`, statuses 204/404
- GET `/enterprise/migration/:migration_id/nodes` (enterprise/migrations.rb:462), op `enterprise-admin/migration-list-migration-nodes`, access `standard_authorization`, statuses 404
- POST `/enterprise/migration/:migration_id/reports` (enterprise/migrations.rb:497), op `enterprise-admin/migration-create-report`, access `standard_authorization`, statuses 202/404
- GET `/enterprise/migration/:migration_id/reports/status` (enterprise/migrations.rb:528), op `enterprise-admin/migration-get-report-status`, access `standard_authorization`, statuses 404
- GET `/enterprise/migration/:migration_id/reports/url` (enterprise/migrations.rb:557), op `enterprise-admin/migration-get-report-url`, access `standard_authorization`, statuses 404
- POST `/enterprise/migration/:migration_id/update-repository-state` (enterprise/migrations.rb:592), op `enterprise-admin/migration-update-repository-state`, access `standard_authorization`, statuses 204/404
- POST `/enterprise/migration/:migration_id/mark-repository-locked` (enterprise/migrations.rb:626), op `enterprise-admin/migration-mark-repository-locked`, access `standard_authorization`, statuses 204/404
- POST `/enterprise/migration/:migration_id/report-git-sync` (enterprise/migrations.rb:658), op `enterprise-admin/migration-report-git-sync`, access `standard_authorization`, statuses 204/404/500
- POST `/enterprise/migration/:migration_id/update-destination-repository-state` (enterprise/migrations.rb:711), op `enterprise-admin/migration-update-destination-repository-state`, access `standard_authorization`, statuses 204/404/422

  Side effects in this group: metric `GitVault.dogstats.distribution` (x2), metric `GitVault.dogstats.increment` (x1)
  Flags/conditions: `multi_tenant_enterprise?`

### enterprise_installation.rb (12 missing)

- POST `/enterprise-installation` (enterprise_installation.rb:14), op `:internal`, access `enterprise_installation_create`, statuses 201
- PUT `/enterprise-installation` (enterprise_installation.rb:37), op `:internal`, access `enterprise_installation`, statuses 200
- DELETE `/enterprise-installation` (enterprise_installation.rb:58), op `:internal`, access `enterprise_installation`, statuses 202
- GET `/enterprise-installation/application` (enterprise_installation.rb:71), op `:internal`, access `enterprise_installation`, statuses 200
- POST `/enterprise-installation/contributions` (enterprise_installation.rb:109), op `:internal`, access `external_contributions`, statuses 201
- DELETE `/enterprise-installation/user/contributions` (enterprise_installation.rb:132), op `:internal`, access `external_contributions`, statuses 204
- DELETE `/enterprise-installation/contributions` (enterprise_installation.rb:146), op `:internal`, access `enterprise_installation`, statuses 204
- POST `/enterprise-installation/permissions` (enterprise_installation.rb:160), op `:internal`, access `enterprise_installation`, statuses 201/422
- POST `/enterprise-installation/usage-metrics` (enterprise_installation.rb:179), op `:internal`, access `enterprise_usage_metrics`, statuses 204
- POST `/enterprise-installation/usage_metrics` (enterprise_installation.rb:228), op `:internal`, access `enterprise_usage_metrics`, statuses 204
- GET `/enterprise-installation/vulnerabilities` (enterprise_installation.rb:286), op `:internal`, access `enterprise_vulnerabilities`, statuses 200
- GET `/enterprise-installation/:enterprise_or_org/server-statistics` (enterprise_installation.rb:314), op `enterprise-admin/get-server-statistics`, statuses 200/404/422/500

  Side effects in this group: metric `GitVault.dogstats.increment` (x5), instrument `ghe_usage_metrics.event` (x2), hydro event `ghe_usage_metrics.event` (x2), metric `GitVault.dogstats.time` (x2), job `DestroyEnterpriseInstallationJob` (x1), metric `GitVault.dogstats.gauge` (x1)
  Common guards: `require_enterprise_installation!`, `require_user!`, `require_and_store_valid_login!`
  Flags/conditions: `multi_tenant_enterprise?`

### enterprise/stats.rb (11 missing)

- GET `/enterprise/stats/all` (enterprise/stats.rb:36), op `enterprise-admin/get-all-stats`, access `enterprise`
- GET `/enterprise/stats/repos` (enterprise/stats.rb:58), op `enterprise-admin/get-repo-stats`, access `enterprise`
- GET `/enterprise/stats/hooks` (enterprise/stats.rb:69), op `enterprise-admin/get-hooks-stats`, access `enterprise`
- GET `/enterprise/stats/pages` (enterprise/stats.rb:80), op `enterprise-admin/get-pages-stats`, access `enterprise`
- GET `/enterprise/stats/orgs` (enterprise/stats.rb:91), op `enterprise-admin/get-org-stats`, access `enterprise`
- GET `/enterprise/stats/users` (enterprise/stats.rb:102), op `enterprise-admin/get-user-stats`, access `enterprise`
- GET `/enterprise/stats/pulls` (enterprise/stats.rb:113), op `enterprise-admin/get-pull-request-stats`, access `enterprise`
- GET `/enterprise/stats/issues` (enterprise/stats.rb:124), op `enterprise-admin/get-issue-stats`, access `enterprise`
- GET `/enterprise/stats/milestones` (enterprise/stats.rb:135), op `enterprise-admin/get-milestone-stats`, access `enterprise`
- GET `/enterprise/stats/gists` (enterprise/stats.rb:146), op `enterprise-admin/get-gist-stats`, access `enterprise`
- GET `/enterprise/stats/comments` (enterprise/stats.rb:157), op `enterprise-admin/get-comment-stats`, access `enterprise`

  Side effects in this group: none called directly in handler bodies.

### enterprise/live_migrations.rb (9 missing)

- GET `/enterprise/live-migrations` (enterprise/live_migrations.rb:79), op `None`, access `standard_authorization`, statuses 200
- POST `/enterprise/live-migrations` (enterprise/live_migrations.rb:116), op `None`, access `standard_authorization`, statuses 201
- GET `/enterprise/live-migrations/:migration_id` (enterprise/live_migrations.rb:171), op `None`, access `standard_authorization`, statuses 200
- POST `/enterprise/live-migrations/:migration_id/start` (enterprise/live_migrations.rb:220), op `None`, access `standard_authorization`, statuses 204
- POST `/enterprise/live-migrations/:migration_id/pause` (enterprise/live_migrations.rb:275), op `None`, access `standard_authorization`, statuses 204
- POST `/enterprise/live-migrations/:migration_id/resume` (enterprise/live_migrations.rb:328), op `None`, access `standard_authorization`, statuses 204
- POST `/enterprise/live-migrations/:migration_id/cancel` (enterprise/live_migrations.rb:367), op `None`, access `standard_authorization`, statuses 204
- POST `/enterprise/live-migrations/:migration_id/cutover` (enterprise/live_migrations.rb:407), op `None`, access `standard_authorization`, statuses 204
- POST `/enterprise/live-migrations/:migration_id/revert-cutover` (enterprise/live_migrations.rb:460), op `None`, access `standard_authorization`, statuses 200

  Side effects in this group: none called directly in handler bodies.
  Common guards: `reject_client_enterprise_id!`

### enterprise_apps.rb (9 missing)

- GET `/enterprises/:enterprise_id/apps/installable_organizations` (enterprise_apps.rb:5), op `enterprise-apps/installable-organizations`, access `list_installable_enterprise_organizations`, statuses 200
- GET `/enterprises/:enterprise_id/apps/organizations/:org/installations` (enterprise_apps.rb:18), op `enterprise-apps/organization-installations`, access `list_enterprise_organization_installations`, statuses 200/404
- GET `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories` (enterprise_apps.rb:42), op `enterprise-apps/organization-installation-repositories`, access `list_enterprise_organization_installation_repositories`, statuses 200/404
- POST `/enterprises/:enterprise_id/apps/organizations/:org/installations` (enterprise_apps.rb:61), op `enterprise-apps/create-installation`, access `install_for_enterprise_organizations`, statuses 200/201/400/404/422
- GET `/enterprises/:enterprise_id/apps/installable_organizations/:org/accessible_repositories` (enterprise_apps.rb:146), op `enterprise-apps/installable-organization-accessible-repositories`, access `list_installable_enterprise_organization_accessible_repositories`, statuses 200/404
- PATCH `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories/add` (enterprise_apps.rb:162), op `enterprise-apps/grant-repository-access-to-installation`, access `update_enterprise_organization_installation_repositories`, statuses 200/400/404/422
- PATCH `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories/remove` (enterprise_apps.rb:209), op `enterprise-apps/remove-repository-access-to-installation`, access `update_enterprise_organization_installation_repositories`, statuses 200/400/404/422
- PATCH `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id/repositories` (enterprise_apps.rb:260), op `enterprise-apps/change-installation-repository-access-selection`, access `update_enterprise_organization_installation_repositories`, statuses 200/400/404/422
- DELETE `/enterprises/:enterprise_id/apps/organizations/:org/installations/:installation_id` (enterprise_apps.rb:304), op `enterprise-apps/delete-installation`, access `uninstall_for_enterprise_organizations`, statuses 204/400/404

  Side effects in this group: none called directly in handler bodies.

### enterprise_code_security_configurations.rb (9 missing)

- GET `/enterprises/:enterprise_id/code-security/configurations/defaults` (enterprise_code_security_configurations.rb:13), op `code-security/get-default-configurations-for-enterprise`, access `read_enterprise_security_product_configurations`, statuses 200
- GET `/enterprises/:enterprise_id/code-security/configurations` (enterprise_code_security_configurations.rb:35), op `code-security/get-configurations-for-enterprise`, access `read_enterprise_security_product_configurations`, statuses 200
- GET `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` (enterprise_code_security_configurations.rb:52), op `code-security/get-single-configuration-for-enterprise`, access `read_enterprise_security_product_configurations`, statuses 200
- POST `/enterprises/:enterprise_id/code-security/configurations` (enterprise_code_security_configurations.rb:68), op `code-security/create-configuration-for-enterprise`, access `manage_enterprise_security_product_configurations`, statuses 201/400/422
- PATCH `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` (enterprise_code_security_configurations.rb:114), op `code-security/update-enterprise-configuration`, access `manage_enterprise_security_product_configurations`, statuses 200/400/409/422
- DELETE `/enterprises/:enterprise_id/code-security/configurations/:configuration_id` (enterprise_code_security_configurations.rb:186), op `code-security/delete-configuration-for-enterprise`, access `manage_enterprise_security_product_configurations`, statuses 204/400/404/409
- GET `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/repositories` (enterprise_code_security_configurations.rb:216), op `code-security/get-repositories-for-enterprise-configuration`, access `read_enterprise_security_product_configurations`, statuses 200/400
- PUT `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/defaults` (enterprise_code_security_configurations.rb:263), op `code-security/set-configuration-as-default-for-enterprise`, access `manage_enterprise_security_product_configurations`, statuses 200/422
- POST `/enterprises/:enterprise_id/code-security/configurations/:configuration_id/attach` (enterprise_code_security_configurations.rb:311), op `code-security/attach-enterprise-configuration`, access `manage_enterprise_security_product_configurations`, statuses 202

  Side effects in this group: job `EnterpriseSecurityConfigurationJob` (x2)
  Common guards: `forbid_message`
  Flags/conditions: `multi_tenant_enterprise?`

### staff/entitlements.rb (9 missing)

- GET `/staff/stafftools/accesses` (staff/entitlements.rb:11), op `:internal`, statuses 200
- PUT `/staff/stafftools/accesses` (staff/entitlements.rb:18), op `:internal`, statuses 202/422
- PUT `/staff/stafftools/accesses/:username` (staff/entitlements.rb:35), op `:internal`, statuses 200/404/422
- DELETE `/staff/stafftools/accesses/:username` (staff/entitlements.rb:52), op `:internal`, statuses 204/404
- GET `/staff/stafftools/roles` (staff/entitlements.rb:63), op `:internal`, statuses 200
- GET `/staff/stafftools/roles/:rolename/accesses` (staff/entitlements.rb:69), op `:internal`, statuses 200/404
- PUT `/staff/stafftools/roles/:rolename/accesses` (staff/entitlements.rb:80), op `:internal`, statuses 202/404/422
- PUT `/staff/stafftools/roles/:rolename/accesses/:username` (staff/entitlements.rb:100), op `:internal`, statuses 200/404/422
- DELETE `/staff/stafftools/roles/:rolename/accesses/:username` (staff/entitlements.rb:120), op `:internal`, statuses 204/404

  Side effects in this group: none called directly in handler bodies.

### admin/pre_receive_environments.rb (8 missing)

- GET `/admin/pre-receive-environments` (admin/pre_receive_environments.rb:7), op `enterprise-admin/list-pre-receive-environments`, statuses 200
- GET `/admin/pre-receive-environments/:pre_receive_environment_id` (admin/pre_receive_environments.rb:15), op `enterprise-admin/get-pre-receive-environment`, statuses 200
- POST `/admin/pre-receive-environments` (admin/pre_receive_environments.rb:22), op `enterprise-admin/create-pre-receive-environment`, statuses 201/422
- PATCH `/admin/pre-receive-environments/:pre_receive_environment_id` (admin/pre_receive_environments.rb:33), op `enterprise-admin/update-pre-receive-environment`
- POST `/admin/pre-receive-environments/:pre_receive_environment_id` (admin/pre_receive_environments.rb:39), op `:deprecated`
- GET `/admin/pre-receive-environments/:pre_receive_environment_id/downloads/latest` (admin/pre_receive_environments.rb:45), op `enterprise-admin/get-download-status-for-pre-receive-environment`, statuses 200
- POST `/admin/pre-receive-environments/:pre_receive_environment_id/downloads` (admin/pre_receive_environments.rb:52), op `enterprise-admin/start-pre-receive-environment-download`, statuses 202/422
- DELETE `/admin/pre-receive-environments/:pre_receive_environment_id` (admin/pre_receive_environments.rb:61), op `enterprise-admin/delete-pre-receive-environment`, statuses 204/422

  Side effects in this group: none called directly in handler bodies.

### enterprise_role_assignments.rb (8 missing)

- GET `/enterprises/:enterprise_id/enterprise-roles/:role_id/teams` (enterprise_role_assignments.rb:5), op `enterprise-admin/list-enterprise-role-teams`, access `standard_authorization`, statuses 200/404
- GET `/enterprises/:enterprise_id/enterprise-roles/:role_id/users` (enterprise_role_assignments.rb:34), op `enterprise-admin/list-enterprise-role-users`, access `standard_authorization`, statuses 200/404
- PUT `/enterprises/:enterprise_id/enterprise-roles/users/:username/:role_id` (enterprise_role_assignments.rb:57), op `enterprise-admin/assign-enterprise-role-to-user`, access `standard_authorization`, statuses 204/404/422
- PUT `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug/:role_id` (enterprise_role_assignments.rb:80), op `enterprise-admin/assign-team-to-enterprise-role`, access `standard_authorization`, statuses 204/404/422
- DELETE `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug/:role_id` (enterprise_role_assignments.rb:104), op `enterprise-admin/revoke-enterprise-role-team`, access `standard_authorization`, statuses 204/404/422
- DELETE `/enterprises/:enterprise_id/enterprise-roles/users/:username/:role_id` (enterprise_role_assignments.rb:128), op `enterprise-admin/remove-enterprise-user-role-assignment`, access `standard_authorization`, statuses 204/404/422
- DELETE `/enterprises/:enterprise_id/enterprise-roles/users/:username` (enterprise_role_assignments.rb:151), op `enterprise-admin/remove-all-enterprise-roles-from-user`, access `standard_authorization`, statuses 204/404/422
- DELETE `/enterprises/:enterprise_id/enterprise-roles/teams/:team_slug` (enterprise_role_assignments.rb:173), op `enterprise-admin/revoke-all-enterprise-roles-team`, access `standard_authorization`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.

### staff/code_quality_trials.rb (8 missing)

- POST `/staff/code_quality_trial/enterprises/:enterprise` (staff/code_quality_trials.rb:23), op `:internal`
- GET `/staff/code_quality_trial/enterprises/:enterprise` (staff/code_quality_trials.rb:30), op `:internal`
- PATCH `/staff/code_quality_trial/enterprises/:enterprise` (staff/code_quality_trials.rb:40), op `:internal`
- DELETE `/staff/code_quality_trial/enterprises/:enterprise` (staff/code_quality_trials.rb:50), op `:internal`
- POST `/staff/code_quality_trial/organizations/:org` (staff/code_quality_trials.rb:60), op `:internal`
- GET `/staff/code_quality_trial/organizations/:org` (staff/code_quality_trials.rb:67), op `:internal`
- PATCH `/staff/code_quality_trial/organizations/:org` (staff/code_quality_trials.rb:77), op `:internal`
- DELETE `/staff/code_quality_trial/organizations/:org` (staff/code_quality_trials.rb:87), op `:internal`

  Side effects in this group: none called directly in handler bodies.

### staff/code_security_trials.rb (8 missing)

- POST `/staff/code_security_trial/enterprises/:enterprise` (staff/code_security_trials.rb:15), op `:internal`
- GET `/staff/code_security_trial/enterprises/:enterprise` (staff/code_security_trials.rb:22), op `:internal`
- DELETE `/staff/code_security_trial/enterprises/:enterprise` (staff/code_security_trials.rb:32), op `:internal`
- PATCH `/staff/code_security_trial/enterprises/:enterprise` (staff/code_security_trials.rb:42), op `:internal`
- POST `/staff/code_security_trial/organizations/:org` (staff/code_security_trials.rb:52), op `:internal`
- GET `/staff/code_security_trial/organizations/:org` (staff/code_security_trials.rb:59), op `:internal`
- DELETE `/staff/code_security_trial/organizations/:org` (staff/code_security_trials.rb:69), op `:internal`
- PATCH `/staff/code_security_trial/organizations/:org` (staff/code_security_trials.rb:79), op `:internal`

  Side effects in this group: none called directly in handler bodies.

### staff/enterprises.rb (8 missing)

- POST `/staff/enterprises/emu/validate` (staff/enterprises.rb:12), op `:internal`, statuses 200/400
- POST `/staff/enterprises/classic/validate` (staff/enterprises.rb:30), op `:internal`, statuses 200/400
- POST `/staff/enterprises/classic/create` (staff/enterprises.rb:48), op `:internal`, statuses 201/400
- POST `/staff/enterprises/emu/create` (staff/enterprises.rb:88), op `:internal`, statuses 201/400
- POST `/staff/enterprises/emu/:slug/first-admin` (staff/enterprises.rb:127), op `:internal`, statuses 201/400/404
- POST `/staff/enterprises/classic/:slug/first-admin` (staff/enterprises.rb:159), op `:internal`, statuses 201/400/404
- POST `/staff/enterprises/emu/:slug/reset-first-admin` (staff/enterprises.rb:209), op `:internal`, statuses 201/400/404
- POST `/staff/enterprises/classic/:slug/reset-first-admin` (staff/enterprises.rb:231), op `:internal`, statuses 201/400/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `require_owners`

### staff/ghas_trials.rb (8 missing)

- POST `/staff/ghas_trial/enterprises/:enterprise_id` (staff/ghas_trials.rb:11), op `:internal`, statuses 201/400
- DELETE `/staff/ghas_trial/enterprises/:enterprise_id` (staff/ghas_trials.rb:31), op `:internal`, statuses 200/400
- PATCH `/staff/ghas_trial/enterprises/:enterprise_id` (staff/ghas_trials.rb:43), op `:internal`, statuses 200/400
- GET `/staff/ghas_trial/enterprises/:enterprise_id` (staff/ghas_trials.rb:58), op `:internal`, statuses 200
- POST `/staff/ghas_trial/organizations/:organization_id` (staff/ghas_trials.rb:66), op `:internal`, statuses 201/400
- DELETE `/staff/ghas_trial/organizations/:organization_id` (staff/ghas_trials.rb:89), op `:internal`, statuses 200/400
- PATCH `/staff/ghas_trial/organizations/:organization_id` (staff/ghas_trials.rb:105), op `:internal`, statuses 200/400
- GET `/staff/ghas_trial/organizations/:organization_id` (staff/ghas_trials.rb:123), op `:internal`, statuses 200/400

  Side effects in this group: none called directly in handler bodies.

### staff/secret_protection_trials.rb (8 missing)

- POST `/staff/secret_protection_trial/enterprises/:enterprise` (staff/secret_protection_trials.rb:15), op `:internal`
- GET `/staff/secret_protection_trial/enterprises/:enterprise` (staff/secret_protection_trials.rb:22), op `:internal`
- PATCH `/staff/secret_protection_trial/enterprises/:enterprise` (staff/secret_protection_trials.rb:32), op `:internal`
- DELETE `/staff/secret_protection_trial/enterprises/:enterprise` (staff/secret_protection_trials.rb:42), op `:internal`
- POST `/staff/secret_protection_trial/organizations/:org` (staff/secret_protection_trials.rb:52), op `:internal`
- GET `/staff/secret_protection_trial/organizations/:org` (staff/secret_protection_trials.rb:59), op `:internal`
- PATCH `/staff/secret_protection_trial/organizations/:org` (staff/secret_protection_trials.rb:69), op `:internal`
- DELETE `/staff/secret_protection_trial/organizations/:org` (staff/secret_protection_trials.rb:79), op `:internal`

  Side effects in this group: none called directly in handler bodies.

### admin/webhooks.rb (7 missing)

- GET `/admin/hooks` (admin/webhooks.rb:5), op `enterprise-admin/list-global-webhooks`, statuses 200
- GET `/admin/hooks/:hook_id` (admin/webhooks.rb:12), op `enterprise-admin/get-global-webhook`, statuses 200
- POST `/admin/hooks/:hook_id/pings` (admin/webhooks.rb:19), op `enterprise-admin/ping-global-webhook`, statuses 204
- POST `/admin/hooks` (admin/webhooks.rb:26), op `enterprise-admin/create-global-webhook`, statuses 201/422
- POST `/admin/hooks/:hook_id` (admin/webhooks.rb:44), op `enterprise-admin/update-global-webhook`, statuses 200/422
- PATCH `/admin/hooks/:hook_id` (admin/webhooks.rb:44), op `enterprise-admin/update-global-webhook`, statuses 200/422
- DELETE `/admin/hooks/:hook_id` (admin/webhooks.rb:62), op `enterprise-admin/delete-global-webhook`, statuses 204/422

  Side effects in this group: none called directly in handler bodies.

### enterprise/avatars.rb (7 missing)

- GET `/enterprise/avatars/u/e` (enterprise/avatars.rb:25), op `:internal`, access `authenticated_user`, statuses 404
- GET `/enterprise/avatars/u/:user_id` (enterprise/avatars.rb:38), op `:internal`, access `authenticated_user`
- GET `/enterprise/avatars/:login` (enterprise/avatars.rb:51), op `:internal`, access `authenticated_user`, statuses 422
- GET `/enterprise/avatars/oa/:app_id` (enterprise/avatars.rb:64), op `:internal`, access `authenticated_user`
- GET `/enterprise/avatars/in/:integration_id` (enterprise/avatars.rb:77), op `:internal`, access `authenticated_user`
- GET `/enterprise/avatars/t/:team_id` (enterprise/avatars.rb:90), op `:internal`, access `authenticated_user`
- GET `/enterprise/avatars/b/:business_id` (enterprise/avatars.rb:103), op `:internal`, access `authenticated_user`

  Side effects in this group: none called directly in handler bodies.

### enterprise/settings.rb (7 missing)

- GET `/enterprise/gitvault/environment` (enterprise/settings.rb:5), op `:we_forgot`, access `enterprise`
- GET `/enterprise/gitvault/action_mailer` (enterprise/settings.rb:23), op `:we_forgot`, access `enterprise`
- GET `/enterprise/settings/smtp` (enterprise/settings.rb:51), op `:we_forgot`, access `enterprise`
- GET `/enterprise/settings/license` (enterprise/settings.rb:72), op `enterprise-admin/get-license-information`, access `enterprise`
- GET `/enterprise/settings/auth` (enterprise/settings.rb:90), op `:we_forgot`, access `enterprise`
- GET `/enterprise/settings/ldap` (enterprise/settings.rb:114), op `:we_forgot`, access `enterprise`
- GET `/enterprise/settings/cas` (enterprise/settings.rb:127), op `:we_forgot`, access `enterprise`

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `ssl?`, `private_mode_enabled?`, `enterprise?`

### enterprise_team_memberships.rb (7 missing)

- GET `/enterprises/:enterprise_id/members/:username/teams` (enterprise_team_memberships.rb:13), op `enterprise-team-memberships/list-teams-for-user`, access `read_enterprise_teams`, statuses 200/404
- GET `/enterprises/:enterprise_id/teams/:team_id/memberships` (enterprise_team_memberships.rb:32), op `enterprise-team-memberships/list`, access `read_enterprise_teams`, statuses 200/404
- GET `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` (enterprise_team_memberships.rb:62), op `enterprise-team-memberships/get`, access `read_enterprise_teams`, statuses 200/404
- DELETE `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` (enterprise_team_memberships.rb:84), op `enterprise-team-memberships/remove`, access `manage_enterprise_teams`, statuses 204/404/422
- PUT `/enterprises/:enterprise_id/teams/:team_id/memberships/:username` (enterprise_team_memberships.rb:117), op `enterprise-team-memberships/add`, access `manage_enterprise_teams`, statuses 201/404/422
- POST `/enterprises/:enterprise_id/teams/:team_id/memberships/add` (enterprise_team_memberships.rb:143), op `enterprise-team-memberships/bulk-add`, access `manage_enterprise_teams`, statuses 404
- POST `/enterprises/:enterprise_id/teams/:team_id/memberships/remove` (enterprise_team_memberships.rb:155), op `enterprise-team-memberships/bulk-remove`, access `manage_enterprise_teams`, statuses 404

  Side effects in this group: none called directly in handler bodies.

### admin/pre_receive_hooks.rb (6 missing)

- GET `/admin/pre-receive-hooks` (admin/pre_receive_hooks.rb:6), op `enterprise-admin/list-pre-receive-hooks`, statuses 200
- GET `/admin/pre-receive-hooks/:pre_receive_hook_id` (admin/pre_receive_hooks.rb:14), op `enterprise-admin/get-pre-receive-hook`, statuses 200
- POST `/admin/pre-receive-hooks` (admin/pre_receive_hooks.rb:21), op `enterprise-admin/create-pre-receive-hook`, statuses 201/422
- PATCH `/admin/pre-receive-hooks/:pre_receive_hook_id` (admin/pre_receive_hooks.rb:31), op `enterprise-admin/update-pre-receive-hook`
- POST `/admin/pre-receive-hooks/:pre_receive_hook_id` (admin/pre_receive_hooks.rb:37), op `:deprecated`
- DELETE `/admin/pre-receive-hooks/:pre_receive_hook_id` (admin/pre_receive_hooks.rb:43), op `enterprise-admin/delete-pre-receive-hook`, statuses 204

  Side effects in this group: none called directly in handler bodies.

### admin/users_manager.rb (6 missing)

- POST `/admin/users` (admin/users_manager.rb:8), op `enterprise-admin/create-user`, statuses 201/404/422
- POST `/admin/user/:user_id/authorizations` (admin/users_manager.rb:34), op `enterprise-admin/create-impersonation-o-auth-token`, statuses 200/201/404/422
- DELETE `/admin/user/:user_id/authorizations` (admin/users_manager.rb:67), op `enterprise-admin/delete-impersonation-o-auth-token`, statuses 204/404
- PATCH `/admin/user/:user_id` (admin/users_manager.rb:84), op `enterprise-admin/update-username-for-user`
- POST `/admin/user/:user_id` (admin/users_manager.rb:90), op `:deprecated`
- DELETE `/admin/user/:user_id` (admin/users_manager.rb:96), op `enterprise-admin/delete-user`, statuses 204/403/404/422

  Side effects in this group: none called directly in handler bodies.

### audit_log/streams.rb (6 missing)

- GET `/enterprises/:enterprise_id/audit-log/streams` (audit_log/streams.rb:41), op `enterprise-admin/get-audit-log-streams`, access `list_audit_log_streams`, statuses 200/404
- GET `/enterprises/:enterprise_id/audit-log/stream-key` (audit_log/streams.rb:58), op `enterprise-admin/get-audit-log-stream-key`, access `get_audit_log_stream_key`, statuses 200/404
- GET `/enterprises/:enterprise_id/audit-log/streams/:stream_id` (audit_log/streams.rb:80), op `enterprise-admin/get-one-audit-log-stream`, access `list_audit_log_streams`, statuses 200/404
- DELETE `/enterprises/:enterprise_id/audit-log/streams/:stream_id` (audit_log/streams.rb:96), op `enterprise-admin/delete-audit-log-stream`, access `delete_audit_log_stream`, statuses 204/404
- PUT `/enterprises/:enterprise_id/audit-log/streams/:stream_id` (audit_log/streams.rb:114), op `enterprise-admin/update-audit-log-stream`, access `edit_audit_log_stream`, statuses 200/400/404/409/422
- POST `/enterprises/:enterprise_id/audit-log/streams` (audit_log/streams.rb:144), op `enterprise-admin/create-audit-log-stream`, access `create_audit_log_stream`, statuses 200/400/409/422

  Side effects in this group: audit `AuditLogStreamConfiguration.new` (x1), audit `audit_log_stream_configurations.build` (x1)
  Common guards: `check_sink`

### enterprise_credential_authorizations.rb (6 missing)

- POST `/enterprises/:enterprise_id/credential-authorizations` (enterprise_credential_authorizations.rb:10), op `enterprise-admin/grant-credential-authorizations`, access `grant_enterprise_credential_authorizations`, statuses 201/403/404/409/422
- DELETE `/enterprises/:enterprise_id/credential-authorizations` (enterprise_credential_authorizations.rb:58), op `enterprise-admin/revoke-delegated-credential-authorizations`, access `revoke_enterprise_delegated_credential_authorizations`, statuses 202/403/404
- POST `/enterprises/:enterprise_id/credential-authorizations/revoke-all` (enterprise_credential_authorizations.rb:92), op `enterprise-admin/revoke-all-credential-authorizations`, access `standard_authorization`, statuses 202/422
- POST `/enterprises/:enterprise_id/credential-authorizations/:username/revoke` (enterprise_credential_authorizations.rb:136), op `enterprise-admin/revoke-credential-authorizations-for-user`, access `standard_authorization`, statuses 202/404/422
- POST `/enterprises/:enterprise_id/credential-authorizations/revoke-credential-type` (enterprise_credential_authorizations.rb:199), op `enterprise-admin/revoke-credential-type-for-enterprise`, access `standard_authorization`, statuses 202/404/422
- POST `/enterprises/:enterprise_id/credential-authorizations/:username/revoke-credential-type` (enterprise_credential_authorizations.rb:256), op `enterprise-admin/revoke-credential-type-for-user`, access `standard_authorization`, statuses 202/404/422

  Side effects in this group: job `RevokeEnterpriseDelegatedCredentialAuthorizationsJob` (x1), job `RevokeEnterpriseCredentialAuthorizationsJob` (x1), job `RevokeUserCredentialAuthorizationsJob` (x1), job `RevokeEnterpriseSingleCredentialTypeJob` (x1), job `RevokeUserSingleCredentialTypeJob` (x1)

### enterprise_groups_scim.rb (6 missing)

- GET `/scim/v2/enterprises/:enterprise_id/Groups` (enterprise_groups_scim.rb:15), op `enterprise-admin/list-provisioned-groups-enterprise`, access `standard_authorization`, `v2_enterprise_scim_writer`
- GET `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` (enterprise_groups_scim.rb:56), op `enterprise-admin/get-provisioning-information-for-enterprise-group`, access `standard_authorization`, `v2_enterprise_scim_writer`
- PUT `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` (enterprise_groups_scim.rb:86), op `enterprise-admin/set-information-for-provisioned-enterprise-group`, access `standard_authorization`, `v2_enterprise_scim_writer`
- PATCH `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` (enterprise_groups_scim.rb:164), op `enterprise-admin/update-attribute-for-enterprise-group`, access `standard_authorization`, `v2_enterprise_scim_writer`
- POST `/scim/v2/enterprises/:enterprise_id/Groups` (enterprise_groups_scim.rb:296), op `enterprise-admin/provision-enterprise-group`, access `standard_authorization`, `v2_enterprise_scim_writer`, statuses 201/400
- DELETE `/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid` (enterprise_groups_scim.rb:374), op `enterprise-admin/delete-scim-group-from-enterprise`, access `standard_authorization`, `v2_enterprise_scim_writer`, statuses 204

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### enterprise_network_configurations.rb (6 missing)

- GET `/enterprises/:enterprise_id/network-configurations` (enterprise_network_configurations.rb:10), op `hosted-compute/list-network-configurations-for-enterprise`, access `read_enterprise_network_configurations`, statuses 200
- GET `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` (enterprise_network_configurations.rb:38), op `hosted-compute/get-network-configuration-for-enterprise`, access `read_enterprise_network_configurations`, statuses 200
- POST `/enterprises/:enterprise_id/network-configurations` (enterprise_network_configurations.rb:62), op `hosted-compute/create-network-configuration-for-enterprise`, access `write_enterprise_network_configurations`
- PATCH `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` (enterprise_network_configurations.rb:154), op `hosted-compute/update-network-configuration-for-enterprise`, access `write_enterprise_network_configurations`
- DELETE `/enterprises/:enterprise_id/network-configurations/:network_configuration_id` (enterprise_network_configurations.rb:296), op `hosted-compute/delete-network-configuration-from-enterprise`, access `write_enterprise_network_configurations`, statuses 204/422
- GET `/enterprises/:enterprise_id/network-settings/:network_settings_id` (enterprise_network_configurations.rb:335), op `hosted-compute/get-network-settings-for-enterprise`, access `read_enterprise_network_configurations`, statuses 200

  Side effects in this group: instrument `delete` (x1)

### enterprise_secret_scanning.rb (6 missing)

- GET `/enterprises/:enterprise_id/secret-scanning/alerts` (enterprise_secret_scanning.rb:11), op `secret-scanning/list-alerts-for-enterprise`, access `list_enterprise_secret_scanning_alerts`, statuses 200/400/422
- GET `/enterprises/:enterprise_id/secret-scanning/public-monitoring-alerts/:alert_number` (enterprise_secret_scanning.rb:151), op `secret-scanning/get-public-monitoring-alert-for-enterprise`, access `read_enterprise_public_monitoring_alerts`, statuses 400/404/500/503
- GET `/enterprises/:enterprise_id/secret-scanning/public-monitoring-alerts` (enterprise_secret_scanning.rb:194), op `secret-scanning/list-public-monitoring-alerts-for-enterprise`, access `read_enterprise_public_monitoring_alerts`, statuses 404/422/503
- GET `/enterprises/:enterprise_id/code_security_and_analysis` (enterprise_secret_scanning.rb:246), op `secret-scanning/get-security-analysis-settings-for-enterprise`, access `read_enterprise_code_security_and_analysis_settings`, statuses 200/404
- PATCH `/enterprises/:enterprise_id/code_security_and_analysis` (enterprise_secret_scanning.rb:265), op `secret-scanning/patch-security-analysis-settings-for-enterprise`, access `update_enterprise_code_security_and_analysis_settings_new_repos`, statuses 204/404/422
- POST `/enterprises/:enterprise_id/:security_feature/:enablement` (enterprise_secret_scanning.rb:332), op `secret-scanning/post-security-product-enablement-for-enterprise`, access `update_enterprise_security_product_enablement`, statuses 204/404/422

  Side effects in this group: metric `GitVault.dogstats.distribution_time` (x1)

### enterprise_team_organizations.rb (6 missing)

- GET `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` (enterprise_team_organizations.rb:9), op `enterprise-team-organizations/get-assignment`, access `read_enterprise_teams`, statuses 200/404
- GET `/enterprises/:enterprise_id/teams/:team_id/organizations` (enterprise_team_organizations.rb:27), op `enterprise-team-organizations/get-assignments`, access `read_enterprise_teams`, statuses 200
- DELETE `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` (enterprise_team_organizations.rb:41), op `enterprise-team-organizations/delete`, access `manage_enterprise_teams`, statuses 204/400/422
- PUT `/enterprises/:enterprise_id/teams/:team_id/organizations/:org` (enterprise_team_organizations.rb:60), op `enterprise-team-organizations/add`, access `manage_enterprise_teams`, statuses 201/400/422
- POST `/enterprises/:enterprise_id/teams/:team_id/organizations/add` (enterprise_team_organizations.rb:88), op `enterprise-team-organizations/bulk-add`, access `manage_enterprise_teams`, statuses 200/400/422
- POST `/enterprises/:enterprise_id/teams/:team_id/organizations/remove` (enterprise_team_organizations.rb:131), op `enterprise-team-organizations/bulk-remove`, access `manage_enterprise_teams`, statuses 204/400/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_enabled!`

### enterprise_users_scim.rb (6 missing)

- GET `/scim/v2/enterprises/:enterprise_id/Users` (enterprise_users_scim.rb:18), op `enterprise-admin/list-provisioned-identities-enterprise`, access `standard_authorization`, `v2_enterprise_scim_writer`
- GET `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` (enterprise_users_scim.rb:66), op `enterprise-admin/get-provisioning-information-for-enterprise-user`, access `standard_authorization`, `v2_enterprise_scim_writer`
- POST `/scim/v2/enterprises/:enterprise_id/Users` (enterprise_users_scim.rb:98), op `enterprise-admin/provision-enterprise-user`, access `standard_authorization`, `v2_enterprise_scim_writer`, statuses 201
- PUT `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` (enterprise_users_scim.rb:186), op `enterprise-admin/set-information-for-provisioned-enterprise-user`, access `standard_authorization`, `v2_enterprise_scim_writer`
- PATCH `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` (enterprise_users_scim.rb:269), op `enterprise-admin/update-attribute-for-enterprise-user`, access `standard_authorization`, `v2_enterprise_scim_writer`
- DELETE `/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid` (enterprise_users_scim.rb:350), op `enterprise-admin/delete-user-from-enterprise`, access `standard_authorization`, `v2_enterprise_scim_writer`, statuses 204

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### organizations_scim.rb (6 missing)

- GET `/scim/v2/organizations/:organization_id/Users` (organizations_scim.rb:18), op `scim/list-provisioned-identities`, access `org_scim_reader`
- GET `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` (organizations_scim.rb:51), op `scim/get-provisioning-information-for-user`, access `org_scim_reader`
- POST `/scim/v2/organizations/:organization_id/Users` (organizations_scim.rb:68), op `scim/provision-and-invite-user`, access `manage_org_users`, statuses 201
- PUT `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` (organizations_scim.rb:121), op `scim/set-information-for-provisioned-user`, access `manage_org_users`
- PATCH `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` (organizations_scim.rb:170), op `scim/update-attribute-for-user`, access `manage_org_users`
- DELETE `/scim/v2/organizations/:organization_id/Users/:external_identity_guid` (organizations_scim.rb:239), op `scim/delete-user-from-org`, access `manage_org_users`, statuses 204

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### enterprise_teams.rb (5 missing)

- POST `/enterprises/:enterprise_id/teams` (enterprise_teams.rb:13), op `enterprise-teams/create`, access `standard_authorization`, statuses 201/403/404/422
- GET `/enterprises/:enterprise_id/teams` (enterprise_teams.rb:82), op `enterprise-teams/list`, access `read_enterprise_teams`, statuses 200/404
- GET `/enterprises/:enterprise_id/teams/:team_id` (enterprise_teams.rb:104), op `enterprise-teams/get`, access `read_enterprise_teams`, statuses 200/404
- DELETE `/enterprises/:enterprise_id/teams/:team_id` (enterprise_teams.rb:128), op `enterprise-teams/delete`, access `manage_enterprise_teams`, statuses 204/404
- PATCH `/enterprises/:enterprise_id/teams/:team_id` (enterprise_teams.rb:154), op `enterprise-teams/update`, access `manage_enterprise_teams`, statuses 200/403/404/422

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `esm_enabled?`

### admin/ldap.rb (4 missing)

- PATCH `/admin/ldap/user/:user_id/mapping` (admin/ldap.rb:7), op `enterprise-admin/update-ldap-mapping-for-user`, statuses 200/404/422
- PATCH `/admin/ldap/teams/:team_id/mapping` (admin/ldap.rb:24), op `enterprise-admin/update-ldap-mapping-for-team`, statuses 200/404/422
- POST `/admin/ldap/user/:user_id/sync` (admin/ldap.rb:40), op `enterprise-admin/sync-ldap-mapping-for-user`, statuses 201/404
- POST `/admin/ldap/teams/:team_id/sync` (admin/ldap.rb:53), op `enterprise-admin/sync-ldap-mapping-for-team`, statuses 201/404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `ldap_sync_enabled?`

### enterprise/contractors.rb (4 missing)

- GET `/enterprise/contractors` (enterprise/contractors.rb:6), op `:experimental`, access `enterprise`, statuses 404
- PUT `/enterprise/contractors/:user_id` (enterprise/contractors.rb:37), op `:experimental`, access `enterprise`, statuses 204/404/507
- DELETE `/enterprise/contractors/:user_id` (enterprise/contractors.rb:61), op `:experimental`, access `enterprise`, statuses 204/404
- GET `/enterprise/contractors/:user_id` (enterprise/contractors.rb:81), op `:experimental`, access `enterprise`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `restrict_contractors_from_default_access_to_internal_repos?`

### enterprise_licensing.rb (4 missing)

- GET `/enterprises/:enterprise_id/consumed-licenses` (enterprise_licensing.rb:9), op `enterprise-admin/get-consumed-licenses`, access `read_licensing`, statuses 200
- GET `/enterprises/:enterprise_id/visual-studio-subscriptions` (enterprise_licensing.rb:24), op `enterprise-admin/list-vss`, access `standard_authorization`, statuses 200
- PUT `/enterprises/:enterprise_id/visual-studio-subscriptions/:visual_studio_subscription_id` (enterprise_licensing.rb:44), op `enterprise-admin/update-vss-manual-match`, access `standard_authorization`, statuses 200/404/422
- DELETE `/enterprises/:enterprise_id/visual-studio-subscriptions/:visual_studio_subscription_id` (enterprise_licensing.rb:94), op `enterprise-admin/delete-vss-manual-match`, access `standard_authorization`, statuses 200/404/422

  Side effects in this group: none called directly in handler bodies.

### enterprise_token_inventory.rb (4 missing)

- GET `/enterprises/:enterprise_id/credentials` (enterprise_token_inventory.rb:24), op `enterprise-admin/list-enterprise-token-inventory`, access `standard_authorization`, statuses 422
- GET `/enterprises/:enterprise_id/credentials/:inventory_id` (enterprise_token_inventory.rb:65), op `enterprise-admin/get-enterprise-token-inventory-item`, access `standard_authorization`, statuses 200/404
- POST `/enterprises/:enterprise_id/credentials/exports` (enterprise_token_inventory.rb:95), op `enterprise-admin/create-enterprise-token-inventory-export`, access `standard_authorization`, statuses 202/429
- GET `/enterprises/:enterprise_id/credentials/exports/:export_id` (enterprise_token_inventory.rb:115), op `enterprise-admin/get-enterprise-token-inventory-export`, access `standard_authorization`

  Side effects in this group: metric `GitVault.dogstats.increment` (x2), instrument `enterprise` (x1)

### admin/orgs_manager.rb (3 missing)

- POST `/admin/organizations` (admin/orgs_manager.rb:6), op `enterprise-admin/create-org`, statuses 201/422
- PATCH `/admin/organization/:org_id` (admin/orgs_manager.rb:36), op `enterprise-admin/update-org-name`
- POST `/admin/organization/:org_id` (admin/orgs_manager.rb:42), op `:deprecated`

  Side effects in this group: none called directly in handler bodies.

### announcement_banners.rb (3 missing)

- GET `/enterprises/:enterprise_id/announcement` (announcement_banners.rb:97), op `announcement-banners/get-announcement-banner-for-enterprise`, access `read_announcement_banner`, statuses 404
- PATCH `/enterprises/:enterprise_id/announcement` (announcement_banners.rb:111), op `announcement-banners/set-announcement-banner-for-enterprise`, access `write_announcement_banner`, statuses 404
- DELETE `/enterprises/:enterprise_id/announcement` (announcement_banners.rb:125), op `announcement-banners/remove-announcement-banner-for-enterprise`, access `write_announcement_banner`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Flags/conditions: `enterprise?`

### business_enterprise_installation_user_accounts_uploads.rb (3 missing)

- GET `/businesses/:business_id/user-accounts-uploads/:upload_id` (business_enterprise_installation_user_accounts_uploads.rb:26), op `:internal`, access `write_business_enterprise_installation_user_accounts`, statuses 200
- PATCH `/businesses/:business_id/user-accounts-uploads/:upload_id` (business_enterprise_installation_user_accounts_uploads.rb:41), op `:internal`, access `write_business_enterprise_installation_user_accounts`, statuses 201/422
- PATCH `/businesses/:business_id/user-accounts-uploads/:upload_id/sync` (business_enterprise_installation_user_accounts_uploads.rb:69), op `:internal`, access `write_business_enterprise_installation_user_accounts`, statuses 202/422

  Side effects in this group: none called directly in handler bodies.
  Common guards: `require_enterprise_installation!`

### enterprise/announcement.rb (3 missing)

- GET `/enterprise/announcement` (enterprise/announcement.rb:11), op `enterprise-admin/get-announcement`, access `enterprise`, statuses 200
- PATCH `/enterprise/announcement` (enterprise/announcement.rb:28), op `enterprise-admin/set-announcement`, access `enterprise`, statuses 200/400
- DELETE `/enterprise/announcement` (enterprise/announcement.rb:55), op `enterprise-admin/remove-announcement`, access `enterprise`, statuses 204

  Side effects in this group: none called directly in handler bodies.

### enterprise_dependabot_repository_access.rb (3 missing)

- GET `/enterprises/:enterprise_id/dependabot/repository-access` (enterprise_dependabot_repository_access.rb:5), op `dependabot/repository-access-for-enterprise`, access `read_enterprise_code_security_and_analysis_settings`, statuses 200/404/503
- PATCH `/enterprises/:enterprise_id/dependabot/repository-access` (enterprise_dependabot_repository_access.rb:29), op `dependabot/update-repository-access-for-enterprise`, access `update_enterprise_code_security_and_analysis_settings_new_repos`, statuses 204/404/422/503
- PUT `/enterprises/:enterprise_id/dependabot/repository-access/default-level` (enterprise_dependabot_repository_access.rb:73), op `dependabot/set-repository-access-default-level-for-enterprise`, access `update_enterprise_code_security_and_analysis_settings_new_repos`, statuses 204/404

  Side effects in this group: none called directly in handler bodies.

### staff/ghas_unbundle_transitions.rb (3 missing)

- GET `/staff/ghas_unbundle_transitions/:business_slug` (staff/ghas_unbundle_transitions.rb:9), op `:internal`, statuses 200/422
- POST `/staff/ghas_unbundle_transitions/:business_slug` (staff/ghas_unbundle_transitions.rb:21), op `:internal`, statuses 200/422
- PATCH `/staff/ghas_unbundle_transitions/:business_slug` (staff/ghas_unbundle_transitions.rb:55), op `:internal`, statuses 200/422

  Side effects in this group: none called directly in handler bodies.

### staff/licensing_model_transitions.rb (3 missing)

- GET `/staff/licensing_model_transitions/:business_slug` (staff/licensing_model_transitions.rb:9), op `:internal`, statuses 200/422
- POST `/staff/licensing_model_transitions/:business_slug` (staff/licensing_model_transitions.rb:25), op `:internal`, statuses 200/422
- PATCH `/staff/licensing_model_transitions/:business_slug` (staff/licensing_model_transitions.rb:67), op `:internal`, statuses 200/422

  Side effects in this group: none called directly in handler bodies.

### staff/repositories.rb (3 missing)

- GET `/staff/repos/:user/:repo/pages/builds/latest` (staff/repositories.rb:8), op `:internal`, statuses 200/404
- GET `/staff/repos/:user/:repo/pages` (staff/repositories.rb:20), op `:internal`, statuses 200/404
- POST `/staff/repos/:user/:repo/pages/builds` (staff/repositories.rb:31), op `:internal`, statuses 201/202/403/404

  Side effects in this group: none called directly in handler bodies.

### admin/keys.rb (2 missing)

- GET `/admin/keys` (admin/keys.rb:6), op `enterprise-admin/list-public-keys`, statuses 200
- DELETE `/admin/keys/:key_id` (admin/keys.rb:15), op `enterprise-admin/delete-public-key`, statuses 204

  Side effects in this group: none called directly in handler bodies.

### admin/tokens.rb (2 missing)

- GET `/admin/tokens` (admin/tokens.rb:7), op `enterprise-admin/list-personal-access-tokens`, statuses 200
- DELETE `/admin/tokens/:token_id` (admin/tokens.rb:23), op `enterprise-admin/delete-personal-access-token`, statuses 204/403

  Side effects in this group: none called directly in handler bodies.

### enterprise_access_restrictions.rb (2 missing)

- POST `/enterprises/:enterprise_id/access-restrictions/enable` (enterprise_access_restrictions.rb:8), op `enterprise-admin/enable-access-restrictions`, access `enterprise_access_restrictions`, statuses 200/400
- POST `/enterprises/:enterprise_id/access-restrictions/disable` (enterprise_access_restrictions.rb:31), op `enterprise-admin/disable-access-restrictions`, access `enterprise_access_restrictions`, statuses 200/400

  Side effects in this group: none called directly in handler bodies.
  Common guards: `forbid_message`

### enterprise_advanced_security.rb (2 missing)

- PUT `/enterprises/:enterprise_id/advanced-security/permissions/organizations/:organization_id` (enterprise_advanced_security.rb:5), op `:internal`, access `write_advanced_security_admin_enterprise`, statuses 204/422
- DELETE `/enterprises/:enterprise_id/advanced-security/permissions/organizations/:organization_id` (enterprise_advanced_security.rb:35), op `:internal`, access `write_advanced_security_admin_enterprise`, statuses 204

  Side effects in this group: none called directly in handler bodies.
  Common guards: `check_enabled!`, `check_permissions_selected!`

### enterprise_custom_enterprise_roles.rb (2 missing)

- GET `/enterprises/:enterprise_id/enterprise-roles` (enterprise_custom_enterprise_roles.rb:5), op `enterprise-admin/list-enterprise-roles`, access `standard_authorization`, statuses 200/404
- GET `/enterprises/:enterprise_id/enterprise-roles/:role_id` (enterprise_custom_enterprise_roles.rb:22), op `enterprise-admin/get-enterprise-role`, access `standard_authorization`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.

### staff/emails.rb (2 missing)

- GET `/staff/emails/:email` (staff/emails.rb:7), op `:internal`, statuses 200
- GET `/staff/user/:user_id/emails` (staff/emails.rb:18), op `:internal`, statuses 200

  Side effects in this group: none called directly in handler bodies.

### admin/elm_migration_state.rb (1 missing)

- POST `/admin/repos/:owner/:repo/elm-migration-state` (admin/elm_migration_state.rb:13), op `enterprise-admin/set-elm-migration-state`, statuses 204/404/422

  Side effects in this group: none called directly in handler bodies.

### enterprise/actions.rb (1 missing)

- POST `/enterprise/actions-token` (enterprise/actions.rb:11), op `:internal`, statuses 404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `require_authentication!`

### enterprise/stats/security_products.rb (1 missing)

- GET `/enterprise/stats/security-products` (enterprise/stats/security_products.rb:10), op `enterprise-admin/get-security-products`, access `enterprise`

  Side effects in this group: none called directly in handler bodies.

### enterprise/tokens.rb (1 missing)

- POST `/enterprise/tokens` (enterprise/tokens.rb:12), op `:internal`, access `create_permissionless_installation_token`, statuses 404

  Side effects in this group: none called directly in handler bodies.

### enterprise_code_scanning.rb (1 missing)

- GET `/enterprises/:enterprise_id/code-scanning/alerts` (enterprise_code_scanning.rb:7), op `code-scanning/list-alerts-for-enterprise`, access `list_enterprise_code_scanning_alerts`, statuses 200/404

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_non_conflicting_cursor_params!`, `ensure_non_conflicting_tool_params!`
  Flags/conditions: `code_scanning_enabled?`

### enterprise_dependabot_alerts.rb (1 missing)

- GET `/enterprises/:enterprise_id/dependabot/alerts` (enterprise_dependabot_alerts.rb:7), op `dependabot/list-alerts-for-enterprise`, access `list_enterprise_dependabot_alerts`, statuses 200/400

  Side effects in this group: none called directly in handler bodies.
  Common guards: `ensure_non_conflicting_cursor_params!`

### enterprise_license_sync.rb (1 missing)

- GET `/enterprises/:enterprise_id/license-sync-status` (enterprise_license_sync.rb:9), op `enterprise-admin/get-license-sync-status`, access `read_licensing`, statuses 200

  Side effects in this group: none called directly in handler bodies.

### enterprise_self_removal.rb (1 missing)

- DELETE `/enterprises/:enterprise_id/memberships/:username` (enterprise_self_removal.rb:35), op `enterprise-admin/remove-membership-for-user`, access `authenticated_user`, statuses 204/403/422

  Side effects in this group: none called directly in handler bodies.

### staff/audit_log.rb (1 missing)

- GET `/staff/audit_log/` (staff/audit_log.rb:10), op `:internal`, statuses 200

  Side effects in this group: audit `audit_log` (x1), audit `audit_log_results` (x1)

