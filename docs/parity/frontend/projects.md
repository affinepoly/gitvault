# Projects — frontend coverage

## 1. Summary
- Legacy: 7 packages in this area after one move out (workbench goes to out-of-scope). The core is `memex` (Projects v2: table, board and roadmap views, insights, workflows, settings, archive; 1165 TS files, 552 tsx), plus `repository-projects` (a repo's Projects tab), the generic `board`/`board-core` libraries, and helpers.
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: `gitvault-api-projects` implements a subset of the Projects v2 REST API (list/get projects, fields, items, drafts, create view, view items) for users and orgs. It is **not mounted**. Most of what memex uses (its 73 `/memexes/:id/...` web endpoints, project create/update/delete, views update/delete, charts, workflows, collaborators, statuses, live updates, one GraphQL mutation) is **missing**.

## 2. Legacy packages

| name | path | what it renders | main components | data/API consumed |
|---|---|---|---|---|
| memex | packages/memex/src/client | Projects v2 app mounted as the `ProjectsV2` custom element (client/index.tsx:16, `createRoot` at :24). Table, board and roadmap views; side panel item editor; omnibar/add items; filter bar; slicer panel; group-by/sort/field sum; insights charts; workflows (automation); settings (fields, custom fields, access/collaborators); archive; status updates; templates; project migration overlay; live updates over alive | components/table, board, roadmap, side-panel, omnibar, filter-bar, slicer-panel, insights, automation, view-options, top-bar, status-updates, template-dialog; pages/archive, insights, roadmap, settings | **Client routes** (client/routes.tsx:130-160): `/:ownerType/:ownerIdentifier/projects/:projectNumber` plus `/views/:viewNumber`, `/workflows[/:workflowClientId]`, `/settings`, `/settings/fields/:fieldId`, `/settings/custom-fields`, `/settings/access`, `/insights[/:insightNumber]`, `/archive`. **Fetches**: every endpoint URL comes from server-embedded JSON read with `getApiMetadata('<key>')` (helpers/api-metadata). There are 73 keys in client/api/**, for example `memex-refresh-api-data` (api/memex/api-get-all-memex-data.ts:31,50), `memex-paginated-items-get-api-data` (api/memex-items/api-get-paginated-items.ts:29), `memex-item-create/update/delete/archive/unarchive/convert-issue`, `memex-item-create-bulk`, `memex-column-create/update/delete`, `memex-column-option-*`, `memex-view-create/update/delete`, `memex-chart-create/show/update/delete`, `memex-workflow-create/update`, `memex-status-*`, `memex-collaborators`, `memex-add/remove-collaborators`, `memex-get/update-organization-access`, `memex-get/update-sidepanel-item*`, `memex-comment-on-sidepanel-item`, `memex-migration-*`, `memex-notification-subscription-*`, `memex-preview-markdown`, `memex-template`, `memex-custom-templates`, `memex-update`, `memex-delete`, `search-repositories`, `search-issues-and-pulls`, `count-issues-and-pulls`, `suggested-repositories`, `stats-post`. These resolve to Rails routes under `scope "/memexes/:memex_id"` (decoded config/routes.rb:617-710: views :618-620, charts :626-630, columns :632-638, paginated_items/items :640-658, migrate :660-663, side_panel_item :665-671, column_options :681-683, workflows :685-689, settings/collaborators :696-701, statuses :703-706, notifications :708-709) and org routes `projects/beta/...` (routes.rb:873-878). **GraphQL**: one Relay mutation, `deleteProjectV2WorkflowByNumberMutation` (components/automation/mutations/delete-project-v2-workflow-by-number-mutation.ts:24-27). **Live**: alive channel (components/live-update.tsx:14-19). |
| repository-projects | packages/repository-projects (25 TS files, 12 tsx) | A repo's Projects tab: open/closed lists, templates toggle, search, sort, new project, link/unlink project, copy project | RepositoryProjectsPage, ProjectList, ProjectRow, ProjectRowActionMenu, NewProjectForm, LinkProjectDialog, CopyProjectDialog, ProjectSortMenu, ProjectSearchInput, OpenClosedProjects | Rendered inside issues-react/pages/RepositoryProjectsPage.tsx and issues/routes/RepositoryProjectsPage.tsx (no app of its own). verifiedFetchJSON: GET `/{owner}/{repo}/projects?…` (queries/projects.ts:63); `/{owner}/{repo}/projects/templates` (OpenClosedProjects.tsx:28); POST `/{owner}/{repo}/projects/beta/unlink/{projectId}` (use-unlink-project.ts:39); `/{owner}/{repo}/projects/beta/upsert` (use-upsert-project-links.ts:68, NewProjectForm.tsx:29); `/{owner}/{repo}/projects/beta/suggestions/projects` (project-suggestions.ts:42); `/{ownerSegment}/{login}/projects/beta/{n}/copy` (use-copy-project.ts:45); `/memexes/{id}/suggested_organizations` (copy-project-owners.ts:44). |
| board | packages/board (18 TS files, 12 tsx) | Generic virtualized board (columns x rows, cards, drag, paging, skeletons) | Board, BoardWindow, BoardColumnFrame, BoardCardFrame, BoardRowFrame, BoardDraggedCard, BoardPaging | none (presentational). Its only consumer is the issues package's saved-view board (issues/components/board/generic/BoardSurface.tsx:1-3, SavedViewBoard.tsx:1-2); memex has its own components/board. |
| board-core | packages/board-core (47 TS files, 6 tsx) | Hooks for board: data, selection, cells, paging, reporting | use-board-data, use-board-root, BoardSelectionProvider, use-board-*-paging | none. Imported by board and by issues/components/board/* (e.g. to-board-data.ts:1). |
| copy-project-element | packages/copy-project-element | Catalyst `<copy-project>` (copy-project-element.ts:4), used by the server-rendered "copy project" form | 1 TS file | DOM only |
| memex-feature-flags | packages/memex-feature-flags | feature flag helpers for memex | 1 TS file | imported by 5 memex files |
| memex-field-validators | packages/memex-field-validators | field value validators | 2 TS files | none; imported by 4 memex files and issue-metadata/components/projects/fields/NumberField.tsx |

Server-rendered (no React): org/user projects index and templates (`orgs/memexes#…`, routes.rb:850-878), project create (`POST memexes`, :870), project edit (:852).

## 3. web/src today
None. There is no projects tab in RepoPage.tsx:14-20.

## 4. Missing

Rust routes: crates/api/gitvault-api-projects/src/lib.rs. `routes()` (:132-135) mounts `mount()` (:137-150) at `/user/{owner_id}/projectsV2` and `/organizations/{owner_id}/projectsV2` (public `/users/{login}/projectsV2` and `/orgs/{org}/projectsV2` reach them through the rewrite, rules.rs:229/443 and :198/393). Nothing is merged by gitvault-server (app.rs:458-469). There is no GraphQL endpoint (brief).

| page / feature | components needed | backend endpoint | Rust status |
|---|---|---|---|
| User/org projects index (open/closed, search, templates) | list, search, sort | GET {base} (lib.rs:139) | implemented in gitvault-api-projects, not mounted. Templates and closed/open filtering are unverified. |
| Create project / copy / from template | new project dialog, template picker | none (no POST {base}) | missing |
| Project settings: title, description, README, visibility, close/reopen, delete | settings page | none (no PATCH/DELETE {base}/{number}) | missing |
| Project header / load | top bar | GET {base}/{number} (lib.rs:140) | implemented in gitvault-api-projects, not mounted |
| Fields (columns): list, add, get | add field menu, field settings | GET/POST {base}/{number}/fields (lib.rs:141), GET .../fields/{field_id} (lib.rs:142) | implemented in gitvault-api-projects, not mounted |
| Update/delete field, single-select options, iterations | field settings page | none | missing |
| Table view (items, cell editing, sort/group/filter, field sums) | virtualized table, cell editors, filter bar | GET/POST {base}/{number}/items (lib.rs:143) with `q` and field_ids (handlers.rs:247-271); GET/PATCH/DELETE .../items/{item_id} (lib.rs:144) | implemented in gitvault-api-projects, not mounted. Grouping, sorting and field sums are client-side or missing. |
| Add draft issue | omnibar | POST {base}/{number}/drafts (lib.rs:148) | implemented in gitvault-api-projects, not mounted |
| Add issues/PRs (search across repos, bulk add) | omnibar, bulk-add dialog | POST .../items (lib.rs:143) for single adds; search-issues-and-pulls / suggested repositories / bulk endpoints: none | partly implemented, not mounted; search and bulk missing |
| Archive / unarchive items, archive page | archive page | archived_at in item bodies (handlers.rs:558, 578); PATCH item update (lib.rs:144) may not support archiving (unverified) | likely missing |
| Convert draft to issue | menu | none | missing |
| Views: create | view tabs | POST {base}/{number}/views (lib.rs:149) | implemented in gitvault-api-projects, not mounted |
| Views: list/update/delete, layout (table/board/roadmap), saved filter/group/sort | view options menu | none (only create and items are routed) | missing |
| View items (board columns, roadmap bars) | board, roadmap timeline | GET {base}/{number}/views/{view_number}/items (lib.rs:150) | implemented in gitvault-api-projects, not mounted |
| Board view drag between columns | board | PATCH item field value (lib.rs:144) | implemented in gitvault-api-projects, not mounted |
| Roadmap view (date/iteration fields, zoom, markers) | roadmap | date/iteration values via items; iteration config editing missing | partly |
| Side panel (issue body, comments, reactions, state, labels/assignees/milestone suggestions) | side panel | issue data comes from the issues crates (other area); suggestions endpoints: none here | missing in this crate |
| Insights charts | chart builder, charts | none (charts CRUD/query) | missing |
| Workflows (automation) | workflow editor | none (also GraphQL `deleteProjectV2WorkflowByNumber`) | missing |
| Status updates (project status posts) | status panel | none | missing |
| Collaborators / org access settings | access settings page | none | missing |
| Notification subscription | toggle | none | missing |
| Live updates | alive socket | none | missing |
| Repo Projects tab: list linked projects, link/unlink, new, copy | repository-projects components | none (no repo↔project link routes) | missing |
| Classic (v1) repo/org project boards | — | none | missing (legacy classic projects not ported; likely out of scope) |

## 5. Notes / reassignments
- **workbench → out-of-scope**: it is the Spark workbench (routes `/copilot/spark/:spark_id`, `/spark/:owner/:id`, `/spark`, workbench/workbench.ts:21-34; fetches `/copilot/spark/workbench/{id}`). It is not projects.
- `item-picker-project` and `item-picker-project-tsq` (issues area) pick projects on issues and would use GET {base} too. They stay in issues.
- board and board-core: the only consumer is the **issues** package's saved-view board layout, not memex. They could be reassigned to issues; I kept them here as the brief assigned them (possible reassignment).
