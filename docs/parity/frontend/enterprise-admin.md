# Enterprise and site admin — frontend coverage

## 1. Summary
- Legacy: 15 React packages (after reassignment) cover enterprise teams, enterprise/org role assignments, enterprise onboarding, and a handful of stafftools (site admin) pages. The bulk of enterprise admin (/work/decoded/app/controllers/businesses/, ~300 controllers: people, admins, settings, policies, SAML/SCIM, IP allowlist, audit log + streaming, hooks, pre-receive hooks, compliance) and stafftools (/work/decoded/app/controllers/stafftools/, 241 entries) are Rails ERB with no React package. No audit-log React package exists (grep for audit-log in packages finds only links).
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: `GET /enterprises/{id}/audit-log` and `GET /organizations/{id}/audit-log` are implemented in gitvault-api-audit, not mounted. Enterprise teams/members/settings/roles/onboarding endpoints are missing (the rewrite layer maps `/enterprises/{slug}/team(s)/...` at rules.rs:212-221 and `/admin/users|organizations/...` at rules.rs:259-263, but no route serves the results). Site admin exists only as the gitvault-admin CLI (setup, migrate, create-admin; gitvault-admin/src/lib.rs:1-8, :39-42); no `/admin` HTTP route in any crate (routes.txt: 0 hits).

## 2. Legacy packages

Paths relative to /work/frontend/packages. None use Relay or fetch-graphql.

| Package | What it renders | Main components (tsx) | Data / API consumed |
|---|---|---|---|
| business-teams | Enterprise teams app: list, new, team page, members, organizations, roles, models (Copilot models tab is out of scope); stafftools variants | navigator app `business-teams` (24) | jsonRoutes `/enterprises/:slug/teams`, `/new_team`, `/teams/:team_slug[/edit\|/members\|/organizations\|/roles\|/models]`, `/stafftools/enterprises/:slug/enterprise_teams[/:id[/members\|/organizations]]`. Fetch: verifiedFetchJSON(`/enterprises/{e}/teams?...`), `/enterprises/{e}/organization_suggestions`, `${base}/organizations?...`; verifiedFetch POST `/enterprises/{e}/teams/bulk_delete`, `/teams/{t}/members/bulk_delete`, `/teams/{t}/organizations`, `/teams/{t}/organizations/bulk_delete` |
| enterprise-team-management | New/edit enterprise team forms | 2 | jsonRoutes `/enterprises/:slug/new_team`, `/enterprises/:slug/teams/:team_slug/edit` |
| enterprise-team | Enterprise team members partial (views/businesses/people/enterprise_team.html.erb) | 7 | verifiedFetchJSON(`${memberSuggestionsPath}?query=`), verifiedFetchJSON(`${removeMemberPath}/{login}`) |
| enterprise-teams-table-view | Enterprise teams table partial (views/businesses/people/enterprise_teams.html.erb) | 3 | verifiedFetch(`/enterprises/{b}/teams/bulk_delete`) |
| enterprise-role-assignments | Enterprise role assignments and org role assignments (list, new), stafftools views | EnterpriseRoleAssignments, NewEnterpriseRoleAssignment, OrgRoleAssignments, NewOrgRoleAssignments, Stafftools* (17) | jsonRoutes `/enterprises/:business/enterprise_role_assignments[/new]`, `/organizations/:organization_id/settings/org_role_assignments[/new]`, `/stafftools/enterprises/:business/custom_roles/enterprise_role_assignments`, `/stafftools/users/:organization_id/org_role_assignments`; uses role-assignments (org) for list/remove |
| enterprise-onboarding | Create organization inside an enterprise | 5 | jsonRoute `/enterprises/:slug/onboarding/organizations/new`; verifiedFetchJSON(`${enterpriseBasePath}/organizations`), `/organizations/check_name` |
| enterprise-control-group | Shared "control group" settings layout (consumers: copilot-agent-plane, default-model-settings, license-policy) | 9 | props only |
| business-trial-accounts-form-element | Catalyst element for enterprise trial signup form (views/businesses/trial_accounts/new.html.erb) | 0 | Rails form |
| stafftools-custom-properties | Site admin view of custom properties (enterprise, org, repo) | 4 | jsonRoutes `/stafftools/enterprises/:enterprise/custom_properties[/:name]`, `/stafftools/repositories/:owner/:repo/custom_properties`, `/stafftools/users/:org/organization_custom_properties[/:name]` |
| stafftools-custom-properties-core | Shared stafftools property tables | 7 | props |
| stafftools-organization-custom-properties | Site admin org-level property definitions/values | 3 | jsonRoutes `/stafftools/enterprises/:enterprise/organization_custom_property_definitions[/:name]`, `/stafftools/users/:org/organization_custom_property_values` |
| stafftools-license-compliance | Site admin license compliance for a repo | 9 | jsonRoute `/stafftools/repositories/:owner/:name/license_compliance` |
| stafftools-topics-table-element | Catalyst element on views/stafftools/topics/index.html.erb | 0 | Rails |
| hosted-compute-ims-stafftools | Site admin for hosted-compute curated images (Actions runners) | 25 | jsonRoutes `/stafftools/hosted_compute_ims_admin`, `/curated_images/:image_definition_id[/versions/:version]` |
| network-settings-stafftools | Site admin network settings search (Actions hosted networking) | 3 | jsonRoute `/stafftools/network_settings_search` |

Stafftools pages in other areas' packages (not counted here): billing-app stafftools routes (`/stafftools/enterprises/:business/...`, `/stafftools/users/:user/...`, `/stafftools/billing/...`, see billing.md), custom-images-stafftools (actions), licensify-licenses (billing; views/stafftools/billing/licenses/index.html.erb).

## 3. web/src today
None. No route (web/src/app/App.tsx:51-55), no component, no API call (web/src/api/client.ts has only repo/git read methods).

## 4. Missing

| Page / feature | Components needed | Backend endpoints | Rust status |
|---|---|---|---|
| Enterprise overview / organizations list | enterprise header, orgs table | /enterprises/{id}, /enterprises/{id}/organizations | missing |
| Enterprise people (members, admins, outside collaborators, pending invites) | people tables, invite dialogs | enterprise members/admins endpoints | missing |
| Enterprise teams (port business-teams, enterprise-team*, enterprise-teams-table-view) | teams table, team page with members/orgs/roles tabs, team form, bulk delete | `/enterprises/{e}/teams[/{team}]`, team memberships, team org assignments | missing (rewrite only: rules.rs:212-214, mapping :419) |
| Enterprise/org role assignments (port enterprise-role-assignments + role-assignments) | assignments table, new assignment, remove dialog | enterprise roles + assignments | missing |
| Enterprise onboarding: create org (port enterprise-onboarding) | create-org form with name check | POST org in enterprise; org name check | missing |
| Enterprise settings/policies (repo policies, member privileges, security, SAML/SCIM, IP allowlist) | many forms (Rails only today) | /enterprises/{id}/settings/... (rewrite rules.rs:282, :472) | missing (except billing, below) |
| Enterprise audit log | log table, phrase search, filters, export | GET /enterprises/{id}/audit-log (phrase, include, after, before, order) | implemented in gitvault-api-audit, not mounted (audit lib.rs:105; handler handlers.rs:160, params :192-224) |
| Org audit log (if surfaced in admin) | same table | GET /organizations/{id}/audit-log | implemented in gitvault-api-audit, not mounted (audit lib.rs:103) |
| User security log (settings/audit_log controller) | log table | user audit log | missing |
| Audit log streaming/export (businesses audit_log_stream(s), audit_log_export) | stream config | — | missing |
| Enterprise billing/licensing | see billing.md | /enterprises/{id}/settings/billing/{actions,packages,shared-storage,usage} | gitvault-api-billing, not mounted (billing lib.rs:141-153) |
| Enterprise custom properties | see org.md | properties endpoints | missing |
| Site admin (stafftools): user/org/repo/enterprise lookup, suspend, impersonation-free inspection | admin search, entity pages | `/admin/users/{u}`, `/admin/organizations/{o}` (rewrite rules.rs:259-263, :459-461) | missing (no `/admin` route); only CLI: `gitvault-admin setup [--reset] [--dev]`, `migrate`, `create-admin <login> <email>` (gitvault-admin/src/lib.rs:5-7, :39-42) |
| Stafftools custom properties / license compliance / topics / hosted compute / network settings | ports of the packages above | stafftools JSON | missing |

## 5. Notes / reassignments
- Moved OUT: workload-federation to apps-marketplace (its routes are `/organizations/:organization_id/settings/apps/:id/workload_federation_policies...`, GitVault App settings).
- Kept here though the backend belongs to Actions: hosted-compute-ims-stafftools, network-settings-stafftools (stafftools UI).
- enterprise-role-assignments also serves org role assignment pages; org.md references it.
- web/LEGACY_MAP.md:75 marks stafftools (and billing, sponsors) "out of scope" for the new UI; that is a planning claim.
- internal-api-insights (staff GraphQL tracing panel rendered in views/layouts/application.html.erb:510) and staffbar left in "other" (dev tooling, not admin pages).
