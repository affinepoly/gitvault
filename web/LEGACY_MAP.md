# Legacy frontend map

Survey of the legacy frontend at `/work/frontend` (read only) and how its pieces
map to this app. Paths below are relative to `/work/frontend`.

## What the legacy frontend is

- **Shape.** A source tree recovered from a production webpack/rspack bundle.
  There is no `package.json`, lockfile, `tsconfig` or build config. The
  top-level folders are `app/` (Rails-side assets and custom elements),
  `packages/` (about 1,000 React + TypeScript packages, imported as
  `@gitvault-ui/<name>`), `webpack/runtime/` (bundler runtime chunks) and a
  `node_modules/` folder that is third-party code (we do not import it).
- **Framework.** React with TypeScript. The UI kit is Primer React (third-party,
  from `node_modules/@primer/react`). Each page is an app that registers itself
  with `@gitvault-ui/react-core/register-app` (`registerNavigatorApp`,
  `registerDataRouterApp`). Routing goes through `packages/react-router`
  (react-router, moving to TanStack Router behind a feature flag).
- **Data.** Pages do not call the REST API. Each route is a `jsonRoute` whose
  data is a JSON payload rendered by the Rails controller for the same URL
  (`packages/react-core/json-route`). Writes and extra calls use
  `verifiedFetch` (`packages/verified-fetch`), a same-origin `fetch` that adds
  `GitVault-Verified-Fetch: true` and base headers. Some views use GraphQL
  (`packages/fetch-graphql`). None of this matches our REST backend, so none of
  the legacy data code can be reused. `src/api/` stays our only API layer; imported
  components get their data from it through the views.
- **CSS.** Per-component CSS modules (`*.module.css`) written against Primer's
  functional design tokens (`--fgColor-default`, `--bgColor-muted`,
  `--borderColor-default`, `--base-size-8`, `--borderRadius-medium`,
  `--text-body-size-medium`, …) and `@custom-media --viewportRange-*`
  breakpoints. Most module files in the dump are only the extracted class-name
  maps (`// extracted by css-extract-rspack-plugin`), so their rules are lost.
  The theme files `app/assets/stylesheets/variables/themes/*.scss` (light, dark,
  dimmed, high-contrast, colorblind, tritanopia) are also extracted stubs. The
  token **values** exist only in `node_modules/@primer/primitives`, which is
  third-party and not imported.
- **Icons.** Octicons through `@primer/octicons-react` (third-party,
  `node_modules`), plus `packages/lazy-octicon` and a few company icons in
  `packages/custom-icons` (mostly third-party product logos, not needed).
- **Breakpoints** (from the `@custom-media` headers): narrow `< 48rem`, regular
  `>= 48rem`, wide `>= 87.5rem`.

## Route and component map

Status: **import now** (this round), **later** (backend exists, port in a later
round), **needs backend**, **out of scope**.

| Legacy route | Legacy source | Our feature | Status |
| --- | --- | --- | --- |
| `/:owner/:repo` (overview) | `packages/repos-overview`, `packages/code-view/pages/ReposOverviewPage.tsx` | Repository overview | ported |
| repo header, tabs | `packages/repo-layout`, `packages/code-view-header`, `packages/repos-overview/components/header` | Repository header: title, visibility label, description, underline tabs | import now (look only) |
| `/:owner/:repo/tree/:branch/*` | `packages/code-view/pages/CodeViewTreeEntrypoint.tsx`, `packages/code-view-shared/components/directory`, `packages/repos-file-tree-view` | Directory listing, breadcrumbs, latest-commit bar | import now (look only) |
| `/:owner/:repo/blob/:branch/*` | `packages/code-view/pages/CodeViewBlobEntrypoint.tsx`, `packages/code-view/components/BlobViewContent.tsx`, `packages/file-renderer-blob` | Blob view with file header and size | import now (look only) |
| `/:owner/:repo/edit/:branch/*`, `/:owner/:repo/new/:branch/*` | `packages/code-view/pages/CodeViewEditEntrypoint.tsx`, `CodeViewNewEntrypoint.tsx`, `packages/code-view/components/blob-edit`, `packages/web-commit-dialog`, `packages/code-view-shared/components/AddFileDropdownButton.tsx` | Web editor and commit dialog (`src/code-view/edit`) | ported (textarea editor) |
| breadcrumbs | `packages/repos-breadcrumb/Breadcrumb.tsx` | Path breadcrumbs | import now |
| ref selector | `packages/code-view-shared/components/ReposHeaderRefSelector.tsx`, `packages/item-picker-branch` | Ref selector | ported (`packages/ref-selector`) |
| latest commit | `packages/code-view-shared/components/LatestCommit.tsx`, `packages/use-latest-commit` | Commit bar above the tree | import now (look only) |
| file tree side pane | `packages/repos-file-tree-view` | Collapsible, resizable tree pane with Go to file | ported |
| `/:owner/:repo/branches[/yours\|active\|stale\|all]` | `packages/repos-branches` (`routes/Overview.tsx`, `components/BranchesTable.tsx`, `Layout.module.css`, `AheadBehindCount.tsx`) | Branch list with default/protected labels, compare link | import now (table look, heading layout). Ahead/behind bars later (needs one compare per branch). Yours/active/stale tabs need backend (no author/updated data). |
| create / rename / delete branch | `packages/create-branch-dialog`, `packages/repos-branches/components/RenameBranchDialog.tsx`, `DeleteBranchDialog.tsx` | Branch writes | later (writes not exposed yet) |
| branch protection | `packages/branch-protections-read-only`, `packages/repos-branches/components/BranchProtectionShield.tsx` | Protection summary | later (`/branches/{name}`) |
| `/:owner/:repo/compare/...` | Server-rendered in legacy (no React route). Diff pieces: `packages/diff-file-header`, `packages/diff-lines`, `packages/diffs`, `packages/diff-file-tree` | Compare view: summary, commits, files with diff header | import now (diff file header look, line colours). Split view, file tree, expand context: later. |
| `/:owner/:repo/releases` | Server-rendered in legacy (`app/assets/stylesheets/bundles/releases`, a stub). Sidebar widget: `packages/code-view-sidebar/components/SidebarReleases.tsx` | Release list with tag, latest/pre-release/draft labels | import now (look of the sidebar entry, expanded to cards) |
| `/:owner/:repo/commits`, `/commit/:oid` | `packages/commits` | Commit history and detail | ported (`src/views/commits`, `src/legacy/commits`) |
| `/:owner/:repo/blame/:branch/*` | `packages/code-view` blame entrypoint | Blame | needs backend |
| `/edit`, `/new`, `/delete` file routes | `packages/code-view` edit/new/delete entrypoints, `packages/web-commit-dialog` | Web editing | needs backend |
| `/:owner/:repo/issues*`, `/pulls*`, `/pull/:n/*` | `packages/issue-viewer`, `packages/pull-requests`, `packages/timeline-items`, `packages/list-view-items-issues-prs` | Issues, pull requests | needs backend |
| `/pull/:n/files`, `/pull/:n` reviews | `packages/pull-requests/components/{review-menu,toolbar/ReviewMenuButton,comments}`, `packages/diff-lines/components/conversations`, `SimpleAddCommentButton`, `helpers/diff-row-selected-checker` | `src/legacy/pull-requests/{review-menu,comments}`, `src/legacy/diff-lines/conversations`, `src/legacy/diff-lines/line-selection.ts` | imported; data from REST review comments (`src/views/pulls/use-review-threads.ts`) |
| `/:owner/:repo/actions[/workflows/:file]` | `packages/actions-workflows`, `packages/layout-primitives` | Workflows sidebar and runs list | ported (`src/legacy/actions-workflows`, `src/views/actions`) |
| `/:owner/:repo/actions/runs/:id[/job/:id]` | `packages/actions-run-jobs-list`; server-rendered `actions/workflow_runs/*`, `components/actions/{workflow_runs,graph}/*`, `checks/_checks_steps_container`; `modules/gitvault/workflow-runs/{check-step.ts,log-viewer/model/*}` | Run summary, graph, annotations, artifacts, job logs | ported (log parser in `src/legacy/workflow-run-logs`; pages rebuilt with Primer) |
| `/:owner/:repo/security/*` | `packages/platform-patterns`, `dependabot-alert-*`, `code-scanning-*`, `secret-scanning-alerts`; server-rendered `layouts/repository/_security`, `repos/security/*`, advisories | Security | ported (`src/views/security`); alert APIs mocked until mounted |
| `/:owner/:repo/settings/*`, `rules/*` | server-rendered (`edit_repositories/**`, `hooks/**`, `hook_deliveries/**`, `settings/key_links/**`); `packages/repos-rules`, `bypass-actors`, `actions-secrets-variables-list`, `encryption` | Repository settings, rulesets (`src/views/settings`, `src/legacy/repos-rules`, ...) | ported (mocks in `src/api/mocks/settings/` until the endpoints are mounted) |
| `/:owner/:repo/pulse`, `/graphs/*`, `/network*`, `/forks` | `packages/repos-pulse`, `repos-contributors-chart`, `repos-traffic`, `repos-commit-activity`, `repos-code-frequency`, `chart-card`, `forks`; server-rendered `network/dependencies` | Insights | ported (`src/views/insights`, SVG charts instead of Highcharts) |
| `/:owner/:repo/wiki*` | server-rendered `app/views/wiki/*`, `modules/wiki.ts`, `bundles/wiki/wiki.scss` | Wiki | ported (`src/views/wiki`, legacy look); needs backend (mocked) |
| `/:owner/:repo/projects`, memex | `packages/memex`, `packages/repository-projects` | Projects | ported (`src/legacy/repository-projects`, `src/legacy/memex/components`, `src/views/projects`); APIs mocked until mounted |
| `/orgs/:org/repositories`, `/repos` | `packages/org-repos-list`, `packages/repos-list` | Repository lists | ported (`src/views/org`, `src/views/shared/RepositoriesPanel.tsx`) |
| `/` (dashboard) | `packages/dashboard-repositories`, `packages/dashboard-lists`; feed server-rendered | Home dashboard | ported (`src/views/dashboard`) |
| `/:user` (profile) | server-rendered (`users/show`, vcard); `packages/profile-reference`, `bundles/profile/pinned-items.scss` | Profile | ported (`src/views/profile`, legacy look) |
| `/orgs/:org`, `/orgs/:org/people`, `/teams` | server-rendered (`orgs/show`, header) | Organisation pages | ported (`src/views/org`, legacy look) |
| `/notifications` | server-rendered; `bundles/notifications/list-item.scss`, `packages/notifications-subscriptions-menu` | Notifications inbox, watch menu | ported (`src/views/notifications`) |
| `/search` | `packages/blackbird-search`, `packages/search-dropdown` | Search (repositories, issues, pull requests, users) | ported (`src/views/search`); code search needs backend |
| `/copilot/*`, `/:owner/:repo/agents*`, `/models*`, `/tasks/*`, spark | `packages/copilot-*`, `packages/agent-sessions`, `packages/gitvault-models*`, `packages/custom-icons/*Code*Icon.tsx` | AI features | out of scope |
| codespaces | `app/components/codespaces`, `packages/workspace-editor` | Cloud dev environments | out of scope |
| marketing, billing, sponsors, stafftools | `packages/swp-core`, `packages/billing-app`, `app/assets/stylesheets/marketing` | Not part of the product UI here | out of scope |

## Design system

As in the legacy frontend: `@primer/react` (ThemeProvider, BaseStyles, components),
`@primer/primitives` (tokens and the light/dark themes via `<html data-color-mode>`) and
`@primer/css` 22 for utilities, in the cascade layer `primer-css-base` (legacy layer order in
`src/styles/layers.css`). The legacy global component classes removed from `@primer/css` 22 are
replaced by Primer React components or `src/styles/legacy.module.css` (values from
`@primer/css-legacy`), enforced by `src/legacy-classes.test.ts`.

Legacy CSS modules are copied unchanged when their rules survived in the dump
(global-navigation, ref-selector, repos-file-tree-view, repos-branches, diff packages). Where only
the class-name map survived, the rules are re-written with Primer tokens and the file header says so.

## Icons

Octicons through `@primer/octicons-react`, imported directly as in the legacy code. Icons are
inline SVG with `fill: currentColor` and are never built from API data. The GitVault mark and
default avatars come from `src/brand/` (see README, Brand assets).
