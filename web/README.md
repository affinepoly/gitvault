# GitVault web

Browser frontend for the GitVault Rust backend (`crates/api/gitvault-api`).
It is not a Rust crate and is not part of the Cargo workspace.

## Stack

| Piece | Version | Licence |
| --- | --- | --- |
| React, React DOM | 19.3 | MIT |
| React Router (`react-router-dom`, hash routing) | 7.18 | MIT |
| `@primer/octicons-react` (icons, as in the legacy code) | 19.43 | MIT |
| TypeScript (`strict`, `noUncheckedIndexedAccess`) | 7.0 | Apache-2.0 (dev) |
| Vite + `@vitejs/plugin-react` | 8.4 / 6.3 | MIT (dev) |
| Vitest | 5.1 | MIT (dev) |

Vite compiles CSS with Lightning CSS (MPL-2.0, a Vite dependency), which also
handles the nesting and `@custom-media --viewportRange-*` rules of the legacy
CSS modules. `@primer/react` is **not** used: the imported components only
needed a few Primer primitives (`Heading`, `Link`, `Label`), which are plain
elements here, and Primer React would add styled-components and a theme
provider for little gain. Styles are our own `src/tokens.css` (legacy token
names) and `src/style.css`, plus imported CSS modules.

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

3. Open the page, sign in with a token (optional for public data), and enter a
   repository id. The API addresses repositories as `/repositories/{id}`; the
   `/repos/{owner}/{repo}` rewrite is not in the backend yet.

## Build and serve

```sh
npm run build        # tsc type check, then vite build -> web/dist
npm run preview      # serve dist/ with the same /api proxy (port 4173)
python3 dev_server.py [--host H] [--port 5173] [--upstream URL] [--root DIR]
```

`dist/` uses relative asset URLs, so it can be served from any path. Deploy it
as static files behind a reverse proxy that maps `/api/` to the API.
`dev_server.py` (standard library only) serves `dist/` when it has been built,
otherwise `web/` (which then needs Vite), and proxies `/api` like the Vite dev
server. If the backend is down it returns a 502 with a legacy-shaped JSON body.

## Test and check

```sh
npm test             # Vitest: API client unit tests (src/**/*.test.ts)
npm run typecheck    # tsc --noEmit over src/ and vite.config.ts
```

`npm run lint` runs the strict type check with the unused-code checks; ESLint is not set up yet.

## URLs

Hash routing keeps the URL scheme of the earlier app, so old links still work
and no server rewrite is needed:

- `#/signin`: token sign-in. Shows the server's 401 message.
- `#/repo/{id}` or `#/repo/{id}/code?ref=&path=`: walks the tree from the
  branch's commit tree with `git/trees/{sha}` and shows a directory or a blob
  (`git/blobs/{sha}`), with a lazily loaded file tree pane.
- `#/repo/{id}/branches`, `#/repo/{id}/refs`,
  `#/repo/{id}/compare?base=&head=`, `#/repo/{id}/releases`.

## Layout

| Path | Role |
| --- | --- |
| `index.html`, `src/main.tsx` | Entry: React root inside a `HashRouter` |
| `src/api/` | `Client` (typed GET per endpoint), `ApiError`, `X-RateLimit-*` parsing, blob decoding; `types.ts` has the response shapes; `client.test.ts` the unit tests. No React dependency. |
| `src/session.ts` | Token in `sessionStorage`, with an in-memory fallback |
| `src/app/` | `App` (shell, routes, rate-limit footer), `ApiContext` (one `Client`, token, 401 handling), `paths.ts` (route builders), `theme.tsx` (light/dark/auto toggle) |
| `src/views/` | One component per view: `SignIn`, `Home`, `RepoPage` (header + tabs), `CodeView`, `BranchesView`, `RefsView`, `CompareView`, `ReleasesView` |
| `src/components/` | `Icon` (Octicons), `BranchSelect`, `ErrorBox`, `useAsync`, commit row |
| `src/legacy/` | Components and CSS modules imported from the legacy frontend (below) |
| `src/tokens.css`, `src/style.css` | Design tokens with legacy names (light and dark) and global layout CSS |
| `dev_server.py` | Static server for `dist/` plus `/api` proxy |
| `LEGACY_MAP.md` | Legacy routes and components mapped to our features |

All API data is rendered as React text children (no `dangerouslySetInnerHTML`).
Auth: requests send `Authorization: token <t>`; a 401 clears the token and goes
to sign-in with the message. Accessibility: skip link, focus moved to `<main>`
on navigation, visible focus rings, real labels, `aria-current` on tabs,
breadcrumbs and the file tree, live regions for loading, errors and the footer.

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
   so imports stay unchanged); Primer `Heading`/`Link`/`Label` -> plain elements
   with our global classes; Octicons import directly from `@primer/octicons-react`.
3. Rewire data: legacy props come from Rails payloads or GraphQL. Map them from
   our REST types in `src/api/types.ts` in the calling view instead.
4. CSS modules: if the rules survived they work as is (tokens in `tokens.css`,
   `@custom-media` compiled by Lightning CSS; declare the media query in the same
   file). If the dump only has the class-name map, write the rules again.

Imported so far:

| Our file | Legacy source | Notes |
| --- | --- | --- |
| `src/legacy/repos-breadcrumb/Breadcrumb.tsx` | `packages/repos-breadcrumb/Breadcrumb.tsx` | Ported; copy-path button dropped; CSS re-written (rules were stripped) |
| `src/legacy/repos-branches/AheadBehindCount.tsx` + `.module.css` | `packages/repos-branches/components/AheadBehindCount.*` | Unchanged |
| `src/legacy/repos-branches/Layout.module.css`, `BranchesTable.module.css` | `packages/repos-branches/components/` | Unchanged; table component itself re-written (legacy used Primer `DataTable`) |
| `src/legacy/diff-file-header/LinesChangedCounterLabel.tsx`, `DiffFileHeader.module.css` | `packages/diff-file-header/` | Unchanged |
| `src/legacy/diff-file-header/DiffFileHeader.tsx` | `packages/diff-file-header/DiffFileHeader.tsx` | Reduced: structure and classes only (no menus, viewed state, code owners) |
| `src/legacy/repos-file-tree-view/ReposFileTreePane.tsx` + `.module.css` | `packages/repos-file-tree-view/components/ReposFileTreePane.*` | Re-written on plain lists with lazy `git/trees` loading (legacy used Primer `TreeView`) |

The repository header, ref selector, latest-commit bar, blob view and release
cards follow the legacy look (see `LEGACY_MAP.md`) but are our own code.

Endpoints used: `GET /repositories/{id}`, `/branches`, `/branches/{name}`,
`/git/matching-refs/`, `/git/trees/{sha}`, `/git/blobs/{sha}`,
`/compare/{base}...{head}`, `/releases`. Only the ref endpoints are in
`router()` today. The others need the full `app()` router to be mounted.
