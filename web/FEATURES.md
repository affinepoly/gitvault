# Feature inventory

Status: **done**, **next** (backend exists, UI not built), **needs backend**,
**out of scope**. Source: **legacy-import** (look or code ported from the legacy frontend, see `LEGACY_MAP.md`) or **new**. "Backend" means the module in `crates/api/gitvault-api`.

| Area | Feature | Status | Source | Endpoint / note |
| --- | --- | --- | --- | --- |
| Auth | Token sign-in, token kept for the session, 401 message shown | done | new | `Authorization: token` |
| Auth | Sign out | done | new | client-side |
| Auth | Revoke credentials | next | - | `POST /credentials/revoke` |
| Auth | Password / OAuth / 2FA login, account settings | needs backend | - |  |
| Platform | Rate-limit footer | done | new | `X-RateLimit-*` |
| Platform | Legacy error body display, docs link | done | new | `{message, documentation_url, status}` |
| Platform | Pagination via `Link` header | done | new | commit counts, all branch pages |
| Platform | Response cache and shared in-flight requests; GETs revalidate (`cache: no-cache`, ETag / 304) so a reload never shows stale data | done | new | SHA objects per session, others 30 s in memory, dropped on every write |
| Repo | App frame: global nav, crumbs, search button, create menu, user menu, repo tab bar with counters | done | legacy-import (global-navigation, global-create-menu) | Settings shows a placeholder until its routes land |
| Repo | Overview: title row, Watch/Fork/Star (stubs), ref selector, counts, Code clone panel, About and Releases sidebar | done | legacy-import (repos-overview, code-view) | `GET /repos/{owner}/{repo}` |
| Repo | Public URLs `/{owner}/{repo}/...` (browser paths as legacy, SPA fallback in `dev_server.py`), old `/#/...` bookmarks and `#/repo/{id}` links redirect | done | new | `/repos/{owner}/{repo}` |
| Repo | List a user's / org's repositories (filter, type, sort, density, pages) | done | legacy-import (repos-list, org-repos-list) | `/users/{user}/repos`, `/orgs/{org}/repos`; filtering client-side |
| Accounts | Home dashboard: Top repositories, pull request and issue lists, feed, explore | done | legacy-import (dashboard-repositories, dashboard-lists); feed new (legacy look) | `/user/repos`, `/search/issues`, `/users/{u}/received_events`, `/search/repositories` |
| Accounts | User profile: vcard, popular repositories, activity, repositories, stars, followers, following | done | new (legacy look), repos-list, profile-reference | `/users/{u}` and below; Follow / Edit profile are stubs |
| Accounts | Organisation: header, overview, repositories with type sidebar, people, teams, team page | done | new (legacy look), org-repos-list | `/orgs/{o}` and below, `/orgs/{o}/teams/{slug}`; team members need backend |
| Repo | Create repository | next | - | `POST /user/repos` |
| Settings | Repository settings frame and navigation (`/{o}/{r}/settings/...`) | done | new (legacy look, `navigation/_edit_repository.html.erb`) | Copilot, Codespaces, Models omitted |
| Settings | General: rename, template, default branch, features, merge settings, sign-off, danger zone (visibility, transfer, archive, delete dialogs) | done | new (legacy look, `edit_repositories/pages/options.html.erb`) | `PATCH`/`DELETE /repos/{o}/{r}` (served), `POST .../transfer`, `POST .../branches/{b}/rename` |
| Settings | Collaborators and teams, email notifications | done | new (legacy look, `managed_access.html.erb`, `notifications.html.erb`) | `collaborators`, `invitations`, `teams`, `notifications/email` (mocked until mounted) |
| Settings | Rulesets list and editor, branch protection rules, tag protection | done | legacy-import (repos-rules, bypass-actors, repos-rules-types) | `rulesets`, `branches/{b}/protection` (mocked until mounted) |
| Settings | Webhooks (form, recent deliveries, redeliver), deploy keys, autolink references | done | new (legacy look, `views/hooks`, `hook_deliveries`, `deploy_keys`, `key_links`) | `hooks`, `keys`, `autolinks` (mocked until mounted) |
| Settings | Actions secrets and variables, environments, Pages | done | legacy-import (actions-secrets-variables-list, encryption sealed box) | `actions/secrets` (sealed box), `actions/variables`, `environments`, `pages` (mocked until mounted) |
| Code | Ref selector (branches/tags, filter, create branch), tree browsing, breadcrumbs, latest commit, per-file last commit | done | legacy-import (ref-selector, repos-breadcrumb, LatestCommit, directory) | `git/trees`, `commits?path=`, `POST git/refs` |
| Code | Blob view: Preview/Code, line numbers, lines/loc/size, copy, download, edit (Raw, Blame are stubs) | done | legacy-import (BlobViewContent) | `git/blobs/{sha}` |
| Code | Web editor: edit / new file, Preview (rendered Markdown, line diff), commit to the branch or a new branch and propose a pull request, "Add file" | done | legacy port (blob-edit, web-commit-dialog, AddFileDropdownButton) | `PUT`/`DELETE contents/{path}`, `POST git/refs`; textarea instead of CodeMirror, rename is two commits, no upload |
| Code | Browse by tag or commit SHA | done | new | longest known ref wins in the URL |
| Code | README rendering (GFM, relative links; relative images are placeholders) | done | legacy-import (Readme box) | from the tree, no `/readme` |
| Code | Syntax highlighting | next | - | client-only |
| Code | Raw / download links | needs backend | - | raw host not served |
| Branches | Overview / Yours / Active / Stale / All, search, pagination, table, action menu | done | legacy-import (repos-branches) | `/branches` + one `commits` per branch; Yours needs `/user` |
| Branches | Branch detail and protection summary | next | - | `/branches/{name}` |
| Branches | Create branch ("New branch" dialog, branch picker) | done | legacy port (create-branch-button-ui, ref-selector CreateRefAction) | `POST git/refs`; delete is next |
| Refs | Ref list with Releases/Tags subnav | done | new (legacy look) | `git/matching-refs/` |
| Refs | Filter refs by prefix | next | - | `git/matching-refs/{prefix}` |
| Compare | Range editor, merge status, summary, commits by day, diff file tree, file headers, unified diffs | done | legacy-import (diffs, diff-lines, diff-file-header, diff-file-tree) | `/compare/{base}...{head}`; split view, context expansion next |
| Commits | Commit history: ref selector, History for a path, user filter, groups by day, Previous / Next | done | legacy-import (packages/commits Layout, ListHeader, Pagination, CommitGroup) | `/commits?sha=&path=&author=&page=` |
| Commits | Commit detail: header (Browse files, attribution, message, parents, DiffStats), file tree and diffs | done | legacy-import (packages/commits CommitHeader + CSS) | `/commits/{ref}`; branch/tag containment and comments need backend |
| Releases | Release list (labels, Markdown body, Releases/Tags subnav, Draft stub) | done | new (legacy look) | `/releases` |
| Releases | Release page by tag (`/releases/tag/{tag}`), Latest label, title links to it | done | new (legacy look) | `/releases/tags/{tag}`, `/releases/latest` |
| Repo | Activity page (`/{o}/{r}/activity`) | done | new (legacy look, feed items) | `/repos/{o}/{r}/events` |
| Releases | Create / edit release, assets | needs backend | - | writes unsafe; asset storage missing |
| Collaboration | Issues, pull requests, reviews, timeline | needs backend | - | domain crates without API |
| Collaboration | Pull request reviews: review menu (Comment / Approve / Request changes, summary, pending comments, discard), inline threads on Files changed (hover add-comment, drag for multi-line ranges, replies, edit/delete, resolve/unresolve, Pending labels), review threads with diff preview and Outdated / Resolved labels in the Conversation timeline | done | legacy-import (pull-requests review-menu, toolbar ReviewMenuButton, comments ThreadPreview / PendingCommentPreview; diff-lines conversations) | `/pulls/{n}/comments[/{id}/replies]`, `/pulls/comments/{id}`, `/pulls/{n}/reviews[/{id}[/comments,/events]]` (not mounted yet, mocked); proposed: `pull_request_review_id` on comment create, `/pulls/comments/{id}/resolution` |
| Collaboration | Notifications inbox: filters, group by repository/date, mark read/done, unsubscribe, watch menu | done | new (legacy list-item CSS), notifications-subscriptions-menu | `/notifications` and thread / repo subscription endpoints (mocked until mounted); Saved needs backend |
| Collaboration | Checks UI | needs backend | - | in-memory stores only |
| Search | Repository, issue, pull request and user search with type counts, sort, qualifier dropdowns | done | legacy-import (blackbird-search results, search-dropdown) | `/search/{repositories,issues,users}` (mocked until mounted) |
| Search | Code search | needs backend | - | stub page |
| Platform | Design system: @primer/react, @primer/primitives (light/dark), @primer/css in the lowest layer | done | legacy-import (same packages as legacy) | other themes next |
| Platform | React + TypeScript + Vite app | done | new | see README |
| Platform | Brand assets generated from source (`npm run assets`) | done | new | favicons, icons, manifest, OG image, identicons |
| Platform | Icon set | done | legacy-import (Octicons via `@primer/octicons-react`, as in the legacy code) | imported directly |
| Platform | Theme switcher (`data-color-mode`) | done | new | Appearance in the user menu, kept in `localStorage` |
| Code | File tree side pane with Go to file and resize | done | legacy-import (repos-file-tree-view) | lazy `git/trees/{sha}`; `recursive=1` for search |
| Branches | Ahead/behind bars | done | legacy-import (`AheadBehindCount.tsx` + CSS imported unchanged) | one compare per branch, first 20 branches only |
| Actions | Workflows sidebar (pin, filter, footer links), runs list with filter qualifiers (`workflow:`, `event:`, `is:`, `branch:`, `actor:`), status icons, pagination, cancel / delete from the row menu | done | legacy-import (actions-workflows, layout-primitives, list-view) | `/actions/workflows`, `/actions/runs`, `/actions/workflows/{id}/runs` (gitvault-api-actions, not mounted: mocked; "not available yet" on 404); pins kept in `localStorage` |
| Actions | Run page: header with Cancel workflow / Re-run jobs (all, failed) and the re-run dialog, jobs list pane, summary bar, run graph by `needs` with matrix groups, annotations, artifacts (download, digest, delete) | done | legacy-import (actions-run-jobs-list); summary, graph, annotations, artifacts new (legacy look) | `/actions/runs/{id}`, `/jobs`, `/artifacts`, `/cancel`, `/rerun`, `/rerun-failed-jobs`, `/check-runs/{id}/annotations`; polls every 5 s while running |
| Actions | Job logs: collapsible steps with durations, line numbers and `?l=` line links, `##[group]` folding, error/warning/command lines, ANSI 16/256/24-bit colours, search, timestamps, full screen, raw log, re-run job | done | legacy-import (log parser, check-step look) | `/actions/jobs/{id}/logs`, `POST /actions/jobs/{id}/rerun` (both missing in the Rust crate: mocked) |
| Actions | Caches, usage, new workflow, workflow dispatch, status badge, attempts navigation | needs backend | - | sidebar links show "not available yet" |
| Insights | Pulse, Contributors, Traffic, Commits, Code frequency on a ported ChartCard with an SVG renderer; Dependency graph (SBOM), Network (default branch), Forks (list and tree) | done | legacy-import (repos-pulse, repos-contributors-chart, repos-traffic, repos-commit-activity, repos-code-frequency, chart-card); dependency graph, network, forks new (legacy look) | `/stats/*`, `/traffic/*`, `/forks`, `/dependency-graph/sbom` mocked until mounted; `/commits`, `/releases`, `/compare` live |
| Security | Overview, policy (SECURITY.md), advisories list/view, Dependabot, code scanning and secret scanning lists and alert pages with dismiss / reopen | done | legacy-import (platform-patterns, dependabot-alert-*, code-scanning-*, secret-scanning-alerts); overview, advisories, code scanning body new (legacy look) | gitvault-api-security routes mocked until mounted (`hide_secret=true` always); `security-advisories` needs backend |
| Wiki | Page view with Pages box, custom sidebar/footer, clone URL; pages list; history; new/edit page with preview, delete, edit-conflict check | done | new (legacy look, after decoded `app/views/wiki/*`) | proposed `/repos/{o}/{r}/wiki[/pages[/{slug}[/history]]]`: needs backend, mocked |
| Projects | Repository projects list (open/closed, search, sort, templates, unlink); project page with view tabs, table and board (move to column) | done | legacy-import (repository-projects, memex components) | Projects v2 REST (gitvault-api-projects, not mounted: mocked); repo link list and views list need backend |
| Other | AI assistants, cloud dev environments | out of scope | - |  |
