# REST gap inventory: apps-oauth

Legacy source of truth: `/work/decoded/app/api` (fixture `tools/legacy-routes/legacy_routes.tsv`, verified). Rust: `/work/rust/crates`. "Mounted" = reachable from `crates/api/gitvault-api/src/app.rs` `app()` as served by `crates/api/gitvault-server/src/main.rs:90` (`app(Arc::new(state))`, which passes an empty `extra` router, so only the routes registered inside the `gitvault-api` crate are served; every other endpoint crate is unmounted).

## Status

- Legacy routes in scope: **69**
- ported+mounted: 1
- partial (mounted): 0
- ported-unmounted: 13
- partial (unmounted): 0
- missing: 55

Public path is the inverse of the natural-key rewrite (`crates/api/gitvault-api/src/rewrite/rules.rs:166-286`, `convert_natural_keys_to_ids`); "same" means no rewrite rule applies and the public path equals the internal path. Commit status paths: public `/repos/{owner}/{repo}/commits/{ref}/status(es)` is rewritten to `/status/{ref}` / `/statuses/{ref}` (rules.rs:269-279, `tailing_status`).

## Routes

| verb | public path | internal path | legacy file:line | Rust status | Rust location |
|---|---|---|---|---|---|
| GET | `same` | `/applications/:client_id/tokens/:access_token` | applications.rb:35 | missing | - |
| POST | `same` | `/applications/:client_id/token` | applications.rb:43 | missing | - |
| DELETE | `same` | `/applications/:client_id/tokens` | applications.rb:55 | missing | - |
| POST | `same` | `/applications/:client_id/tokens/:access_token` | applications.rb:67 | missing | - |
| PATCH | `same` | `/applications/:client_id/token` | applications.rb:75 | missing | - |
| DELETE | `same` | `/applications/:client_id/tokens/:access_token` | applications.rb:91 | missing | - |
| DELETE | `same` | `/applications/:client_id/token` | applications.rb:99 | missing | - |
| DELETE | `same` | `/applications/:client_id/grants/:access_token` | applications.rb:113 | missing | - |
| DELETE | `same` | `/applications/:client_id/grant` | applications.rb:121 | missing | - |
| POST | `same` | `/applications/:client_id/token/scoped` | applications.rb:134 | missing | - |
| GET | `same` | `/authorizations` | authorizations.rb:40 | missing | - |
| GET | `same` | `/authorizations/:authorization_id` | authorizations.rb:67 | missing | - |
| POST | `same` | `/authorizations` | authorizations.rb:88 | missing | - |
| PUT | `same` | `/authorizations/clients/:client_id` | authorizations.rb:134 | missing | - |
| PUT | `same` | `/authorizations/clients/:client_id/:fingerprint` | authorizations.rb:175 | missing | - |
| PATCH | `same` | `/authorizations/:authorization_id` | authorizations.rb:220 | missing | - |
| POST | `same` | `/authorizations/:authorization_id` | authorizations.rb:220 | missing | - |
| DELETE | `same` | `/authorizations/:authorization_id` | authorizations.rb:252 | missing | - |
| GET | `/apps/{app_slug}` | `/app/:app_id` | github_apps.rb:5 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:164 |
| GET | `same` | `/applications/grants` | grants.rb:31 | missing | - |
| GET | `same` | `/applications/grants/:grant_id` | grants.rb:51 | missing | - |
| DELETE | `same` | `/applications/grants/:grant_id` | grants.rb:68 | missing | - |
| GET | `same` | `/installation/repositories` | integration_installations.rb:12 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:186 |
| DELETE | `same` | `/installation/token` | integration_installations.rb:46 | missing | - |
| GET | `same` | `/user/installations/:installation_id/repositories` | integration_installations.rb:86 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:190 |
| PUT | `same` | `/user/installations/:installation_id/repositories/:repository_id` | integration_installations.rb:136 | missing | - |
| DELETE | `same` | `/user/installations/:installation_id/repositories/:repository_id` | integration_installations.rb:182 | missing | - |
| POST | `same` | `/app-manifests/:code/conversions` | integration_manifests.rb:11 | missing | - |
| GET | `same` | `/app` | integrations.rb:59 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:162 |
| GET | `same` | `/app/installations` | integrations.rb:67 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:166 |
| GET | `same` | `/app/installation-requests` | integrations.rb:84 | missing | - |
| GET | `same` | `/integration/installations` | integrations.rb:101 | missing | - |
| GET | `same` | `/app/installations/:installation_id` | integrations.rb:109 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:168 |
| DELETE | `same` | `/app/installations/:installation_id` | integrations.rb:118 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:168 |
| PUT | `same` | `/app/installations/:installation_id/suspended` | integrations.rb:132 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:173 |
| DELETE | `same` | `/app/installations/:installation_id/suspended` | integrations.rb:143 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:173 |
| GET | `same` | `/integration/installations/:installation_id` | integrations.rb:154 | missing | - |
| POST | `same` | `/app/installations/:installation_id/access_tokens` | integrations.rb:161 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:178 |
| POST | `same` | `/app/installations/:installation_id/access_tokens/permissionless` | integrations.rb:277 | missing | - |
| PATCH | `same` | `/app/installation/access_tokens` | integrations.rb:309 | missing | - |
| POST | `same` | `/app/global/access_tokens` | integrations.rb:345 | missing | - |
| GET | `/orgs/{org}/installation` | `/organizations/:organization_id/installation` | integrations.rb:379 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:182 |
| GET | `/repos/{owner}/{repo}/installation` | `/repositories/:repository_id/installation` | integrations.rb:402 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:180 |
| GET | `/users/{username}/installation` | `/user/:user_id/installation` | integrations.rb:418 | ported-unmounted | crates/api/gitvault-api-apps/src/lib.rs:184 |
| GET | `/enterprises/{enterprise}/installation` | `/enterprises/:enterprise_id/installation` | integrations.rb:431 | missing | - |
| GET | `same` | `/app/hook/deliveries` | integrations.rb:450 | missing | - |
| GET | `same` | `/app/hook/deliveries/:delivery_id` | integrations.rb:515 | missing | - |
| POST | `same` | `/app/hook/deliveries/:delivery_id/attempts` | integrations.rb:542 | missing | - |
| PATCH | `same` | `/app/hook/config` | integrations.rb:569 | missing | - |
| POST | `same` | `/app/hook/config` | integrations.rb:569 | missing | - |
| GET | `same` | `/app/hook/config` | integrations.rb:585 | missing | - |
| GET | `same` | `/internal/apps/privileged` | internal/apps.rb:22 | missing | - |
| POST | `same` | `/internal/apps/proxima_app_synchronizations` | internal/apps.rb:38 | missing | - |
| GET | `same` | `/internal/apps/proxima_app_manifest/:global_relay_id` | internal/apps.rb:62 | missing | - |
| GET | `/orgs/{org}/personal-access-token-requests` | `/organizations/:organization_id/personal-access-token-requests` | organization_programmatic_access_grant_requests.rb:7 | missing | - |
| POST | `/orgs/{org}/personal-access-token-requests` | `/organizations/:organization_id/personal-access-token-requests` | organization_programmatic_access_grant_requests.rb:33 | missing | - |
| GET | `/orgs/{org}/personal-access-token-requests/:pat_request_id/repositories` | `/organizations/:organization_id/personal-access-token-requests/:pat_request_id/repositories` | organization_programmatic_access_grant_requests.rb:54 | missing | - |
| POST | `/orgs/{org}/personal-access-token-requests/:pat_request_id` | `/organizations/:organization_id/personal-access-token-requests/:pat_request_id` | organization_programmatic_access_grant_requests.rb:74 | missing | - |
| GET | `/orgs/{org}/personal-access-tokens` | `/organizations/:organization_id/personal-access-tokens` | organization_programmatic_access_grants.rb:7 | missing | - |
| POST | `/orgs/{org}/personal-access-tokens/:pat_id` | `/organizations/:organization_id/personal-access-tokens/:pat_id` | organization_programmatic_access_grants.rb:34 | missing | - |
| POST | `/orgs/{org}/personal-access-tokens` | `/organizations/:organization_id/personal-access-tokens` | organization_programmatic_access_grants.rb:56 | missing | - |
| GET | `/orgs/{org}/personal-access-tokens/:pat_id/repositories` | `/organizations/:organization_id/personal-access-tokens/:pat_id/repositories` | organization_programmatic_access_grants.rb:79 | missing | - |
| GET | `/orgs/{org}/credential-authorizations` | `/organizations/:organization_id/credential-authorizations` | organizations_credential_authorizations.rb:9 | missing | - |
| DELETE | `/orgs/{org}/credential-authorizations/:credential_auth_id` | `/organizations/:organization_id/credential-authorizations/:credential_auth_id` | organizations_credential_authorizations.rb:73 | missing | - |
| POST | `/orgs/{org}/credential-authorizations/revoke-all` | `/organizations/:organization_id/credential-authorizations/revoke-all` | organizations_credential_authorizations.rb:102 | missing | - |
| POST | `/orgs/{org}/credential-authorizations/revoke-credential-type` | `/organizations/:organization_id/credential-authorizations/revoke-credential-type` | organizations_credential_authorizations.rb:136 | missing | - |
| POST | `/orgs/{org}/credential-authorizations/:username/revoke` | `/organizations/:organization_id/credential-authorizations/:username/revoke` | organizations_credential_authorizations.rb:178 | missing | - |
| POST | `/orgs/{org}/credential-authorizations/:username/revoke-credential-type` | `/organizations/:organization_id/credential-authorizations/:username/revoke-credential-type` | organizations_credential_authorizations.rb:219 | missing | - |
| POST | `same` | `/credentials/revoke` | token_revocation.rb:20 | ported+mounted | crates/api/gitvault-api/src/auth/mod.rs:314 |

## Missing routes: what legacy does

Facts below are extracted from each legacy handler body (route line to its matching `end`): the OpenAPI operation id, `control_access` actions, finder/guard helpers, explicit status codes (`deliver_error`, `status:`, `deliver_empty` = 204, `deliver :x` = 200), model writes, and instrumentation/job/webhook/audit calls. Webhooks and audit entries in legacy are mostly emitted by model callbacks and `instrument` subscribers, so a handler that only calls a model method may still fan out side effects outside the handler body.

### integrations.rb (13 missing)

- **GET /app/installation-requests**: op `apps/list-installation-requests-for-authenticated-app`; access `read_integration_installation_requests`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:84-99`)
- **GET /integration/installations**: op `:deprecated`; access `read_integration_installations`; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:101-107`)
- **GET /integration/installations/:installation_id**: op `:deprecated`; access `apps_audited`; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:154-159`)
- **POST /app/installations/:installation_id/access_tokens/permissionless**: op `:internal`; access `create_integration_installation_token`; looks up `find_installation!`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:277-307`)
- **PATCH /app/installation/access_tokens**: op `:internal`; access `refresh_installation_access_token`; statuses 200/404/422; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:309-343`)
- **POST /app/global/access_tokens**: op `:internal`; access `create_integration_installation_global_token`; validation `receive_with_schema`; statuses 201/422; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:345-377`)
- **GET /enterprises/:enterprise_id/installation**: op `apps/get-enterprise-installation`; access `read_integration_installations`; looks up `find_enterprise!`, `find_installation_on_enterprise!`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:431-447`)
- **GET /app/hook/deliveries**: op `apps/list-webhook-deliveries`; access `read_integration_hook_deliveries`; guards `ensure_data_satisfies_schema!`; statuses 404/422/500; errors 422 "Invalid request.\n\n#{error_messages}"; 500 "Something went wrong."; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:450-512`)
- **GET /app/hook/deliveries/:delivery_id**: op `apps/get-webhook-delivery`; access `read_integration_hook_deliveries`; guards `ensure_data_satisfies_schema!`; statuses 404/500; errors 500 "Something went wrong."; writes `body["request"].delete("include_payload")`; `body["response"].delete("include_payload")`; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:515-539`)
- **POST /app/hook/deliveries/:delivery_id/attempts**: op `apps/redeliver-webhook-delivery`; access `redeliver_integration_hook_delivery`; validation `receive_with_schema`; statuses 202/404/500; errors 500 "Something went wrong."; side effects metric `GitVault.dogstats.increment` (`app/api/integrations.rb:542-566`)
- **PATCH /app/hook/config**: op `apps/update-webhook-config-for-app`; access `modify_integration_hook_config`; validation `receive_with_schema`; statuses 400; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:569-582`)
- **POST /app/hook/config**: op `apps/update-webhook-config-for-app`; access `modify_integration_hook_config`; validation `receive_with_schema`; statuses 400; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:569-582`)
- **GET /app/hook/config**: op `apps/get-webhook-config-for-app`; access `read_integration_hook_config`; no instrumentation/webhook/job call in the handler body (`app/api/integrations.rb:585-591`)

### applications.rb (10 missing)

- **GET /applications/:client_id/tokens/:access_token**: op `apps/check-authorization`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:35-39`)
- **POST /applications/:client_id/token**: op `apps/check-token`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; validation `receive_with_schema`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:43-52`)
- **DELETE /applications/:client_id/tokens**: op `:deprecated`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; statuses 403/410; errors 403 "Forbidden"; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:55-63`)
- **POST /applications/:client_id/tokens/:access_token**: op `apps/reset-authorization`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:67-71`)
- **PATCH /applications/:client_id/token**: op `apps/reset-token`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; validation `receive_with_schema`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:75-87`)
- **DELETE /applications/:client_id/tokens/:access_token**: op `apps/revoke-authorization-for-application`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:91-95`)
- **DELETE /applications/:client_id/token**: op `apps/delete-token`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:99-109`)
- **DELETE /applications/:client_id/grants/:access_token**: op `apps/revoke-grant-for-application`; statuses 404; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:113-117`)
- **DELETE /applications/:client_id/grant**: op `apps/delete-authorization`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:121-132`)
- **POST /applications/:client_id/token/scoped**: op `apps/scope-token`; access `apps_audited`; guards `ensure_oauth_creds_match_request!`; validation `receive_with_schema`; statuses 200/401/403/422/500; errors 422 "This endpoint is only available for GitVault Apps"; no instrumentation/webhook/job call in the handler body (`app/api/applications.rb:134-184`)

### authorizations.rb (8 missing)

- **GET /authorizations**: op `oauth-authorizations/list-authorizations`; access `apps_audited`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:40-62`)
- **GET /authorizations/:authorization_id**: op `oauth-authorizations/get-authorization`; access `apps_audited`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:67-81`)
- **POST /authorizations**: op `oauth-authorizations/create-authorization`; access `apps_audited`; validation `receive_with_schema`; statuses 201/410/422; errors 422 "Invalid Application client_id or secret."; 410 "This action is no longer available via the API"; writes `response = OauthAccessTokens.domain.create(current_user.id, app, data)`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:88-127`)
- **PUT /authorizations/clients/:client_id**: op `oauth-authorizations/get-or-create-authorization-for-app`; access `apps_audited`; validation `receive_with_schema`; statuses 200/201/422; errors 422 "Invalid Application client_id or secret."; writes `response = OauthAccessTokens.domain.create(current_user.id, app, data)`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:134-169`)
- **PUT /authorizations/clients/:client_id/:fingerprint**: op `oauth-authorizations/get-or-create-authorization-for-app-and-fingerprint`; access `apps_audited`; validation `receive_with_schema`; statuses 200/201/422; errors 422 "Invalid Application client_id or secret."; writes `response = OauthAccessTokens.domain.create(current_user.id, app, data)`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:175-215`)
- **PATCH /authorizations/:authorization_id**: op `oauth-authorizations/update-authorization`; access `apps_audited`; validation `receive_with_schema`; statuses 200/404/422; writes `result = OauthAccessTokens.domain.update(access.id, current_user.id, data)`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:220-247`)
- **POST /authorizations/:authorization_id**: op `oauth-authorizations/update-authorization`; access `apps_audited`; validation `receive_with_schema`; statuses 200/404/422; writes `result = OauthAccessTokens.domain.update(access.id, current_user.id, data)`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:220-247`)
- **DELETE /authorizations/:authorization_id**: op `oauth-authorizations/delete-authorization`; access `apps_audited`; validation `receive_with_schema`; statuses 204/404; writes `OauthAccessTokens.domain.destroy(access.id, :api_user, entry_point: :rest_api_authorizations_delete_authorizat`; no instrumentation/webhook/job call in the handler body (`app/api/authorizations.rb:252-274`)

### organizations_credential_authorizations.rb (6 missing)

- **GET /organizations/:organization_id/credential-authorizations**: op `orgs/list-saml-sso-authorizations`; access `authorized_org_credentials_reader`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organizations_credential_authorizations.rb:9-70`)
- **DELETE /organizations/:organization_id/credential-authorizations/:credential_auth_id**: op `orgs/remove-saml-sso-authorization`; access `authorized_org_credentials_writer`; looks up `find_org!`; validation `receive_with_schema`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/organizations_credential_authorizations.rb:73-98`)
- **POST /organizations/:organization_id/credential-authorizations/revoke-all**: op `orgs/revoke-all-credential-authorizations`; access `authorized_org_credentials_writer`; looks up `find_org!`; statuses 202/404; side effects job `RevokeOrgCredentialAuthorizationsJob` (`app/api/organizations_credential_authorizations.rb:102-132`)
- **POST /organizations/:organization_id/credential-authorizations/revoke-credential-type**: op `orgs/revoke-credential-type`; access `authorized_org_credentials_writer`; looks up `find_org!`; statuses 202/404; side effects job `RevokeOrgSingleCredentialTypeJob` (`app/api/organizations_credential_authorizations.rb:136-174`)
- **POST /organizations/:organization_id/credential-authorizations/:username/revoke**: op `orgs/revoke-credential-authorizations-for-user`; access `authorized_org_credentials_writer`; looks up `find_org!`; statuses 202/404; side effects job `RevokeOrgCredentialAuthorizationsJob` (`app/api/organizations_credential_authorizations.rb:178-215`)
- **POST /organizations/:organization_id/credential-authorizations/:username/revoke-credential-type**: op `orgs/revoke-credential-type-for-user`; access `authorized_org_credentials_writer`; looks up `find_org!`; statuses 202/404; side effects job `RevokeOrgSingleCredentialTypeJob` (`app/api/organizations_credential_authorizations.rb:219-264`)

### organization_programmatic_access_grant_requests.rb (4 missing)

- **GET /organizations/:organization_id/personal-access-token-requests**: op `orgs/list-pat-grant-requests`; access `read_org_pat_requests`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grant_requests.rb:7-31`)
- **POST /organizations/:organization_id/personal-access-token-requests**: op `orgs/review-pat-grant-requests-in-bulk`; access `write_org_pat_requests`; looks up `find_org!`; guards `ensure_all_requests_belong_to_org!`; statuses 202; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grant_requests.rb:33-52`)
- **GET /organizations/:organization_id/personal-access-token-requests/:pat_request_id/repositories**: op `orgs/list-pat-grant-request-repositories`; access `read_org_pat_requests`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grant_requests.rb:54-72`)
- **POST /organizations/:organization_id/personal-access-token-requests/:pat_request_id**: op `orgs/review-pat-grant-request`; access `write_org_pat_requests`; looks up `find_org!`; statuses 204/500; errors 500 "Something went wrong"; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grant_requests.rb:74-103`)

### organization_programmatic_access_grants.rb (4 missing)

- **GET /organizations/:organization_id/personal-access-tokens**: op `orgs/list-pat-grants`; access `read_org_pats`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grants.rb:7-32`)
- **POST /organizations/:organization_id/personal-access-tokens/:pat_id**: op `orgs/update-pat-access`; access `write_org_pats`; looks up `find_org!`; statuses 204/500; errors 500 "Something went wrong"; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grants.rb:34-54`)
- **POST /organizations/:organization_id/personal-access-tokens**: op `orgs/update-pat-accesses`; access `write_org_pats`; looks up `find_org!`; statuses 202/422/500; errors 422 "One or more personal access tokens do not belong to the organization."; 500 "Something went wrong"; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grants.rb:56-77`)
- **GET /organizations/:organization_id/personal-access-tokens/:pat_id/repositories**: op `orgs/list-pat-grant-repositories`; access `read_org_pats`; looks up `find_org!`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/organization_programmatic_access_grants.rb:79-94`)

### grants.rb (3 missing)

- **GET /applications/grants**: op `oauth-authorizations/list-grants`; access `apps_audited`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/grants.rb:31-46`)
- **GET /applications/grants/:grant_id**: op `oauth-authorizations/get-grant`; access `apps_audited`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/grants.rb:51-63`)
- **DELETE /applications/grants/:grant_id**: op `oauth-authorizations/delete-grant`; access `apps_audited`; validation `receive_with_schema`; statuses 204/404; no instrumentation/webhook/job call in the handler body (`app/api/grants.rb:68-85`)

### integration_installations.rb (3 missing)

- **DELETE /installation/token**: op `apps/revoke-installation-access-token`; access `revoke_installation_token`; validation `receive_with_schema`; statuses 204; no instrumentation/webhook/job call in the handler body (`app/api/integration_installations.rb:46-83`)
- **PUT /user/installations/:installation_id/repositories/:repository_id**: op `apps/add-repo-to-installation-for-authenticated-user`; access `installation_repo_admin`; looks up `find_repo!`, `find_installation!`; validation `receive_with_schema`; statuses 204/422; no instrumentation/webhook/job call in the handler body (`app/api/integration_installations.rb:136-179`)
- **DELETE /user/installations/:installation_id/repositories/:repository_id**: op `apps/remove-repo-from-installation-for-authenticated-user`; access `installation_repo_admin`; looks up `find_repo!`, `find_installation!`; validation `receive_with_schema`; statuses 204/422; errors 422 "This installation is on all repositories, please update in the Web UI."; 422 "Cannot remove the last repository from this installation."; no instrumentation/webhook/job call in the handler body (`app/api/integration_installations.rb:182-242`)

### internal/apps.rb (3 missing)

- **GET /internal/apps/privileged**: op `apps/list-privileged-app-configurations`; statuses 200; no instrumentation/webhook/job call in the handler body (`app/api/internal/apps.rb:22-24`)
- **POST /internal/apps/proxima_app_synchronizations**: op `apps/list-proxima-app-synchronizations`; no instrumentation/webhook/job call in the handler body (`app/api/internal/apps.rb:38-47`)
- **GET /internal/apps/proxima_app_manifest/:global_relay_id**: op `apps/get-proxima-app-manifest`; statuses 200/404; no instrumentation/webhook/job call in the handler body (`app/api/internal/apps.rb:62-70`)

### integration_manifests.rb (1 missing)

- **POST /app-manifests/:code/conversions**: op `apps/create-from-manifest`; access `write_integration_manifest_conversion`; validation `receive_with_schema`; statuses 201/422; side effects instrument `integration.create` (`app/api/integration_manifests.rb:11-36`)

