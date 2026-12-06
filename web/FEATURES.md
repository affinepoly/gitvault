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
| Platform | Response cache and shared in-flight requests | done | new | SHA objects per session, others 30 s; ETag next |
| Repo | App frame: global nav, crumbs, search button, create menu, user menu, repo tab bar with counters | done | legacy-import (global-navigation, global-create-menu) | tabs without pages show a placeholder |
| Repo | Overview: title row, Watch/Fork/Star (stubs), ref selector, counts, Code clone panel, About and Releases sidebar | done | legacy-import (repos-overview, code-view) | `GET /repos/{owner}/{repo}` |
| Repo | Public URLs `#/{owner}/{repo}/...`, old `#/repo/{id}` links redirect | done | new | `/repos/{owner}/{repo}` |
| Repo | List a user's / org's repositories (filter, type, sort, density, pages) | done | legacy-import (repos-list, org-repos-list) | `/users/{user}/repos`, `/orgs/{org}/repos`; filtering client-side |
| Accounts | Home dashboard: Top repositories, pull request and issue lists, feed, explore | done | legacy-import (dashboard-repositories, dashboard-lists); feed new (legacy look) | `/user/repos`, `/search/issues`, `/users/{u}/received_events`, `/search/repositories` |
| Accounts | User profile: vcard, popular repositories, activity, repositories, stars, followers, following | done | new (legacy look), repos-list, profile-reference | `/users/{u}` and below; Follow / Edit profile are stubs |
| Accounts | Organisation: header, overview, repositories with type sidebar, people, teams | done | new (legacy look), org-repos-list | `/orgs/{o}` and below; team pages next |
| Repo | Create repository, edit settings | next | - | `POST /user/repos`, `PATCH /repositories/{id}` (writes not safe to expose yet) |
| Code | Ref selector (branches/tags, filter), tree browsing, breadcrumbs, latest commit, per-file last commit | done | legacy-import (ref-selector, repos-breadcrumb, LatestCommit, directory) | `git/trees`, `commits?path=` |
| Code | Blob view: Preview/Code, line numbers, lines/loc/size, copy, download (Raw, Blame, edit are stubs) | done | legacy-import (BlobViewContent) | `git/blobs/{sha}` |
| Code | Browse by tag or commit SHA | done | new | longest known ref wins in the URL |
| Code | README rendering (GFM, relative links; relative images are placeholders) | done | legacy-import (Readme box) | from the tree, no `/readme` |
| Code | Syntax highlighting | next | - | client-only |
| Code | Raw / download links | needs backend | - | raw host not served |
| Branches | Overview / Yours / Active / Stale / All, search, pagination, table, action menu | done | legacy-import (repos-branches) | `/branches` + one `commits` per branch; Yours needs `/user` |
| Branches | Branch detail and protection summary | next | - | `/branches/{name}` |
| Branches | Create / delete branch | next | - | ref writes (unsafe to expose yet) |
| Refs | Ref list with Releases/Tags subnav | done | new (legacy look) | `git/matching-refs/` |
| Refs | Filter refs by prefix | next | - | `git/matching-refs/{prefix}` |
| Compare | Range editor, merge status, summary, commits by day, diff file tree, file headers, unified diffs | done | legacy-import (diffs, diff-lines, diff-file-header, diff-file-tree) | `/compare/{base}...{head}`; split view, context expansion next |
| Commits | Commit history | next | - | `/commits` |
| Commits | Commit detail with files and stats | next | - | `/commits/{ref}` |
| Releases | Release list (labels, Markdown body, Releases/Tags subnav, Draft stub) | done | new (legacy look) | `/releases` |
| Releases | Latest release, release by tag, release detail | next | - | `/releases/latest`, `/releases/tags/{tag}`, `/releases/{id}` |
| Releases | Create / edit release, assets | needs backend | - | writes unsafe; asset storage missing |
| Collaboration | Issues, pull requests, reviews, timeline | needs backend | - | domain crates without API |
| Collaboration | Notifications inbox: filters, group by repository/date, mark read/done, unsubscribe, watch menu | done | new (legacy list-item CSS), notifications-subscriptions-menu | `/notifications` and thread / repo subscription endpoints (mocked until mounted); Saved needs backend |
| Collaboration | Webhooks, checks UI | needs backend | - | in-memory stores only |
| Search | Repository, issue, pull request and user search with type counts, sort, qualifier dropdowns | done | legacy-import (blackbird-search results, search-dropdown) | `/search/{repositories,issues,users}` (mocked until mounted) |
| Search | Code search | needs backend | - | stub page |
| Platform | Design system: @primer/react, @primer/primitives (light/dark), @primer/css in the lowest layer | done | legacy-import (same packages as legacy) | other themes next |
| Platform | React + TypeScript + Vite app | done | new | see README |
| Platform | Brand assets generated from source (`npm run assets`) | done | new | favicons, icons, manifest, OG image, identicons |
| Platform | Icon set | done | legacy-import (Octicons via `@primer/octicons-react`, as in the legacy code) | imported directly |
| Platform | Theme switcher (`data-color-mode`) | done | new | Appearance in the user menu, kept in `localStorage` |
| Code | File tree side pane with Go to file and resize | done | legacy-import (repos-file-tree-view) | lazy `git/trees/{sha}`; `recursive=1` for search |
| Branches | Ahead/behind bars | done | legacy-import (`AheadBehindCount.tsx` + CSS imported unchanged) | one compare per branch, first 20 branches only |
| Other | AI assistants, cloud dev environments | out of scope | - |  |
