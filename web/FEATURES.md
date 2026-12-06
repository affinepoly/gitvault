# Feature inventory

Status: **done**, **next** (backend exists, UI not built), **needs backend**,
**out of scope**. "Backend" means the module in `crates/api/gitvault-api`.

| Area | Feature | Status | Endpoint / note |
| --- | --- | --- | --- |
| Auth | Token sign-in, token kept for the session, 401 message shown | done | `Authorization: token` |
| Auth | Sign out | done | client-side |
| Auth | Revoke credentials | next | `POST /credentials/revoke` |
| Auth | Password / OAuth / 2FA login, account settings | needs backend | |
| Platform | Rate-limit footer | done | `X-RateLimit-*` |
| Platform | Legacy error body display, docs link | done | `{message, documentation_url, status}` |
| Platform | Pagination via `Link` header | next | lists show the first page only |
| Platform | Conditional requests / ETag caching | next | `If-None-Match` |
| Repo | Repository header: name, visibility, description, default branch | done | `GET /repositories/{id}` |
| Repo | Open by `owner/name` | needs backend | `/repos/{owner}/{repo}` rewrite missing |
| Repo | List a user's / org's repositories | next | `/users/{user}/repos`, `/orgs/{org}/repos` |
| Repo | Create repository, edit settings | next | `POST /user/repos`, `PATCH /repositories/{id}` (writes not safe to expose yet) |
| Code | Branch picker, tree browsing, breadcrumbs | done | `git/trees/{sha}` |
| Code | Blob view (text, binary detection) | done | `git/blobs/{sha}` |
| Code | Browse by tag or commit SHA | next | `git/trees`, `git/tags/{id}` |
| Code | Contents API (README rendering, file view by path) | next | `/contents/{path}` |
| Code | Syntax highlighting, Markdown rendering | next | client-only |
| Code | Raw / download links | needs backend | raw host not served |
| Branches | Branch list with default/protected badges | done | `/branches` |
| Branches | Branch detail and protection summary | next | `/branches/{name}` |
| Branches | Create / delete branch | next | ref writes (unsafe to expose yet) |
| Refs | Ref list | done | `git/matching-refs/` |
| Refs | Filter refs by prefix | next | `git/matching-refs/{prefix}` |
| Compare | Branch compare: status, ahead/behind, commits, files, patch | done | `/compare/{base}...{head}` |
| Commits | Commit history | next | `/commits` |
| Commits | Commit detail with files and stats | next | `/commits/{ref}` |
| Releases | Release list (draft/pre-release badges, body as text) | done | `/releases` |
| Releases | Latest release, release by tag, release detail | next | `/releases/latest`, `/releases/tags/{tag}`, `/releases/{id}` |
| Releases | Create / edit release, assets | needs backend | writes unsafe; asset storage missing |
| Collaboration | Issues, pull requests, reviews, timeline | needs backend | domain crates without API |
| Collaboration | Notifications, webhooks, checks UI | needs backend | in-memory stores only |
| Search | Code / repository search | needs backend | |
| Other | AI assistants, cloud dev environments | out of scope | |
