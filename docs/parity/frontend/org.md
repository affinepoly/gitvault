# Organizations — frontend coverage

## 1. Summary
- Legacy: 24 React packages (after reassignment, see section 5) cover a small part of org UI: org repositories list, custom properties, custom roles, member requests, groups, API insights, account-issues and a few settings partials. The org overview page, People, Teams, team pages, invitations, org profile/settings forms and the org audit log are Rails ERB views with no React package (controllers in /work/decoded/app/controllers/orgs/: people, teams, team_members, team_repositories, invitations, settings, audit_log, org_roles, org_role_assignments, repo_roles, custom_properties_settings, ...).
- web/src coverage: **none** (0 routes, 0 components, 0 API calls for orgs).
- Backend: only `GET/POST /organizations/{id}/repos` is served (repos/mod.rs:86, reached from `/orgs/{org}/repos` by rewrite rules.rs:198 -> :393). Org get/members/memberships/teams are implemented in gitvault-api-accounts, org webhooks in gitvault-api-webhooks, org rulesets in gitvault-api-protection, org audit log in gitvault-api-audit, org events in gitvault-api-activity. None of them is mounted in gitvault-server (main.rs:90 -> app.rs:443-469 merges gitvault-api modules only). Custom properties, custom/org roles, role assignments, invitations, blocks and member requests have no Rust endpoint.

## 2. Legacy packages

Paths are relative to /work/frontend/packages. "tsx" = non-test .tsx files (rough component count). No package in this area uses Relay or fetch-graphql (grep for graphql`, fetchGraphQL: 0 hits). Data comes from jsonRoute payloads (the Rails JSON for the same URL) plus the fetches listed.

| Package | What it renders | Main components (tsx) | Data / API consumed |
|---|---|---|---|
| org-repos-list | Org repositories page `/orgs/:org/repositories` with search/pagination via URL params | OrgReposPage, OrgReposListContent, OrgSidebar (3) | jsonRoute `/orgs/:org/repositories` (org-repos-list/routes/org-repos-page-route.ts:7). Search/page re-navigates with `?q=&page=` (hooks/use-list-results.ts:12-29), so it re-fetches the route JSON. Link to `newRepoPath({org})` (routes/OrgReposPage.tsx:95) |
| custom-properties | Custom property definitions list/edit for org, enterprise, and per-repo values | navigator app `custom-properties` (16) | jsonRoutes custom-properties/custom-properties.ts:12-52: `/:org/:repo/settings/custom-properties`, `/:org/:repo/custom-properties`, `/organizations/:org/settings/custom-properties`, `/organizations/:org/settings/custom-property[/:propertyName]`, `/enterprises/:business/settings/custom-propert(y\|ies)...`. Fetch list: hooks/use-properties-list.ts:24 verifiedFetchJSON(list path) |
| custom-properties-core | Shared definition list, values table, select panel, name validation | DefinitionsList, PropertiesValuesTableRows, CustomPropertySelectPanel... (35) | CustomPropertySelectPanel.tsx:257 verifiedFetchJSON(fetchUrl); helpers/validate.ts:14 `checkPropertyNamePath` (name check); CopilotSuggestValueButton.tsx:30 (Copilot, out of scope) |
| custom-properties-for-orgs | Org-level custom properties (properties on organizations, set from enterprise) | routes + DefinitionForm, BusinessSetValuesRoute (9) | jsonRoutes `/organizations/:org/settings/org-custom-properties`, `/enterprises/:business/settings/org-custom-properties`, `/enterprises/:business/settings/org-custom-property/:property_name?` (routes/*.ts); saveDefinition POST to `/enterprises/{b}/settings/org-custom-properties` (paths.ts:11-12, components/DefinitionForm.tsx:40) |
| custom-properties-sidebar-form | Property sidebar form (used by repos-rules) | 4 | props only |
| custom-properties-types | Types only | 0 | none |
| custom-roles | Custom repository roles, org roles, enterprise roles CRUD | CustomRepoRoles, CustomOrgRoles, CustomEnterpriseRoles, CustomEnterpriseOwnedOrgRoles (15) | jsonRoutes `/organizations/:slug/settings/roles/:action`, `/organizations/:slug/settings/roles/:role_id/:action` (routes/custom-repo-roles-route.ts:6,11), `/organizations/:slug/settings/org_roles/...` (custom-org-roles-route.ts:6,11), `/enterprises/:slug/enterprise_roles/...`, `/enterprises/:slug/org_roles/...`; mutations via verifiedFetchJSON (routes/mutations.ts:43) |
| expandable-role-row-element | Catalyst element for role rows in Rails role pages | 0 | none |
| role-assignments | Shared role-assignment list/remove UI (lib, used by enterprise-role-assignments, business-teams, custom-roles) | 15 | path helpers orgRoleAssignmentsPath, destroyOrgRoleAssignmentPath, enterprise* (contexts/RoutingProvider.tsx:3-11, 34-39); DELETE via verifiedFetchJSON(destroyRoleAssignmentPath) (components/RemoveRoleAssignmentDialog.tsx:30-31) |
| member-requests | Admin list of member requests (feature/Copilot access requests) | MemberRequests (8) | React partial; payload from Rails (views/businesses/member_requests/show.html.erb, views/settings/organization/member_feature_requests/show.html.erb) |
| member-requests-feature-request | "Request feature" button partial | 1 | via member-requests-shared |
| member-requests-policy-card | Member-request policy card partial | 1 | via member-requests-shared |
| member-requests-shared | API helpers | 3 | member-requests-shared/api.ts:41,56 verifiedFetch(requestPath) create/remove request; :78; :128 subscription path; `/orgs/{org}/member_feature_request` URLs (grep) |
| org-overview-sidebar-nudge | Nudge partial on org overview sidebar | 0 (.ts only) | none |
| external-group-team-mismatch-widget | Warning widget for IdP external group vs team mismatch | 1 | partial props (components/businesses/external_groups/external_group_team_component.html.erb) |
| team-sync-okta-config-form-element | Catalyst element for team-sync Okta config form | 0 | form in Rails view |
| group-settings (from "other") | Org "groups" settings tree (list/new/show/review) | List, New, Show, GroupForm, RecursiveGroup... (26) | jsonRoutes `/organizations/:organization_id/groups`, `/organizations/:organization_id/settings/groups[/new\|/:group_id\|/:group_path/review]`; fetches verifiedFetchJSON(`${basePath}/${id}`), `${basePath}/suggestions/access_permissions`, `${basePath}/suggestions/repositories?q=` |
| api-insights (from "other") | Org API usage insights | ApiInsights, Users, Actors, Installations (18) | jsonRoutes `/orgs/:org/insights/api`, `/users/:user`, `/users/:user/actors/:actor_type/:actor_id`, `/installations/:installation_id` (api-insights/api-insights.ts:12-15) |
| account-issues-settings (from settings) | Org "account issues" settings page | 3 | jsonRoute `/organizations/:org/settings/account-issues` |
| credential-revocation-dialog-element (from settings) | Catalyst dialog for bulk credential revocation in org/enterprise security settings | 0 (.ts) | used by views/orgs/security_settings/_credential_revocation.html.erb, views/businesses/settings/security.html.erb; builds a URL (credential-revocation-dialog-element.ts:74) |
| in-product-messaging-settings (from settings) | In-product messaging toggle on org/enterprise profile settings | 1 | verifiedFetch(config.submitUrl) (InProductMessagingSettings.tsx:49); views/settings/organization/profile.html.erb |

Related packages owned by other areas: enterprise-role-assignments (enterprise-admin) also serves org role assignments `/organizations/:organization_id/settings/org_role_assignments[/new]` (OrgRoleAssignments.tsx, NewOrgRoleAssignments.tsx); repos-rules (repo) for org rulesets; org webhooks pages are Rails only.

## 3. web/src today
None. web/src/app/App.tsx:51-55 has only `/signin`, `/repo/:id/:tab?`, `*`. web/src/api/client.ts has no org method (no call to `/organizations/...`). views/Home.tsx only opens a repository by numeric id.

## 4. Missing

| Page / feature | Components needed | Backend endpoints | Rust status |
|---|---|---|---|
| Org overview (`/orgs/:org`: profile header, pinned/popular repos, people sidebar, activity) | OrgHeader, repo cards, member avatars, sidebar nudge | org profile GET /organizations/{id} | implemented in gitvault-api-accounts, not mounted (accounts lib.rs:105) |
| | | org repos GET /organizations/{id}/repos | **served** (gitvault-api repos/mod.rs:86) |
| | | public members GET /organizations/{id}/public_members | missing (no route in any crate) |
| | | org events GET /organizations/{id}/events | implemented in gitvault-api-activity, not mounted (activity lib.rs:101) |
| Org repositories list (port org-repos-list) | OrgReposPage, OrgReposListContent (search, sort, type filters, pagination), OrgSidebar | GET /organizations/{id}/repos (type/sort/per_page/page) | **served** (repos/mod.rs:86). Note: search `q` of the legacy page has no REST equivalent here; search API is in gitvault-api-search (not mounted). web/src client lacks this call (client.ts has no list method) |
| People / members (list, role, remove, convert to outside collaborator) | members table, role filter, remove dialog | GET /organizations/{id}/members | implemented in gitvault-api-accounts, not mounted (lib.rs:107) |
| | | GET,DELETE /organizations/{id}/members/{username} | implemented, not mounted (lib.rs:109) |
| | | GET,PUT,DELETE /organizations/{id}/memberships/{username} | implemented, not mounted (lib.rs:114) |
| | | PUT,DELETE /organizations/{id}/outside_collaborators/{username} | implemented, not mounted (lib.rs:121); GET list of outside collaborators missing |
| Invitations (invite member, pending/failed invitations) | invite dialog, pending list | /organizations/{id}/invitations, failed_invitations | missing |
| Teams list + team page (members, child teams, repos, settings) | TeamsList, TeamHeader, TeamMembers, TeamRepos, TeamSettings | GET,POST /organizations/{id}/teams | implemented in gitvault-api-accounts, not mounted (lib.rs:126) |
| | | GET,PATCH,DELETE /organizations/{id}/team/{team_id} (reached from `/orgs/{org}/teams/{slug}` via rules.rs:178) | implemented, not mounted (lib.rs:128) |
| | | GET .../team/{team_id}/teams (child teams) | implemented, not mounted (lib.rs:133) |
| | | GET .../team/{team_id}/repositories/{id} (check perms) | implemented, not mounted (lib.rs:135); list team repos and add/remove repo missing |
| | | team members / memberships (`/teams/{slug}/members`, `/memberships/{user}`) | missing |
| Custom properties (port custom-properties, -core, -for-orgs) | DefinitionsList, definition form, values table | /organizations/{id}/properties/schema, /properties/values, /repositories/{id}/properties/values | missing |
| Custom repository roles / org roles (port custom-roles) | role list, role editor with permission picker | /organizations/{id}/custom-repository-roles, /organizations/{id}/organization-roles | missing |
| Org role assignments (port role-assignments + enterprise-role-assignments org routes) | assignments table, new assignment, remove dialog | org-roles users/teams assignment endpoints | missing |
| Member requests (port member-requests*) | requests list, policy card | Rails-only JSON endpoints | missing (no REST equivalent in legacy API either; likely) |
| Groups (port group-settings) | group tree, form, review | Rails-only JSON | missing |
| API insights (port api-insights) | insights charts, user/actor/installation drilldown | org API insights endpoints | missing |
| Org settings: profile/general (name, email, description) | settings form | PATCH /organizations/{id} | missing (accounts lib.rs:105 is GET only) |
| Org settings: webhooks | hooks list, hook form, deliveries | GET,POST /organizations/{id}/hooks; GET,PATCH,DELETE .../hooks/{hook_id}; .../config; .../pings; .../deliveries[/{delivery_id}[/attempts]] | implemented in gitvault-api-webhooks, not mounted (webhooks lib.rs:211-229) |
| Org settings: rulesets | ruleset list/editor, rule insights | GET,POST /organizations/{id}/rulesets; .../rule-suites[/{suite_id}]; GET,PUT,DELETE .../rulesets/{ruleset_id} | implemented in gitvault-api-protection, not mounted (protection lib.rs:327-333) |
| Org settings: audit log | log table with phrase search, filters | GET /organizations/{id}/audit-log (phrase, include, after/before, order) | implemented in gitvault-api-audit, not mounted (audit lib.rs:103; handler handlers.rs:128, params :192-224) |
| Org settings: blocked users (blocked-users-table with isOrganization) | blocked list, block/unblock | /organizations/{id}/blocks | missing |
| Org settings: installed GitVault Apps | installations list | GET /organizations/{id}/installation (single app's installation only) | implemented in gitvault-api-apps, not mounted (apps lib.rs:182); listing all org installations missing |
| Org settings: credential revocation | dialog | POST /credentials/revoke | **served** (gitvault-api auth/mod.rs:314) |
| Org billing pages | see billing.md | /organizations/{id}/settings/billing/* | gitvault-api-billing, not mounted |

## 5. Notes / reassignments
- Moved IN: group-settings, api-insights (from other); account-issues-settings, credential-revocation-dialog-element, in-product-messaging-settings (from settings; they render on org/enterprise settings pages per the Rails views cited above).
- Moved OUT to settings: teams-settings-page (rendered by views/settings/teams/index.html.erb, i.e. the user's `/settings/teams` list of the viewer's teams, not org team pages), blocked-users-table (views/settings/blocked_users/index.html.erb; shared with org via `isOrganization`), sso-orgs-settings-list (views/settings/sso/index.html.erb, user SSO sessions).
- There is no React package for org team pages or org People; they are Rails views. Porting them means designing new components, not porting.
- org name -> id resolution for `/orgs/{org}/...` is done by the rewrite layer (rules.rs:198, :393); whether the served `StateKeys` can resolve org logins with the current store is likely but not verified here.
- The legacy pages consume Rails JSON-route payloads, not REST; the REST endpoints listed are the closest equivalents and may lack fields the legacy payloads carry (e.g. counts, viewer permissions).
