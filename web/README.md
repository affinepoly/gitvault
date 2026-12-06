# GitVault web

Browser frontend for the GitVault Rust backend (`crates/api/gitvault-api`).
It is not a Rust crate and is not part of the Cargo workspace.

## Stack

| Piece | Version | Licence |
| --- | --- | --- |
| React, React DOM | 19.3 | MIT |
| React Router (`react-router-dom`, browser-history routing) | 7.18 | MIT |
| `@primer/octicons-react` (icons, as in the legacy code) | 19.43 | MIT |
| TypeScript (`strict`, `noUncheckedIndexedAccess`) | 7.0 | Apache-2.0 (dev) |
| Vite + `@vitejs/plugin-react` | 8.4 / 6.3 | MIT (dev) |
| Vitest | 5.1 | MIT (dev) |
| `@primer/react` (components, ThemeProvider, BaseStyles) | 38.48 | MIT |
| `@primer/primitives` (design tokens and light/dark themes) | 11.10 | MIT |
| `@primer/css` (global utility and `markdown-body` classes) | 22.3 | MIT |
| `react-markdown` + `remark-gfm` (README and release notes) | 10.1 / 4.0 | MIT |
| Playwright (screenshots only) | 1.65 | Apache-2.0 (dev) |

The design system is the one the legacy frontend is built on, at the same
versions it shipped: Primer React components, the `@primer/primitives` token
CSS (themes chosen by `<html data-color-mode data-light-theme data-dark-theme>`,
see `src/app/theme.tsx`), and the `@primer/css` global classes (`d-flex`,
`fgColor-muted`, `markdown-body`, ...) that legacy components use. The few
legacy global classes not in `@primer/css` 22 (`Link--primary`, `Truncate`,
...) are in `src/styles/global.css`. Vite compiles CSS with Lightning CSS
(MPL-2.0, a Vite dependency), which handles the nesting and
`@custom-media --viewportRange-*` rules of the legacy CSS modules.

## Run (development)

1. Start the backend: `gitvault-server` (default `127.0.0.1:8080`).
2. Start Vite. It proxies `/api/*` to the backend with the `/api` prefix removed:

   ```sh
   cd web
   npm install
   npm run dev                                   # http://127.0.0.1:5173
   npm run dev -- --host 0.0.0.0 --port 8137     # listen on all interfaces
   GITVAULT_UPSTREAM=http://127.0.0.1:9000 npm run dev
   ```

   The port is strict: if it is taken Vite fails instead of picking another.

3. Open the page, sign in with a token (optional for public data), and open a
   repository by `owner/name`.

## Build and serve

```sh
npm run build        # tsc type check, then vite build -> web/dist
npm run preview      # serve dist/ with the same /api proxy (port 4173)
python3 dev_server.py [--host H] [--port 5173] [--upstream URL] [--root DIR]
```

Route groups (issues, pulls, the Actions / Insights / Security / Wiki / Projects tabs, settings,
the account pages, search) are lazy: each group re-exports its pages from a `*-pages.ts` module
loaded with `lazyPages` (`src/components/lazy.tsx`), and `PageSuspense` around the app routes and
the repository outlet shows the shared `Loading` state meanwhile. The shell and the code view stay
in the initial chunks (`app`, `react`, `primer`, `icons`, `vendor`; `codeSplitting` groups in
`vite.config.ts`). A new page of an existing group is added to its `*-pages.ts` and referenced
from the group's `routes.tsx` with `page('Name')`.

`dist/` loads its assets from `/assets/` and must be served at the root of its origin. Deploy
it as static files behind a reverse proxy that maps `/api/` to the API and answers other
extension-less paths (app routes) with `index.html` (`Cache-Control: no-cache`).
`dev_server.py` (standard library only) serves `dist/` when it has been built,
otherwise `web/` (which then needs Vite), and proxies `/api` like the Vite dev
server. If the backend is down it returns a 502 with a legacy-shaped JSON body.

## Test and check

```sh
npm test             # Vitest: unit tests (src/**/*.test.ts)
npm run typecheck    # tsc --noEmit over src/ and vite.config.ts
npm run lint         # strict type check with the unused-code checks (ESLint is not set up yet)
SHOT_TOKEN="$(cat /path/to/token)" npm run screenshots
```

`npm run screenshots` builds the app, serves `dist/` with the `/api` proxy
(upstream `GITVAULT_UPSTREAM`, default `http://127.0.0.1:8080`), signs in on the
sign-in form with `SHOT_TOKEN` (optional; the token is only typed into the page,
never written to disk) and saves every view (sign-in, home, repository overview,
tree, file, branches, refs, compare, releases) at 1280px in light and dark to
`screenshots/` (gitignored). `SHOT_REPO=owner/name`, `SHOT_LABEL=before`
(subfolder) and `SHOT_WIDTH` change the run. Chromium comes from
`npx playwright install chromium`.

## Brand assets

Logo, favicons, app icons, the social preview image and default avatars are generated, never
drawn by hand. `src/brand/mark.ts` defines the mark (geometry on a 32 grid, light and dark
palettes from the Primer tokens) and the wordmark; `src/brand/identicon.ts` is the default avatar
(5x5 mirrored identicon from a login or user id, FNV-1a hash; the legacy frontend has no identicon
code because avatars came from the server's avatar host, so this is our own, and it keeps the
pattern the header already showed). The app uses both directly (`GitVaultMark`, `UserAvatar`).

```sh
npm run assets            # rewrite public/ from src/brand/
npm run assets -- --check # fail if a committed file differs
```

Outputs in `public/`: `favicon.svg` (switches with `prefers-color-scheme`), `favicon-dark.svg`,
`favicon.png`/`favicon-dark.png` (legacy names, see `packages/favicon`), `favicon.ico`
(16/32/48), `icons/icon-{16..512}.png`, `icons/maskable-{192,512}.png`, `apple-touch-icon.png`,
`site.webmanifest`, `og-image.png` (1200x630), `brand/{mark,wordmark}-{light,dark}.svg`,
`brand/social-preview.svg`, `brand/identicons/*.svg` (samples). Rasters are rendered offline by
Playwright's Chromium. Commit the generated files with the source change; `npm test` checks that
regenerating gives identical bytes (the raster part is skipped without Chromium; the social
preview's text uses system fonts, so its PNG can differ on a machine with other fonts).

## URLs

Real paths, the same as the legacy web routes, so the server's `html_url` values
(`http://host/dev/hello/pull/3`) open the right page (`src/app/paths.ts` builds them). The
server must answer unknown paths with `index.html` (`dev_server.py` and Vite do; see
`spa_fallback`), and assets load from `/assets/` (Vite `base: '/'`). Plain same-origin
anchors are routed without a page load (`src/app/navigation.ts`); in-page fragments
(`#issuecomment-1`, `#diff-…`) stay fragments. Old `/#/owner/repo/...` bookmarks are moved
from the hash to the path on load.

- `/` home: open a repository by `owner/name`; greets the user once `GET /user` works.
- `/login[?return_to=/path]`: token sign-in (legacy path; `/signin` redirects). Shows the
  server's 401 message and returns to `return_to` afterwards (app paths only).
- `/{owner}/{repo}`: repository overview (code tab).
- `/{owner}/{repo}/tree/{ref}/{path}`, `/{owner}/{repo}/blob/{ref}/{path}`:
  directory and file. Refs may contain slashes; the longest known branch or tag
  that prefixes the path wins (`splitRefPath`).
- `/{owner}/{repo}/branches[/yours|active|stale|all]`, `/refs`, `/releases`,
  `/compare[/{base}...{head}]`.
- `/{owner}/{repo}/actions[/workflows/{file}]`, `/actions/runs/{id}[/job/{id}]`,
  `/pulse`, `/graphs/{contributors,traffic,commit-activity,code-frequency}`,
  `/network[/dependencies|dependents|dependabot]`, `/forks`, `/security[/…]`,
  `/wiki[/…]`, `/projects[/{n}[/views/{v}]]`: the Actions, Insights, Security,
  Wiki and Projects tabs (`src/views/{actions,insights,security,wiki,projects}`,
  routes collected in `src/views/repo-tabs/routes.tsx`). Their endpoints are not
  mounted on the server yet: in mock mode `src/api/mocks/repo-tabs/*` serves
  fixtures, otherwise a 404 shows a calm "not available yet" state
  (`src/views/repo-tabs/Unavailable.tsx`).
- Other repository tabs without a route show a placeholder.
- Old links `/#/repo/{id}[/{tab}]?ref=&path=&base=&head=` look the repository up
  with `GET /repositories/{id}` and redirect to the public path.

The API client calls `/repos/{owner}/{repo}/...`.

## App frame

The frame (`src/app/App.tsx`) is the legacy global navigation bar ported from
`packages/global-navigation` (`src/shell/`): logo, context crumbs, search
button (`/` opens it; it navigates to `/search?q=`), create menu, issue/PR/repo
links, notifications link, user menu (profile links, colour mode, sign out),
and below it the local tab bar. Extension points for feature folders:

| Extension | Where | How |
| --- | --- | --- |
| Top-level pages | `src/app/routes.tsx` (`appRoutes`) | Export a `RouteObject[]` from your folder and spread it in. Static segments (`/notifications`, `/settings/...`) outrank `/:owner/:repo`. |
| Repository pages | `src/repos/routes.tsx` (`repoChildRoutes`) | Add a child route (`issues`, `pulls/:n`, ...); it renders inside `RepoLayout` and gets `useCurrentRepo()` (`{loc, repo}`). The tab bar already links `issues`, `pulls`, `actions`, `projects`, `wiki`, `security`, `pulse`, `settings`. |
| Header crumbs and tabs | `useShellHeader({crumbs, localNavigation, selectedTab})` from `src/shell/ShellContext.tsx` | Call it with a memoized object in a page or layout; it is cleared on unmount. `RepoLayout` sets the owner/repo crumbs and the repository tabs. |
| Top bar links, create menu, user menu | `src/shell/nav-items.ts` | Add `NavItem`s to `globalNavLinks`, `createMenuGroups`, `userMenuGroups`. `{login}` in a path is replaced with the signed-in login (items needing it are hidden until `/user` works). |
| Signed-in user | `useApi().user` | `GET /user`, or `null` while signed out or while the endpoint returns 404. |
| Avatars | `src/shell/UserAvatar.tsx` | Primer `Avatar` with a local identicon fallback (the API's avatar host may not be served). |

## Layout

| Path | Role |
| --- | --- |
| `index.html`, `src/main.tsx` | Entry: colour mode attributes, favicon, CSS imports (primitives, `@primer/css`, global), old `#/` URL shim, React root inside a `BrowserRouter` |
| `public/favicon.svg` | Neutral GitVault mark (also `src/shell/GitVaultMark.tsx`) |
| `src/api/` | `Client` (typed GET per endpoint, `/repos/{owner}/{repo}`), `ApiError`, `X-RateLimit-*` and `Link` parsing, blob decoding; `types.ts` has the response shapes. No React dependency. |
| `src/session.ts` | Token in `sessionStorage`, with an in-memory fallback |
| `src/app/` | `App` (frame), `routes.tsx`, `ApiContext` (one `Client`, token, `/user`, 401 handling), `paths.ts` (route builders and parsers), `theme.tsx` (Primer ThemeProvider and colour mode) |
| `src/shell/` | Ported global navigation, create menu, user menu; `ShellContext`, `nav-items.ts` |
| `src/repos/` | `RepoLayout` (loads the repository, crumbs, tabs), routes, old-link redirect, placeholder, refs cache |
| `src/code-view/` | Code tab: overview, directory table, latest commit, README, file view |
| `src/views/` | Other pages: `SignIn`, `Home`, `BranchesView`, `RefsView`, `CompareView`, `ReleasesView`, `NotFound` |
| `src/components/` | `useAsync`/`Async`, `ErrorBox`, small helpers |
| `src/legacy/` | Components and CSS modules imported from the legacy frontend (below) |
| `src/styles/global.css` | Frame rules and the legacy global classes missing from `@primer/css` |
| `scripts/screenshots.mjs` | `npm run screenshots` |
| `dev_server.py` | Static server for `dist/` plus `/api` proxy |
| `LEGACY_MAP.md` | Legacy routes and components mapped to our features |

API data is rendered as React text, or as Markdown through `react-markdown`
without raw HTML (no `dangerouslySetInnerHTML`). Auth: requests send
`Authorization: token <t>`; a 401 clears the token and goes to sign-in with the
message. Accessibility: skip link, focus moved to `<main>` on navigation,
Primer's focus styles, labelled controls, `aria-current` on tabs, crumbs and
the file tree, live regions for loading, errors and the footer.

## Importing legacy components

The legacy frontend (`/work/frontend`, read only; see `LEGACY_MAP.md`) is our
own code recovered from a production bundle. To bring a component over:

1. Copy the `.tsx` and its `*.module.css` into `src/legacy/<legacy-package>/`
   and add a header comment naming the source path and what changed.
2. Replace missing internal imports with local equivalents:
   `@gitvault-ui/react-router` `Link` -> `react-router-dom`;
   `@gitvault-ui/paths` -> `src/app/paths.ts`;
   `@gitvault-ui/screen-reader-heading` -> `src/legacy/shims/ScreenReaderHeading.tsx`;
   `clsx` -> `src/legacy/shims/clsx.ts` (aliased in `vite.config.ts` and `tsconfig.json`,
   so imports stay unchanged); other small utilities -> `src/legacy/shims/`.
   `@primer/react` and `@primer/octicons-react` imports stay as they are.
3. Rewire data: legacy props come from Rails payloads or GraphQL. Map them from
   our REST types in `src/api/types.ts` in the calling view instead.
4. CSS modules: if the rules survived, copy them unchanged (tokens come from
   `@primer/primitives`; `@custom-media` is compiled by Lightning CSS, declare the
   media query in the same file). If the dump only has the class-name map
   (`// extracted by css-extract-rspack-plugin`), write the rules again with
   Primer tokens and say so in the file header.

Imported so far (each file's header names its legacy source and what changed):

| Our folder | Legacy source | Notes |
| --- | --- | --- |
| `src/shell/global-navigation/`, `src/shell/global-create-menu/`, `src/shell/user-menu/` | `packages/global-navigation`, `packages/global-create-menu` | Top bar, context crumbs, local tabs, create and user menus; CSS copied unchanged |
| `src/legacy/repos-breadcrumb/` | `packages/repos-breadcrumb` | Copy-path button dropped; CSS re-written (rules were stripped) |
| `src/legacy/ref-selector/` | `packages/ref-selector` | Full port (filter, Branches/Tags tabs, virtual list, footer); creation dialogs dropped (no write API); CSS unchanged |
| `src/legacy/repos-file-tree-view/` | `packages/repos-file-tree-view`, `code-view-shared` FileResultsList | Resizable pane, Primer TreeView with lazy folders, Go to file; CSS unchanged |
| `src/code-view/` | `packages/code-view`, `code-view-shared` (LatestCommit, directory, README), `repos-overview` | Ported structure; CSS re-written with tokens where the dump only kept class maps |
| `src/legacy/repos-branches/` | `packages/repos-branches` | Overview/Yours/Active/Stale/All, DataTable, ahead/behind; writes dropped |
| `src/legacy/diffs/`, `diff-lines/`, `diff-file-header/`, `diff-file-tree/`, `diff-file-helpers/` | same-named packages | Unified diff table, file header, file tree with filter; `parse-patch.ts` builds rows from the REST patch |
| `src/legacy/list-view/`, `formatters/`, `dashboard-sorting-dropdown/` | same-named packages | Shared with the dashboard and issues work |
| `src/legacy/dashboard-lists/`, `dashboard-repositories/` | same-named packages | Home pull request / issue lists fed by `/search/issues`; Top repositories by `/user/repos`; Copilot/agents actions dropped; CSS re-written |
| `src/legacy/repos-list/`, `repos-list-blankslate/`, `simple-list-view/`, `profile-reference/` | same-named packages | Repository list of profiles and orgs; `ListSidebar` without CollapsibleNavList; `types/` reconstructed |
| `src/legacy/org-repos-list/` | `packages/org-repos-list` (OrgSidebar) | Type links of the org repositories page |
| `src/legacy/notifications-subscriptions-menu/` | same-named package | Watch menu on `PUT/DELETE /repos/{o}/{r}/subscription`; Custom saved as watching (REST has no thread-type or label subscriptions) |
| `src/legacy/blackbird-search/`, `search-dropdown/`, `ago/`, `count/` | same-named packages | Search result renderers, type list, sort menu, qualifier dropdown; star/follow via REST; `<em>` highlights rendered as text |
| `src/legacy/actions-workflows/`, `actions-run-jobs-list/`, `layout-primitives/`, `banner-stack/` | same-named packages | Actions sidebar, runs list, run jobs pane; Rails route queries replaced by REST (`src/views/actions`); status badge, dispatch and onboarding dropped; filter component replaced by a qualifier text input |
| `src/legacy/workflow-run-logs/` | `app/assets/modules/gitvault/workflow-runs/log-viewer/model/{parser,parser-types,ansi-runs}.ts` | Log line parser and ANSI runs; the lit-html renderer dropped (React renders runs as text) |
| `src/legacy/chart-card/`, `repos-pulse/`, `repos-contributors-chart/`, `repos-traffic/`, `repos-commit-activity/`, `repos-code-frequency/` | same-named packages | Insights; Highcharts replaced by an SVG renderer |
| `src/legacy/platform-patterns/`, `dependabot-alert-*/`, `code-scanning-*/`, `secret-scanning-alerts/` | same-named packages | Security alert pages; secret values never requested |
| `src/legacy/repository-projects/`, `memex/components/`, `use-named-color/`, `shared-single-select-components/`, `list-filter-button/` | same-named packages | Projects list, board and table |

`@primer/css` 22 dropped the legacy global component classes (`Box`, `Label`, `blankslate`,
`Link--*`, `Truncate`, ...). Use Primer React components or `src/styles/legacy.module.css`;
`src/legacy-classes.test.ts` fails on a removed class. `@primer/css` sits in the lowest cascade
layer (`src/styles/layers.css`, legacy order), so layered legacy recipes override it.

Endpoints used: `GET /repos/{owner}/{repo}` and below it `/branches`, `/commits`
(`sha`, `path`, `per_page`; total from the `Link` header), `/commits/{ref}`,
`/git/matching-refs/tags`, `/git/trees/{sha}` (`recursive=1` for Go to file), `/git/blobs/{sha}`,
`/compare/{base}...{head}`, `/releases`; `GET /repositories/{id}` for old links; `GET /user`
(optional). Account pages (`src/views/{dashboard,profile,org,notifications,search}`, routes in
`src/views/account-routes.tsx`) use `/user`, `/user/repos`, `/users/{u}[/repos|starred|orgs|followers|following|events|received_events]`,
`/orgs/{o}[/repos|members|teams]`, `/notifications` (+ thread and repository subscription writes),
`/search/{repositories,issues,users}` and `/user/starred`, `/user/following` writes; clients in
`src/api/{users,orgs,activity,notifications,search}.ts`. Until the server mounts them,
`VITE_GITVAULT_MOCK=1 npm run dev` serves fixtures from `src/mock/accounts*.ts`. The client shares identical in-flight requests and caches responses (SHA objects
for the session, others 30 s).
