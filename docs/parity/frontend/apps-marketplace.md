# GitVault Apps, OAuth apps, Marketplace, Sponsors — frontend coverage

## 1. Summary
- Legacy: 12 React packages (after reassignment): Marketplace browse/listing app (`marketplace-react` + `marketplace-common`), sponsors partials, workload-federation policies for org-owned apps, and two Catalyst elements. App registration/settings (`/settings/apps`, `/organizations/:org/settings/apps`), OAuth apps (`/settings/developers`, `/settings/applications`), installation pages (`/settings/installations`, `/organizations/:org/settings/installations`), app permissions, transfers and the public app page are Rails ERB (controllers integrations, integration_installations, oauth_applications, oauth_authorizations, settings/installations, orgs/integrations, orgs/installations, apps/).
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: gitvault-api-apps implements app info, installations (list/get/delete/suspend/token), repo/org/user installation lookups and the user's installations; not mounted in gitvault-server. App registration CRUD, manifests, OAuth app management/grants, marketplace listings and sponsors have no Rust endpoint.

## 2. Legacy packages

Paths relative to /work/frontend/packages. No Relay / fetch-graphql in any of them.

| Package | What it renders | Main components (tsx) | Data / API consumed |
|---|---|---|---|
| marketplace-react | Marketplace index/search, app listing, action listing | routes Index, ShowApp, ShowAction; components IndexAndSearchContent, ResultList, Filters, MarketplaceItem, ListingLayout, apps/{Header, InstallDialog, pricing-plans, TransparencySection, Sidebar}, actions/StarButton (65) | jsonRoutes `/marketplace`, `/marketplace.html`, `/marketplace/:slug`, `/marketplace/actions/:slug`, `/marketplace/models/catalog` (marketplace-react.ts:11-15; models catalog is out of scope). Fetch: verifiedFetch('/marketplace/recently-added') (components/IndexAndSearchContent.tsx:33); POST `/marketplace/{slug}/transparency_report_exports` (components/apps/transparency/ExportButton.tsx:23); `{repo}/star` / `{repo}/unstar` (components/actions/StarButton.tsx:33, :41) |
| marketplace-common | Shared search/filter hooks for marketplace and models | 18 | verifiedFetchJSON(path) search results (hooks/use-fetch-search-results.ts:58); verifiedFetchJSON('/models/search-filters') (hooks/use-models-search-filters.ts:39, out of scope) |
| marketplace-security-compliance-trader-self-certification-element | Catalyst element on listing security/compliance form | 0 | Rails form (controllers/marketplace_listing_security_and_compliance_controller.rb) |
| integration-agent-form-element | Catalyst element on app settings forms (OIDC fields toggle, agent/skill blocks: views/integrations/settings/_oidc.html.erb:17-20, copilot.html.erb) | 0 | Rails form |
| workload-federation (from enterprise-admin) | Workload identity federation policies for an org-owned GitVault App | PoliciesIndex/New/Edit + claim field controls (14) | jsonRoutes `/organizations/:organization_id/settings/apps/:id/workload_federation_policies[/new\|/:policy_id/edit]` (workload-federation/routes/*.ts) |
| sponsors-signup | Sponsors profile signup form | SignupForm (9) | verifiedFetch(formData.formAction) (SignupForm.tsx:67) |
| sponsors-explore-filter | Explore sponsorable projects filter | 5 | props |
| sponsors-dashboard-your-sponsors | Maintainer dashboard "your sponsors" list | 1 | props |
| sponsors-meet-the-team-list | Sponsors profile team list | 2 | props |
| sponsors-newsletters | Sponsor newsletters list | 1 | props |
| your-sponsorships | Sponsor's own sponsorships list + export | 3 | verifiedFetchJSON(`/orgs/{login}/sponsoring/sponsorships_exports`), `/sponsors/{login}/sponsorships` |
| sponsor-org-dependencies | Org sponsoring: dependencies to sponsor + export | 4 | verifiedFetchJSON(`/orgs/{org}/sponsoring/sponsorships_dependencies_exports`) |

Related elsewhere: repo-sponsor-button (repo area, "Sponsor" button on repos).

## 3. web/src today
None. No route (web/src/app/App.tsx:51-55), no component, no API call (web/src/api/client.ts).

## 4. Missing

| Page / feature | Components needed | Backend endpoints | Rust status |
|---|---|---|---|
| Public app page (`/apps/:slug`) with install button | app header, description, permissions, install CTA | GET /app/{app_id} (public `/apps/{slug}` rewritten by rules.rs:265 -> :463 `keys.app_by_slug`) | implemented in gitvault-api-apps, not mounted (apps lib.rs:164) |
| Installed apps for user (`/settings/installations`) | installations list, configure, uninstall | GET /user/installations; GET /user/installations/{id}/repositories | implemented, not mounted (apps lib.rs:188, :190); add/remove repo (PUT/DELETE /user/installations/{id}/repositories/{repo_id}) missing |
| Org installed apps (`/organizations/:org/settings/installations`) | list, configure | list org installations | missing; only GET /organizations/{organization_id}/installation for the calling app (apps lib.rs:182, not mounted) |
| Repo integrations page | installation info | GET /repositories/{repository_id}/installation | implemented, not mounted (apps lib.rs:180) |
| App owner admin: installations list, suspend, delete | installations table | GET /app/installations; GET,DELETE /app/installations/{id}; PUT,DELETE .../suspended; POST .../access_tokens | implemented, not mounted (apps lib.rs:166-178) — app-authenticated (JWT) endpoints, not normally called from a browser session |
| App registration / settings (`/settings/apps`, new app, permissions & events, private keys, webhook config, advanced/transfer) | app form, permissions selector, key list, webhook settings | app CRUD, manifests (`/app-manifests/{code}/conversions`), `/app/hook/config`, `/app/hook/deliveries` | missing |
| Workload federation policies (port workload-federation) | policies list/form | Rails-only JSON | missing |
| OAuth apps (`/settings/developers`, `/settings/applications` authorized apps) | app list/form, client secrets, authorized list, revoke | OAuth app CRUD, `/applications/{client_id}/grant`, `/applications/{client_id}/token` | missing |
| Marketplace index/search/listing (port marketplace-react, marketplace-common) | Index, ResultList, Filters, ShowApp, ShowAction, InstallDialog, pricing plans | marketplace listings, plans, search; `/marketplace_listing/*` | missing |
| Marketplace action listing star button | StarButton | PUT/DELETE /user/starred/{owner}/{repo} | implemented in gitvault-api-repo-admin, not mounted (repo-admin lib.rs:198) |
| Sponsors (signup, profile, dashboard, explore, your sponsorships, org sponsoring) | port sponsors-* and your-sponsorships | sponsors listings/tiers/sponsorships (legacy was GraphQL/Rails, no REST) | missing (and Rust has no GraphQL endpoint) |

## 5. Notes / reassignments
- Moved IN: workload-federation (from enterprise-admin; it is GitVault App settings).
- Moved OUT: integration-permission-selector to settings (used only by personal_access_tokens views: _grant_form, _select_access, _reselect_access); app-uuid to other (React app instance uuid helper used by react-core, turbo, memex; app-uuid/*.ts:10-20).
- integration-agent-form-element and the Copilot listing requirement in marketplace-react (components/CopilotListingRequirement.tsx) touch Copilot agent apps; those parts are out of scope.
- web/LEGACY_MAP.md:75 lists sponsors as "out of scope" (planning claim).
