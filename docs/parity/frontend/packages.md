# Packages — frontend coverage

## 1. Summary
- Legacy: 2 React packages, and neither is the main package registry UI. `artifact-registry` is the org artifact metadata/attestations pages. `package-firewall-enterprise-settings` is an enterprise policy page. The registry pages themselves (`/orgs/:org/packages`, `/:owner/packages/:ecosystem/package/:name`, versions, settings) are **server-rendered Rails** (`registry_two/*`, decoded config/routes.rb:843, 2268-2319). Two small DOM modules live in app/assets/modules/gitvault/packages/.
- web/src coverage: **none**.
- Backend: the `gitvault-api-packages` REST API (list/get/delete/restore packages and versions for the authenticated user, a user, or an org) is implemented but **not mounted**. There is nothing for artifact metadata or the package firewall.

## 2. Legacy packages and code

| name | path | what it renders | main components | data/API consumed |
|---|---|---|---|---|
| artifact-registry | packages/artifact-registry (16 TS files, 10 tsx) | Org "Artifacts" index and detail: artifact list with search/sort/paging, source repo, storage registry records, deployment records, attestations | ArtifactRegistryIndex, ArtifactRegistryShow, ArtifactsList/ArtifactListItem, StorageRegistry, DeploymentRecordList(+Item), RegistryAttestationsList, SourceRepo, SidebarNav (links to `/orgs/:org/packages`, SidebarNav.tsx:15) | `registerDataRouterApp` (artifact-registry.ts:12). Routes with `mainQuery` JSON payloads (routes/artifact-registry-route.ts): `/orgs/:org/artifacts` with `q`, `page` (:8-17) and `/orgs/:org/artifacts/:id` (:26-27). Payload types in types.ts (Artifact, StorageRecord, RegistryAttestation, deployment records). No other fetch, no GraphQL. |
| package-firewall-enterprise-settings | packages/package-firewall-enterprise-settings (23 TS files, 11 tsx) | Enterprise policy for the package firewall: policy settings tab (per-registry configuration) and package allow/deny overrides (max 256, constants.ts:9) | PackageFirewallEnterpriseSettingsRoute, PolicySettingsTab, RegistryConfigurationCard, PackageOverridesTab/List, AddPackageRuleDialog, DeleteOverrideDialog, OverridesNavCard, PatternExamples | `registerDataRouterApp` (package-firewall-enterprise-settings.ts:12); route `/enterprises/:enterprise/settings/policies/package_firewall` (routes/package-firewall-enterprise-settings-route.ts:10). verifiedFetch/reactFetchJSON: GET/PATCH `/enterprises/{slug}/settings/policies/package_firewall` (queries/use-policy-query.ts:11-19, update-policy.ts:19, PolicySettingsTab.tsx:235); GET `.../package_firewall/overrides?type=` (use-overrides-query.ts:12-29); POST `.../overrides` (add-override.ts:32); POST `.../overrides/delete` (remove-override.ts:7-9). |

Non-React legacy code: app/assets/modules/gitvault/packages/repo-linking.ts and repository-selection-input.ts (the "link package to repository" picker; loads more rows as HTML from the button's `data-url`, repository-selection-input.ts:26-35). Rails registry web routes (decoded config/routes.rb): org packages index (:843), `registry_two/packages#index` / ecosystem index (:2270-2271), package view (:2315), versions (:2316), restore package/version (:2306-2307), repo link dialog/update/remove (:2310-2312), package settings (:2274+), edit description (:2318-2319).

## 3. web/src today
None.

## 4. Missing

Rust routes: crates/api/gitvault-api-packages/src/lib.rs. `scope_routes` (:104-123) is mounted three times by `routes()` (:126-131): under `/user` (authenticated user), `/user/{user_id}` (reached from `/users/{login}` by rewrite rules.rs:229/443) and `/organizations/{organization_id}` (from `/orgs/{org}`, rules.rs:198/393). None of these are merged in gitvault-server (app.rs:458-469).

| page / feature | components needed | backend endpoint | Rust status |
|---|---|---|---|
| Packages list (user / org), filtered by type | list, type filter, visibility labels | GET {scope}/packages?package_type= (lib.rs:109) | implemented in gitvault-api-packages, not mounted |
| Repo "Packages" sidebar/list | list | none (no `/repositories/{id}/packages` route) | missing (could filter user/org lists by repository on the client) |
| Package page (description, install snippet, readme, repo link, stats) | header, install instructions per ecosystem, markdown readme | GET {scope}/packages/{type}/{name} (lib.rs:111) | implemented in gitvault-api-packages, not mounted. Readme, download stats and install metadata are likely not in the REST body. |
| Versions list (active / deleted) | table, state tabs | GET .../versions (lib.rs:115) | implemented in gitvault-api-packages, not mounted |
| Version detail | page | GET .../versions/{version_id} (lib.rs:117-120) | implemented in gitvault-api-packages, not mounted |
| Delete / restore package | danger-zone dialog | DELETE .../{name} (lib.rs:111), POST .../restore (lib.rs:113) | implemented in gitvault-api-packages, not mounted |
| Delete / restore version | row actions | DELETE .../versions/{version_id} (lib.rs:117-120), POST .../versions/{version_id}/restore (lib.rs:122) | implemented in gitvault-api-packages, not mounted |
| Package settings: visibility, access (repos/teams/users), link/unlink repository, edit description | settings page, repo picker | none | missing |
| Org artifacts index/detail (artifact-registry) | ported components above | artifact metadata, storage records, deployment records, attestations: no route in any crate (grep for artifact_metadata, storage_record, deployment_record and attestation under crates/ finds no API) | missing |
| Enterprise package firewall policy + overrides | ported components above | none (no `package_firewall` in crates/) | missing |
| Registry protocol endpoints (npm/container push/pull) | not UI | none | missing (out of scope for the frontend) |

## 5. Notes / reassignments
- `package-firewall-enterprise-settings` is an enterprise policy page and could move to **enterprise-admin**. I kept it here because it is about packages. Listed as a possible reassignment, not done.
- `artifact-registry` is supply-chain/attestation metadata and only links to packages. Kept here.
- `mcp-registry` (an MCP server registry, has a "packages-remotes-table") is not a package registry. It stays out of scope (Copilot).
