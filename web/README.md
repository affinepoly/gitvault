# GitVault web

A new, original browser frontend for the GitVault Rust backend
(`crates/api/gitvault-api`). It is not a Rust crate and is not part of the
Cargo workspace.

## Stack and why

Plain ES modules, no dependencies, no build step. Types are JSDoc
annotations under `// @ts-check`, so `tsc` can type-check the code when it
is installed.

This was picked because the build machine has no Node.js, npm or `tsc`, so
React, TypeScript and Vite could not be installed or run. Moving to
React + TS + Vite later is easy: `src/api.js` has no DOM dependency and can be
renamed to `.ts` with its typedefs turned into interfaces.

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
node --test test/        # API client unit tests (Node 18+, node:test, no deps)
npx tsc -p jsconfig.json # optional type check, when TypeScript is available
```

The tests could not be run on the machine where they were written, because it
has no Node.

## Architecture

| File | Role |
| --- | --- |
| `index.html` | Shell: header, `<main>`, rate-limit footer |
| `src/api.js` | `Client`: typed GET helpers per endpoint, `ApiError` (status, legacy `message`/`documentation_url`), `X-RateLimit-*` parsing, blob decoding |
| `src/session.js` | Token in `sessionStorage`, with an in-memory fallback |
| `src/dom.js` | `h()` element builder (text only, never `innerHTML`), `errorBox` |
| `src/main.js` | Hash router and views |
| `src/style.css` | Original palette, system font stack, light and dark via `prefers-color-scheme` |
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
