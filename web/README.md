# GitVault web

A new, original browser frontend for the GitVault Rust backend
(`crates/api/gitvault-api`). It is not a Rust crate and is not part of the
Cargo workspace.

## Stack and why

Plain ES modules, no dependencies, no build step. Types are JSDoc
annotations under `// @ts-check`, checked with `tsc` (a dev dependency only).

### Migration path from the legacy frontend: port into this app (option b)

The legacy frontend (`/work/frontend`, see `LEGACY_MAP.md`) is React +
TypeScript. We considered adopting that stack and importing its components as
source (option a). Node is now available, so a React + Vite build could be
verified, but the legacy sources still cannot be imported as working code:

- The dump has no `package.json` or build config. Every page depends on
  dozens of internal `@gitvault-ui/*` packages (app registration, router,
  feature flags, analytics, `verifiedFetch`) and on Primer React. Pulling in a
  page means pulling in that whole graph or stubbing it.
- Pages get their data from Rails JSON payloads (`jsonRoute`) or GraphQL, not
  from the REST API our backend serves. The data layer of every component
  would be rewritten anyway.
- Most CSS modules in the dump are only class-name maps; the rules and the
  theme files were extracted away. Token values exist only in third-party
  `node_modules`. So importing a component as source would not bring its look.

What is reusable is the design language: token names, layout, spacing and the
page structure. Those port cleanly into the current app, which stays small,
needs no build, and can be served and checked by `dev_server.py`. We therefore
keep the dependency-free app and port legacy pieces into it. Legacy CSS
modules can be pasted into `src/` with little change because `src/tokens.css`
defines the same token names. If a React rewrite is wanted later,
`src/api.js` has no DOM dependency and can be renamed to `.ts`.

## Run

1. Start the backend: `gitvault-server` (default `127.0.0.1:8080`).
2. Start the dev server, which serves `web/` and proxies `/api/*` to the backend
   with the `/api` prefix removed:

   ```sh
   python3 web/dev_server.py                     # http://127.0.0.1:5173
   python3 web/dev_server.py --upstream http://127.0.0.1:9000 --port 3000
   ```

   `GITVAULT_UPSTREAM` also sets the upstream. If the backend is down, the proxy
   returns a 502 with a legacy-shaped JSON error body.

3. Open the page, sign in with a token (optional for public data), and enter a
   repository id. The API addresses repositories as `/repositories/{id}`; the
   `/repos/{owner}/{repo}` rewrite is not in the backend yet.

## Build

None needed: deploy `index.html` and `src/` as static files behind a reverse
proxy that maps `/api/` to the API. To use a different API base, change the
`base` option in `src/main.js` (the default is `/api`).

## Test and check

```sh
cd web
npm install              # dev dependency: typescript
npm test                 # API client unit tests (node:test)
npm run check            # tsc type check of src/
npm run syntax           # node --check on every module
```


## Architecture

| File | Role |
| --- | --- |
| `index.html` | Shell: header, `<main>`, rate-limit footer |
| `src/api.js` | `Client`: typed GET helpers per endpoint, `ApiError` (status, legacy `message`/`documentation_url`), `X-RateLimit-*` parsing, blob decoding |
| `src/session.js` | Token in `sessionStorage`, with an in-memory fallback |
| `src/dom.js` | `h()` element builder (text only, never `innerHTML`), `errorBox` |
| `src/main.js` | Hash router and views |
| `src/tokens.css` | Design tokens with the legacy token names; light and dark via `prefers-color-scheme` or `<html data-color-mode>` |
| `src/style.css` | Base CSS and page layouts (repo header, underline tabs, file box, branches table, diff file header, release cards), ported from the legacy look |
| `src/icons.js`, `src/icons/*.svg` | Static icon set, shown via CSS masks |
| `LEGACY_MAP.md` | Legacy routes and components mapped to our features |
| `dev_server.py` | Static server plus `/api` proxy (Python standard library) |
| `test/api.test.js` | Client unit tests with a fake `fetch` |

Routes (hash based, so no server rewrite is needed):

- `#/signin`: token sign-in. Shows the server's 401 message.
- `#/repo/{id}/code?ref=&path=`: walks the tree from the branch's commit
  tree using `git/trees/{sha}` and shows a directory or a blob (`git/blobs/{sha}`).
- `#/repo/{id}/branches`, `#/repo/{id}/refs`, `#/repo/{id}/compare?base=&head=`,
  `#/repo/{id}/releases`.

Auth: requests send `Authorization: token <t>`. A 401 clears the token and goes
back to sign-in with the message. Accessibility: there is a skip link, visible
focus rings, real form labels, `aria-current` on tabs and breadcrumbs, live
regions for loading, errors and the footer, and the app is fully usable from the
keyboard.

Endpoints used: `GET /repositories/{id}`, `/branches`, `/branches/{name}`,
`/git/matching-refs/`, `/git/trees/{sha}`, `/git/blobs/{sha}`,
`/compare/{base}...{head}`, `/releases`. Only the ref endpoints are in
`router()` today. The others need the full `app()` router to be mounted.
