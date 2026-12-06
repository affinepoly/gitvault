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
| Platform | Pagination via `Link` header | next | - | lists show the first page only |
| Platform | Conditional requests / ETag caching | next | - | `If-None-Match` |
| Repo | Repository header: owner / name, visibility label, description, underline tabs with icons | done | legacy-import (repo-layout, code-view-header look) | `GET /repositories/{id}` |
| Repo | Open by `owner/name` | needs backend | - | `/repos/{owner}/{repo}` rewrite missing |
| Repo | List a user's / org's repositories | next | - | `/users/{user}/repos`, `/orgs/{org}/repos` |
| Repo | Create repository, edit settings | next | - | `POST /user/repos`, `PATCH /repositories/{id}` (writes not safe to expose yet) |
| Code | Branch picker, tree browsing, breadcrumbs | done | legacy-import (ReposHeaderRefSelector look; `repos-breadcrumb/Breadcrumb.tsx` imported as source) | `git/trees/{sha}` |
| Code | Blob view (text, binary detection) | done | legacy-import (BlobViewContent look: file header, line count, size) | `git/blobs/{sha}` |
| Code | Browse by tag or commit SHA | next | - | `git/trees`, `git/tags/{id}` |
| Code | Contents API (README rendering, file view by path) | next | - | `/contents/{path}` |
| Code | Syntax highlighting, Markdown rendering | next | - | client-only |
| Code | Raw / download links | needs backend | - | raw host not served |
| Branches | Branch table with default/protected labels and compare buttons | done | legacy-import (repos-branches `Layout.module.css`, `BranchesTable.module.css` imported) | `/branches` |
| Branches | Branch detail and protection summary | next | - | `/branches/{name}` |
| Branches | Create / delete branch | next | - | ref writes (unsafe to expose yet) |
| Refs | Ref list | done | legacy-import (table look) | `git/matching-refs/` |
| Refs | Filter refs by prefix | next | - | `git/matching-refs/{prefix}` |
| Compare | Branch compare: status, ahead/behind, commits, files, patch | done | legacy-import (`DiffFileHeader` reduced port, `LinesChangedCounterLabel` and `DiffFileHeader.module.css` imported) | `/compare/{base}...{head}` |
| Commits | Commit history | next | - | `/commits` |
| Commits | Commit detail with files and stats | next | - | `/commits/{ref}` |
| Releases | Release list (latest/draft/pre-release labels, body as text) | done | legacy-import (SidebarReleases entry, expanded to cards) | `/releases` |
| Releases | Latest release, release by tag, release detail | next | - | `/releases/latest`, `/releases/tags/{tag}`, `/releases/{id}` |
| Releases | Create / edit release, assets | needs backend | - | writes unsafe; asset storage missing |
| Collaboration | Issues, pull requests, reviews, timeline | needs backend | - | domain crates without API |
| Collaboration | Notifications, webhooks, checks UI | needs backend | - | in-memory stores only |
| Search | Code / repository search | needs backend | - |  |
| Platform | Design tokens (legacy names, own values), light/dark | done | legacy-import (token names from legacy CSS modules) | `src/tokens.css`; dimmed / high-contrast / colorblind themes next |
| Platform | React + TypeScript + Vite app, hash routes unchanged | done | new | see README |
| Platform | Icon set | done | legacy-import (Octicons via `@primer/octicons-react`, MIT, as in the legacy code) | `src/components/Icon.tsx` |
| Platform | Theme switcher (`data-color-mode`) | done | new | Auto / Light / Dark button in the top bar, kept in `localStorage` |
| Code | File tree side pane | done | legacy-import (repos-file-tree-view pane, re-written without Primer TreeView) | lazy `git/trees/{sha}` per directory; no search or resize |
| Branches | Ahead/behind bars | done | legacy-import (`AheadBehindCount.tsx` + CSS imported unchanged) | one compare per branch, first 20 branches only |
| Branches | Yours/Active/Stale tabs | needs backend | - | need author and date data |
| Other | AI assistants, cloud dev environments | out of scope | - |  |
