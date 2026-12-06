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
| `/:owner/:repo` (overview) | `packages/repos-overview`, `packages/code-view/pages/ReposOverviewPage.tsx` | Repository header and code tab | import now (header look; README later) |
| repo header, tabs | `packages/repo-layout`, `packages/code-view-header`, `packages/repos-overview/components/header` | Repository header: title, visibility label, description, underline tabs | import now (look only) |
| `/:owner/:repo/tree/:branch/*` | `packages/code-view/pages/CodeViewTreeEntrypoint.tsx`, `packages/code-view-shared/components/directory`, `packages/repos-file-tree-view` | Directory listing, breadcrumbs, latest-commit bar | import now (look only) |
| `/:owner/:repo/blob/:branch/*` | `packages/code-view/pages/CodeViewBlobEntrypoint.tsx`, `packages/code-view/components/BlobViewContent.tsx`, `packages/file-renderer-blob` | Blob view with file header and size | import now (look only) |
| breadcrumbs | `packages/repos-breadcrumb/Breadcrumb.tsx` | Path breadcrumbs | import now |
| ref selector | `packages/code-view-shared/components/ReposHeaderRefSelector.tsx`, `packages/item-picker-branch` | Branch picker | import now (native `<select>`, styled as a button) |
| latest commit | `packages/code-view-shared/components/LatestCommit.tsx`, `packages/use-latest-commit` | Commit bar above the tree | import now (look only) |
| file tree side pane | `packages/repos-file-tree-view` | Collapsible tree pane | later (needs recursive tree; `git/trees?recursive` support to be checked) |
| `/:owner/:repo/branches[/yours\|active\|stale\|all]` | `packages/repos-branches` (`routes/Overview.tsx`, `components/BranchesTable.tsx`, `Layout.module.css`, `AheadBehindCount.tsx`) | Branch list with default/protected labels, compare link | import now (table look, heading layout). Ahead/behind bars later (needs one compare per branch). Yours/active/stale tabs need backend (no author/updated data). |
| create / rename / delete branch | `packages/create-branch-dialog`, `packages/repos-branches/components/RenameBranchDialog.tsx`, `DeleteBranchDialog.tsx` | Branch writes | later (writes not exposed yet) |
| branch protection | `packages/branch-protections-read-only`, `packages/repos-branches/components/BranchProtectionShield.tsx` | Protection summary | later (`/branches/{name}`) |
| `/:owner/:repo/compare/...` | Server-rendered in legacy (no React route). Diff pieces: `packages/diff-file-header`, `packages/diff-lines`, `packages/diffs`, `packages/diff-file-tree` | Compare view: summary, commits, files with diff header | import now (diff file header look, line colours). Split view, file tree, expand context: later. |
| `/:owner/:repo/releases` | Server-rendered in legacy (`app/assets/stylesheets/bundles/releases`, a stub). Sidebar widget: `packages/code-view-sidebar/components/SidebarReleases.tsx` | Release list with tag, latest/pre-release/draft labels | import now (look of the sidebar entry, expanded to cards) |
| `/:owner/:repo/commits`, `/commit/:oid` | `packages/commits` | Commit history and detail | later (`/commits`, `/commits/{ref}`) |
| `/:owner/:repo/blame/:branch/*` | `packages/code-view` blame entrypoint | Blame | needs backend |
| `/edit`, `/new`, `/delete` file routes | `packages/code-view` edit/new/delete entrypoints, `packages/web-commit-dialog` | Web editing | needs backend |
| `/:owner/:repo/issues*`, `/pulls*`, `/pull/:n/*` | `packages/issue-viewer`, `packages/pull-requests`, `packages/timeline-items`, `packages/list-view-items-issues-prs` | Issues, pull requests | needs backend |
| `/:owner/:repo/actions*` | `packages/actions-*` | CI | needs backend |
| `/:owner/:repo/security/*`, `settings/*`, `rules/*` | `packages/security-campaigns`, `packages/repos-rules`, settings packages | Security, settings, rulesets | needs backend |
| `/:owner/:repo/graphs/*`, `/pulse` | `packages/repos-*` charts | Insights | needs backend |
| `/:owner/:repo/projects`, memex | `packages/memex`, `packages/repository-projects` | Projects | needs backend |
| `/orgs/:org/repositories`, `/repos` | `packages/org-repos-list`, `packages/repos-list` | Repository lists | later (`/users/{u}/repos`, `/orgs/{o}/repos`) |
| search | `packages/blackbird-search` | Code search | needs backend |
| `/copilot/*`, `/:owner/:repo/agents*`, `/models*`, `/tasks/*`, spark | `packages/copilot-*`, `packages/agent-sessions`, `packages/gitvault-models*`, `packages/custom-icons/*Code*Icon.tsx` | AI features | out of scope |
| codespaces | `app/components/codespaces`, `packages/workspace-editor` | Cloud dev environments | out of scope |
| marketing, billing, sponsors, stafftools | `packages/swp-core`, `packages/billing-app`, `app/assets/stylesheets/marketing` | Not part of the product UI here | out of scope |

## Design tokens

We keep the legacy **token names**, so legacy CSS modules can be pasted into
`src/` later with few edits, and define the values ourselves in
`src/tokens.css` (light and dark, via `prefers-color-scheme`, plus a
`data-color-mode` override on `<html>`). Only the subset used by the imported
pages is defined; add tokens as more modules are ported. The dimmed,
high-contrast and colorblind themes are later.

Legacy CSS rules that were recoverable and are ported (as plain CSS, nesting
flattened):

- `packages/repos-branches/components/Layout.module.css` (heading row, 24px
  normal-weight heading, content stack gap)
- `packages/repos-branches/components/BranchesTable.module.css` (32px cells,
  bordered counts)
- `packages/diff-file-header/DiffFileHeader.module.css` (file header bar,
  `file-path-section`, `hide-on-mobile`)

Since the React migration, components are imported as source into
`src/legacy/` (list and procedure in `README.md`). `AheadBehindCount.module.css`
is now imported unchanged, and the tree pane CSS is adapted in
`src/legacy/repos-file-tree-view/ReposFileTreePane.module.css`.

## Icons

The legacy icons are Octicons. We now use the same set through
`@primer/octicons-react` (MIT), wrapped by `src/components/Icon.tsx`, which maps
the names the pages use (`repo`, `lock`, `code`, `git-branch`, `tag`,
`git-compare`, `git-commit`, `file`, `file-directory`, `file-submodule`,
`shield`, `chevron-right`, `history`, `sun`, `moon`). Icons are inline SVG with
`fill: currentColor` and are never built from API data.
