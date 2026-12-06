# End-to-end pass

Drives a running GitVault dev instance (React app + `gitvault-server`, see `../README.md`) in
headless Chromium, the way a user would: sign in on `/login` with a token, then click through the
app. Plain Node with type stripping (Node 23.6+) on the `playwright` library already in the dev
dependencies; `@playwright/test` is not used.

```sh
npm run e2e                                   # flows 1-10
GITVAULT_E2E_ONLY=3,4 npm run e2e             # some flows
npm run e2e:typecheck                         # tsc over e2e/
```

| Env | Default | |
| --- | --- | --- |
| `GITVAULT_E2E_BASE` | `http://172.17.0.5:8137` | app origin (served by `dev_server.py`) |
| `GITVAULT_E2E_TOKEN_FILE` | `/work/dev-token.txt` | token file; the token is only typed into the sign-in form and is scrubbed from all output |
| `GITVAULT_E2E_OUT` | `/work/.build-cache/e2e` | output root; each run writes `run-<id>/` with screenshots, `report.md`, `report.json` |
| `GITVAULT_E2E_OWNER` / `_REPO` / `_ORG` | `dev` / `hello` / `devorg` | seed names |
| `GITVAULT_E2E_PR` / `_CLOSES` | `3` / `2` | seeded pull request and the issue its body closes |
| `GITVAULT_E2E_FORWARD_PORT` | `9137` | local port of the flow 9 TCP forward |
| `GITVAULT_E2E_HTTP_CACHE` | unset | `1` keeps Chromium's HTTP cache on for every flow (by default it is off except in the check that shows the stale-cache problem) |

Flows (`flows.ts`): 1 account (sign-in, header, dashboard, profile, org), 2 code (tree, file,
branch picker, commits, compare, releases), 3 issues (filters, comment, edit, labels, assignee,
close/reopen, Markdown issue), 4 pull request #3 (tabs, diff, inline comment, review, merge,
"Closes #2"), 5 new pull request (editor: new file on a new branch, PR, inline comment, close), 6 settings (rename,
features, collaborators, branch protection, webhooks, deploy keys, autolinks, secrets), 7 search,
8 notifications and backend-limited tabs (UI state compared with what the API serves),
9 port-forward (127.0.0.1 forward: no request, link or image may leave it), 10 light/dark and a
390 px viewport.

Each step records a failure with a screenshot and the flow goes on; console errors, page errors,
4xx/5xx and failed requests, broken images and "not available yet" panels are collected for every
page. Exit code 1 when a step failed.

Rerunning: names created by a run carry its id, the run cleans up what it creates (branch, PR,
issue, rule, key, autolink) and restores what it changes (labels, assignee, state, repository name,
features). Merging PR #3 happens once; later runs see it merged and skip those steps, so reseed
(restart the server) for a full pass. Flow 5 makes its branch and file in the web editor ("Add file",
"Propose changes") and falls back to the API only if that fails. Flow 6 protects `main` with
"Do not allow bypassing the above settings" (legacy lets the owner through otherwise) and expects
the editor and the contents API to be refused; webhooks expect a loopback URL to be refused with
the server's reason (as legacy does) and create and delete one on `https://example.com/...`.
