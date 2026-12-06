# Actions — frontend coverage

## 1. Summary
- Legacy: 24 packages, after removing `environment` and adding `editor-actions-sidebar` (see section 5). They contain about 170 non-test `.tsx` files. The largest are actions-metrics (26), actions-workflows (23), network-configurations (21), actions-oidc-configuration (15) and gitvault-hosted-runners-settings (14).
- None of these packages uses Relay GraphQL. They are jsonRoutes over Rails web URLs, plus verifiedFetch calls to Rails endpoints. Most of the Actions UI in legacy is still Rails ERB: the run detail page, step logs, artifacts, caches, environments and org runners have no React package. React only covers the jobs list partial (`actions-run-jobs-list`).
- web/src coverage is **none**.
- Rust backend: repo-scoped REST is implemented in **gitvault-api-actions but not mounted**. That covers workflows, runs, jobs, logs, artifacts, repo and environment secrets and variables, repo runners, retention and cache usage. Deployments live in gitvault-api-checks (also not mounted).
- Missing in Rust: org/enterprise runners and runner groups, org secrets and variables, environments CRUD, OIDC, hosted runners, custom images, network configurations, metrics, data stream, caches list, and workflow usage.

## 2. Legacy packages

| Package | Path | Renders | Main components | Data / API consumed |
|---|---|---|---|---|
| actions-workflows | packages/actions-workflows (23 tsx) | Data-router app (registerDataRouterApp): repo Actions landing with a workflow sidebar, the all-runs list, the per-workflow runs list, dispatch, enable/disable, pinning, status badge | routes/workflows-layout, all-workflow-runs, workflow-runs; components/ActionsPageHeader, WorkflowSidebar, WorkflowSidebarFooter, WorkflowDispatchMenu/Dialog, StatusBadgeDialog, workflow-runs/{WorkflowRunsPage, WorkflowRunsList, WorkflowRunListItem, WorkflowRunsFilter, WorkflowRunDeleteDialog} | **Web routes**: `/:owner/:repo/actions` (routes/workflows-layout-route.ts:62, all-workflow-runs-route.ts:5) and `/:owner/:repo/actions/workflows/:workflowFileName/*` (workflow-runs-route.ts:5). **Fetches**: GET `/{o}/{r}/actions/_layout?page=` for sidebar pagination (hooks/use-workflow-pagination.ts:42). PUT/DELETE `/{o}/{r}/actions/pinned_workflows[/{id}]` (use-workflow-pinning.ts:21-24). POST `/{o}/{r}/actions/workflows/{id}/disable` (use-workflow-disable.ts:19). Enable (use-workflow-enable.ts:40). GET `/{o}/{r}/actions/manual` for the dispatch definition (use-workflow-dispatch-definition.ts:47). POST dispatch form (WorkflowDispatchDialog.tsx:40). PUT/DELETE run actions such as cancel, rerun and delete (hooks/workflow-runs/use-workflow-run-actions.ts:14-15). GET the delete warning as HTML (WorkflowRunDeleteDialog.tsx:33). GET filter suggestion providers for actor, branch, event and status (workflow-runs-filter-providers.ts:62-64). Links to `/actions/new`, `/actions/caches`, `/actions/usage`, `/actions/performance` (WorkflowSidebarFooter.tsx:33-48). Plus the survey and banner dismissals |
| actions-run-jobs-list | packages/actions-run-jobs-list (4) | Partial `actions-run-jobs-list`: the job graph/list on the run summary page | ActionsRunJobsList | GET liveUpdateUrl with Accept JSON (ActionsRunJobsList.tsx:121). GET `jobGroupsFetchUrl&batch=&size=` (ActionsRunJobsList.tsx:275). Both URLs come from Rails props |
| actions-ci-findings | packages/actions-ci-findings (1) | Partial on the Actions job page showing CI failure findings (Copilot-flavoured) | ActionsCiFindings, reusing mergebox FailureAnalysisPanel | `ciFindingsPath` prop |
| fix-workflow-button | packages/fix-workflow-button (2) | Partial "fix workflow" button (creates a fix job, likely Copilot) | — | POST path (hooks/use-create-fix-workflow-job.ts:60) |
| actions-secrets-variables-list | packages/actions-secrets-variables-list (6) | Partial `actions-secrets-variables-list`: secrets and variables table with create, edit and delete dialogs, at repo, environment and org scope | ActionsSecretsVariablesList, FormDialog, DeleteDialog | Rails-provided `crudUrls` (editUrls/deleteUrls) and `environmentUrls` props. verifiedFetch on them (FormDialog.tsx:98, DeleteDialog.tsx:65) |
| repository-runners | packages/repository-runners (13) | Partial `repository-runners`: repo Settings → Actions → Runners (hosted and self-hosted lists) | RepositoryRunners | GET `fetchRunnersBasePath` (hooks/use-runners.ts:19). Links gitvaultHostedRunnersPath and selfHostedRunnersPath (RepositoryRunners.tsx:9-11) |
| gitvault-hosted-runners-settings | packages/gitvault-hosted-runners-settings (14) | Navigator app: org/enterprise create and edit hosted (larger) runner | views/* | Routes `/organizations/:organization_id/settings/actions/gitvault-hosted-runners/new` and `/:runner_id/edit`, plus the enterprise equivalents (gitvault-hosted-runners-settings.ts:11-23). verifiedFetchJSON (services/runner.ts:8), publicIpInfoPath (RunnerPublicIpCheckbox.tsx:29) |
| gitvault-hosted-runners-shared | packages/gitvault-hosted-runners-shared (1) | Shared types and components for hosted runners | — | — |
| actions-larger-runners-policy | packages/actions-larger-runners-policy (2) | Partial: enterprise/org larger-runner policy | ActionsLargerRunnersPolicy | PUT props.action (ActionsLargerRunnersPolicy.tsx:128) |
| custom-images | packages/custom-images (10) | Navigator app: org/enterprise custom runner images and versions | — | Routes `/organizations/:organization_id/settings/actions/custom-images[/:image_id/versions]` and the enterprise equivalents (custom-images.ts:11-23). verifiedFetchJSON (services/custom-images.ts:6) |
| custom-images-stafftools | packages/custom-images-stafftools (10) | Stafftools custom images | — | `/stafftools/:user_id/custom_images[/:image_definition_id]`, `/stafftools/enterprises/:slug/custom_images...` |
| actions-custom-images-policy | packages/actions-custom-images-policy (2) | Partial: custom image policy and org selection | ActionsCustomImagesPolicy, OrgSelectionDialog | PUT props.action (ActionsCustomImagesPolicy.tsx:84, OrgSelectionDialog.tsx:60) |
| actions-custom-images-retention-policy | packages/actions-custom-images-retention-policy (1) | Partial: image retention policy | — | PUT update_custom_image_retention_policy_path (:116) |
| network-configurations | packages/network-configurations (21) | Navigator app: Azure private networking for hosted runners (org/enterprise) and hosted compute networking policy, plus stafftools | — | `/enterprises/:business/settings/network_configurations[...]`, `/organizations/:organization/settings/network_configurations[...]`, `/enterprises/:business/settings/hosted_compute_networking`, stafftools variants (network-configurations.ts:15-59). Fetches create/update/find/delete (helpers/network-configuration-helpers.ts:82,139; components/DeleteDialog.tsx:56; AddPrivateNetworkDialog.tsx:62) |
| network-configurations-model | packages/network-configurations-model (ts) | Types | — | — |
| network-configurations-select-panel | packages/network-configurations-select-panel (1) | Partial select panel | — | props |
| actions-oidc-configuration | packages/actions-oidc-configuration (15) | Data-router app: OIDC subject-claim customization | components/SubjectClaimCustomization … | Routes `/:owner/:repo/settings/actions/oidc-configuration`, `/organizations/:org/settings/actions/oidc-configuration`, `/enterprises/:business/settings/actions/oidc-configuration`. PUT `${basePath}/${suffix}` (hooks/use-oidc-configuration-mutation.ts:19,41). POST `${basePath}/check-template-validity` (SubjectClaimCustomization.tsx:55) |
| actions-metrics | packages/actions-metrics (26) | Navigator app: Actions usage and performance metrics | views/*, common/services/data-service.ts | `/:owner/:repo/actions/metrics/{usage,performance}`, `/orgs/:org/actions/metrics/...`, `/enterprises/:slug/actions/metrics/...` (actions-metrics.ts:18-43). verifiedFetchJSON wrapper (common/services/data-service.ts:104-121) |
| actions-data-stream | packages/actions-data-stream (13) | Navigator app: org/enterprise Actions data stream sinks (list, new, edit, pause/resume, test) | SinkList, SinkForm, TestConnectionButton, PauseResumeDialog, DeleteDialog | `/organizations/:org/settings/actions/data-stream[/new\|/:id/edit]` and the enterprise equivalents (actions-data-stream.ts:18-49). POST test connection, PUT `${basePath}/${id}/{pause\|resume}`, DELETE `${basePath}/${id}` |
| actions-repos-picker | packages/actions-repos-picker (1) | Partial repo picker for policies | — | props |
| actions-survey | packages/actions-survey (1) | Survey banner | ActionsSurvey | POST dismiss/open callback paths |
| actions-announceable-search-result-summary-element | packages/... (catalyst) | a11y announcement of the search result count (marketplace/workflow search) | — | DOM |
| deploy-form | packages/deploy-form (4) | Data-router app `/:user_id/:repository/deploy`: deploy a static site to Pages via a workflow | routes/DeployForm | POST `/{o}/{r}/deploy/start` (DeployForm.tsx:690). GET `/deploy/{runId}/status` (:320). POST `/deploy/{runId}/cancel` (:237). PUT `/{o}/{r}/settings/pages/build_type` (:715). Web commit save (:859) |
| editor-actions-sidebar | packages/editor-actions-sidebar (ts only, moved in from "other") | Workflow-editor marketplace sidebar (classic DOM) | — | HTML fragments from `data-workflow-editor-sidebar-url` (actions-sidebar.ts:8-18) |

Pages with no legacy React package (Rails ERB, likely): run summary and graph (except the jobs-list partial), job step logs viewer, artifacts list, caches, org/enterprise runners and runner groups, environments list and settings (protection rules, secrets and variables use the partial above), workflow file editor, and the "new workflow" template chooser.

## 3. web/src today
None. App.tsx:51-55 has no actions route. RepoPage tabs (RepoPage.tsx:14-20) have no Actions tab. client.ts has no actions methods and is GET only.

## 4. Missing
Legend: **served** = gitvault-api core, mounted. **crate X, not mounted** = router in crates/api/X, not merged by gitvault-server (see brief). **missing** = no route. In gitvault-api-actions, `{r}` = `/repositories/{id}` (lib.rs:98). Public `/repos/{o}/{r}/actions/...` is rewritten through rules.rs:172/:361.

### 4.1 Workflows list and per-workflow runs (`/:o/:r/actions`, `/actions/workflows/:file`)
- Components: sidebar with the workflow list (pin, disable state), runs list (status icon, event, branch, actor, duration), filters (actor, branch, event, status), pagination, "Run workflow" dispatch dialog (inputs from YAML `workflow_dispatch`), enable/disable, status badge dialog.
- Endpoints, all in **gitvault-api-actions, not mounted**:

  | Endpoint | Location |
  |---|---|
  | GET {r}/actions/workflows | lib.rs:101 |
  | GET {r}/actions/workflows/{id} | :102 |
  | PUT …/enable, PUT …/disable | :103, :104 |
  | POST …/dispatches | :105 |
  | GET …/workflows/{id}/runs | :107 |
  | GET {r}/actions/runs | :108 |

- Dispatch input definitions (legacy `/actions/manual`) are **missing**. The UI could parse the workflow YAML from GET /contents (**served**, git_objects/mod.rs:90-92).
- Pinned workflows are **missing**.
- Filter suggestions: branches are **served** (branches/mod.rs:75). Actor and event suggestions are missing (likely client-side from the runs list).

### 4.2 Run detail (summary, jobs, graph)
- Components: run header (status, trigger, duration, re-run menu, cancel, delete), jobs list and graph (port of actions-run-jobs-list), annotations, artifacts section, pending approval banner.
- Endpoints, all in **gitvault-api-actions, not mounted**:

  | Endpoint | Location |
  |---|---|
  | GET/DELETE {r}/actions/runs/{run_id} | lib.rs:109 |
  | POST approve | :112 |
  | POST rerun | :113 |
  | POST retry | :114 |
  | POST rerun-failed-jobs | :115 |
  | POST cancel | :116 |
  | POST force-cancel | :117 |
  | GET {r}/actions/runs/{run_id}/jobs | :119 |

- Run attempts listing (`/runs/{id}/attempts/{n}`) is **missing**. Only attempt logs exist (:111).
- Per-job rerun (`/jobs/{id}/rerun`) is **missing**.
- Annotations come from check runs (gitvault-api-checks, not mounted, lib.rs:126). Annotations listing is missing.
- Live updates are **missing**.

### 4.3 Job / step logs
- Components: log viewer (steps collapsible, ANSI colouring, line anchors, search, timestamps), download logs.
- Endpoints, all in **gitvault-api-actions, not mounted**:
  - GET {r}/actions/jobs/{job_id} for steps (lib.rs:120)
  - GET/DELETE {r}/actions/runs/{id}/logs as a zip (:110)
  - GET …/attempts/{attempt}/logs (:111)
- Per-job logs (`/actions/jobs/{id}/logs`) are **missing**, and so is streaming/live logs. The viewer would need to unzip run logs client-side.

### 4.4 Artifacts
- Components: artifacts table on the run page (name, size, expiry, download, delete).
- Endpoints, all in **gitvault-api-actions, not mounted**:
  - GET {r}/actions/artifacts (lib.rs:122)
  - GET …/runs/{id}/artifacts (:123)
  - GET/DELETE …/artifacts/{id} (:124)
- Artifact download (`/artifacts/{id}/{archive_format}`) is **missing**.

### 4.5 Secrets and variables (repo, environment, org)
- Components: port of actions-secrets-variables-list (tabs Secrets/Variables, table, FormDialog, DeleteDialog). Client-side sealed-box encryption of secret values with the repo public key.
- Repo and environment endpoints, all in **gitvault-api-actions, not mounted**:
  - GET {r}/actions/secrets/public-key (lib.rs:129)
  - GET {r}/actions/secrets (:130)
  - GET/PUT/DELETE {r}/actions/secrets/{name} (:131)
  - environment secrets (:135-137)
  - GET/POST {r}/actions/variables (:142)
  - GET/PATCH/DELETE {r}/actions/variables/{name} (:146)
  - environment variables (:150, :154)
- Org-level secrets and variables (`/organizations/{id}/actions/secrets|variables`, selected repositories) are **missing**.

### 4.6 Runners (repo, org, enterprise) and runner groups
- Components: port of repository-runners (hosted and self-hosted tabs), runner detail (labels, status, busy), "New self-hosted runner" instructions (registration token), remove runner, runner groups (org).
- Repo endpoints, all in **gitvault-api-actions, not mounted**:
  - GET {r}/actions/runners (lib.rs:159)
  - POST registration-token (:160)
  - POST remove-token (:161)
  - GET/DELETE {r}/actions/runners/{id} (:162)
  - labels GET/POST/PUT/DELETE (:166), DELETE label (:173)
- Runner scale-set back-compat shims exist in the rewrite layer (rules.rs:331-342, :656-674), and they rewrite to `/actions/runner-groups/{id}/runners`. No router serves that target (**missing**).
- Org/enterprise runners, runner groups and runner downloads are **missing**. The domain model exists in crates/domain/gitvault-actions/src/runners.rs:1-5 but has no API.

### 4.7 Hosted runners, custom images, network configurations, larger-runner policies
- Components: ports of gitvault-hosted-runners-settings, custom-images, actions-custom-images-*-policy, actions-larger-runners-policy, network-configurations.
- Rust: **missing** entirely. There are no hosted-runner, custom-image or network-configuration routes in any crates/api crate (grep for oidc, hosted runner, runner group, custom image and network config finds only domain and audit code).

### 4.8 OIDC configuration
- Components: port of actions-oidc-configuration (subject claim template editor, validity check), at repo, org and enterprise scope.
- Rust: **missing**. There is no `/actions/oidc/customization/sub` route in any API crate.

### 4.9 Metrics, usage, caches, data stream
- Metrics (actions-metrics usage and performance) are **missing**.
- Cache usage: GET {r}/actions/cache/usage is in **gitvault-api-actions, not mounted** (lib.rs:180). The caches list and delete (`/actions/caches`) are **missing**.
- Workflow and run timing (`/timing`) is **missing**.
- Actions data stream (actions-data-stream) is **missing**.

### 4.10 Actions settings (repo)
- Components: Settings → Actions → General (permissions, retention, fork PR approval).
- GET {r}/actions/permissions and GET/PUT …/artifact-and-log-retention are in **gitvault-api-actions, not mounted** (lib.rs:175-176).
- PUT permissions, allowed actions, workflow token permissions and fork-PR settings are **missing**.

### 4.11 Environments and deployments
- Components: environments list, environment detail (protection rules, required reviewers, wait timer, branch policies, secrets and variables via 4.5), deployments list and timeline, deployment review (approve/reject).
- Environments CRUD (`{r}/environments[/{name}]`) and deployment protection rules / branch policies are **missing**. The only environment-scoped routes are the secrets and variables in gitvault-api-actions (lib.rs:135-154).
- Deployments are in **gitvault-api-checks, not mounted**:
  - GET/POST /repositories/{id}/deployments (lib.rs:134)
  - GET/DELETE …/{deployment_id} (:136)
  - GET/POST …/statuses (:141)
  - GET …/statuses/{status_id} (:146)
- Pending deployments review (`/actions/runs/{id}/pending_deployments`) is **missing**.
- deploy-form (Pages deploy via Actions): Pages builds and deployments are in gitvault-api-pages, not mounted (lib.rs:90-101). The legacy `/deploy/start|status|cancel` web endpoints are **missing**.

### 4.12 Cross-cutting
- web/src/api/client.ts needs write methods (POST, PUT, PATCH, DELETE), plus binary/zip download for logs and artifacts.
- gitvault-server must merge `gitvault_api_actions::routes()` and `gitvault_api_checks::routes()`. Currently only gitvault-api core is merged (brief: app.rs:458-469).

## 5. Notes / reassignments
- **environment** moved out to *other*. packages/environment/environment.ts is the app bootstrap: browser-support polyfills, fetch patches and failbot. It has nothing to do with deployment environments.
- **editor-actions-sidebar** moved in from *other*. It is the workflow-editor marketplace sidebar (actions-sidebar.ts:8).
- **deploy-form** is Pages deploy via Actions. I kept it here, but it could move to a Pages/repo-settings area.
- **custom-images-stafftools** and the stafftools routes of network-configurations could move to enterprise-admin (stafftools). I kept them here.
- **actions-ci-findings** and **fix-workflow-button** look Copilot-driven (CopilotIcon, failure analysis), so they are borderline out of scope.
- The PR checks tab and merge box (pulls area) depend on the run approve and re-run endpoints listed here.
- Uncertain: the run, logs and artifacts pages are assumed to be Rails-rendered because no React package handles `/actions/runs/` routes (grep found none outside Copilot packages). I did not confirm this against /work/decoded views.
