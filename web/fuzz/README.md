# UI fuzzer

Seeded, reproducible fuzzing of the GitVault web UI in headless Chromium. Plain Node with type
stripping on the `playwright` library already in the dev dependencies (no `@playwright/test`, no
new dependencies), like the e2e pass.

**Never run it against the shared dev instance** (`172.17.0.5:8137`, `127.0.0.1:8080`): it types
injection payloads into every form, merges and closes things, and hammers the API. `run.ts` refuses
those origins. Start an isolated instance instead.

## Isolated instance

```sh
cd web && npm ci && npm run build                 # dist/ for the frontend
fuzz/instance.sh start r1                         # backend 127.0.0.1:8095, frontend 127.0.0.1:8196
FUZZ_TOKEN_FILE=/work/.build-cache/uifuzz/token-r1 npm run fuzz -- --selftest
FUZZ_TOKEN_FILE=/work/.build-cache/uifuzz/token-r1 npm run fuzz -- --modes monkey --seeds 1-20
fuzz/instance.sh stop
```

`instance.sh start <run>` starts the existing server binary (`/work/.build-cache/run/gitvault-server.bin`,
not rebuilt) with a fresh `repos-<run>` git root and dev seed token file `token-<run>` (mode 600,
never printed), in-memory writes on, and `dev_server.py` serving `web/dist` with the `/api` proxy.
Restart it (`start` again with a new run id) when the seed state gets messy; `stop` kills both by PID.

For `src/…:line` suspects in the report, serve a build with source maps:
`npm run build -- --sourcemap --outDir /work/.build-cache/uifuzz/dist-sm` and
`FUZZ_DIST=/work/.build-cache/uifuzz/dist-sm fuzz/instance.sh start r1`; stack frames of page errors
are then mapped through the `.map` files (`lib/sourcemap.ts`).

To run a second instance next to the first, give it its own `FUZZ_OUT`, `FUZZ_API_PORT` and
`FUZZ_WEB_PORT`, and point `run.ts` at it with `FUZZ_BASE`.

`fuzz/campaign.sh [tag]` runs each mode on its own fresh instance (`SEEDS_MONKEY`, `SEEDS_INPUT`,
`SEEDS_URL`, `SEEDS_API`, `SEEDS_DANGER`, `STEPS`, `MIN_BUDGET`, `MODES`) and merges the reports.

| Env | Default | |
| --- | --- | --- |
| `FUZZ_BASE` | `http://127.0.0.1:8196` | app origin |
| `FUZZ_TOKEN_FILE` | (required) | dev seed token; put into `sessionStorage` by an init script, scrubbed from all output |
| `FUZZ_OUT` | `/work/.build-cache/uifuzz` | output root (`/tmp` is nearly full) |
| `FUZZ_ROUTING` | detected | `hash` (`/#/dev/hello`) or `path` (`/dev/hello`) |
| `FUZZ_OWNER` / `_REPO` / `_ORG` / `_PR` / `_ISSUE` | `dev` / `hello` / `devorg` / `3` / `1` | seed names |

## Routing

The app uses browser-history routing (real paths, sign-in at `/login`); hash routes are still
supported for old builds. Every URL goes through `appUrl()` / `routeOf()` in `lib/config.ts`; the
mode is detected at start by opening `/login` without a hash (a path-routed build shows the sign-in
form there), or forced with `FUZZ_ROUTING`.

## Modes

- `monkey`: from a start page (dashboard, profile, org, code/tree/blob, branches, compare,
  releases, issues, PRs and their tabs, settings pages, search, notifications, new issue/PR),
  random clicks on visible enabled controls (overlay contents preferred while one is open),
  typing corpus payloads, keyboard (`/`, Escape, Tab, Enter, arrows, legacy hotkeys `t w y l b c
  g i` …), back/forward, reload, resize 390px ↔ 1280px, theme light/dark/auto.
- `input`: fills one form or dialog at a time (issue/PR titles and bodies, comments, labels,
  milestones, search and filters, settings, branch names, deploy keys, autolinks, rules, hooks,
  secrets…) with payloads, half the time with values the form accepts that still carry an
  injection (so the request reaches the API), submits, then visits pages where the stored content
  renders.
- `url`: mutated routes (unknown owners/repos, huge/negative/non-numeric numbers, bad
  percent-encoding, odd segments, `?ref=` `?q=` `?page=-1` `?tab=` …, anchors).
- `api`: an `/api` response rule from the paths the current page used (status
  401/403/404/409/422/500/502, slow, truncated/empty/HTML/null body, null/dropped/wrong-typed
  fields, empty/huge arrays, long/HTML/unicode strings), then reload and act.
- `danger` (last, on its own instance): the run-ending controls skipped elsewhere (sign out,
  rename, delete/transfer/archive repository, visibility).

`--seed-content` first writes injection payloads through the API into every user-content field the
server accepts (issue/PR titles and bodies, comments, labels, milestones, releases, branches,
autolinks, hooks, deploy keys, repository description and homepage; `lib/storedseed.ts`), so the
modes that follow browse stored content with the XSS oracles on. This is setup, not a substitute
for the UI: the input mode still goes through the forms.

Payloads (`lib/payloads.ts`) only ever set `window.__fuzz_xss` or call `alert`; external requests
are aborted by the harness, so nothing leaves the machine.

## Oracles (per step)

Uncaught page errors; white page (no body text / empty `#root`) or error screen; console errors
(classified, known noise ignored); any `dialog` or the XSS marker; live `<script>`, `on*`
attributes, `javascript:`/`data:text/html` URLs, iframes/objects in the DOM (a `javascript:` URL React 19 replaced with its throwing stub is reported apart as `unsafe-url`); requests to other
origins (user following a help link is not counted), the token anywhere but the `Authorization`
header of `/api` requests; backend 5xx (request and response body recorded); write requests that
404 (endpoint not mounted); request loops (>12 identical requests in 4s); horizontal overflow at
390px (with the element sticking out); Escape must close an open overlay; clicks intercepted by
another element when no overlay is open; spinners visible for more than 15s.
`npm run fuzz -- --selftest` plants each problem in a live page and checks that it is reported.

## Output, replay, minimisation

Each run writes `$FUZZ_OUT/run-<id>/` (or `--out`): `corpus.jsonl` (every sequence: mode, seed,
steps, writes, finding signatures), `findings.json`, `report-auto.md`, `repro/NNN-<kind>.json` and
`shots/NNN-<kind>-{light,dark}.png`. Every new failure is printed with its seed, mode and step list.

Findings are deduplicated by signature (kind + route template + normalised message; page errors,
console errors, 5xx and leaks ignore the route). After fuzzing, each unique failure is minimised:
the step list is cut after the failing step and chunks are removed while the same signature still
reproduces on replay (`--min-budget` replays, default 14), then screenshotted at the failing step.

```sh
npm run fuzz -- --replay /work/.build-cache/uifuzz/run-…/repro/001-pageerror.json   # prints steps, findings, REPRODUCED
npm run fuzz -- --modes url --seeds 7 --steps 25 -v                                  # regenerate seed 7 with a step log
npm run fuzz -- --merge run-a run-b                                                   # one report over several runs
npm run fuzz -- --reminimise /work/.build-cache/uifuzz/run-…                         # retry the failures that did not reproduce
```

Same seed, same app state, same steps: generation only reads the page to pick among visible
candidates, so a fresh instance replays a seed. Element targets are stored as descriptors (tag,
role, accessible name, href, type, index among equal ones, CSS path fallback).

| Flag | Default | |
| --- | --- | --- |
| `--modes` | `monkey,input,url,api` | comma list, plus `danger` |
| `--seeds` | `1-10` | `1-50`, `3,7,9` |
| `--steps` | `30` | actions per sequence |
| `--budget` | unlimited | stop after this many actions |
| `--min-budget` / `--no-minimise` | `14` | replays per failure |
| `--width` | `1280` | start viewport width |
| `-v` | | log every step and the API writes |

`npm run fuzz:typecheck` type-checks `fuzz/` with its own `tsconfig.json`.
