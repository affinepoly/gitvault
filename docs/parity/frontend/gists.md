# Gists — frontend coverage

## 1. Summary
- 1 legacy React package (`gist-react`, 22 TS files, 15 .tsx). It is an early milestone: every page renders hard-coded example data and makes no fetch calls. The real gist site is still Rails-rendered (config/routes/gist.rb), with small DOM-behaviour modules under /work/frontend/app/assets/modules/gitvault/gist/.
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: the full gist REST API is implemented in `gitvault-api-gists` but **not mounted** in gitvault-server.

## 2. Legacy packages

| name | path | what it renders | main components | data/API consumed |
|---|---|---|---|---|
| gist-react | packages/gist-react | Gist app: "your gists" list, starred list, new-gist editor, gist viewer with comments | GistLayout + GistSidebarNav, YourGistsPage, StarredGistsPage, NewGistPage (NewGistForm, FileEditor, FileNavRow), GistViewPage (GistFilePreview, CommentsFeed, Comment, CommentBox), GistsList/GistsListItem | Registered with `registerDataRouterApp(gistApp)` (gist-react.ts:22). Routes in routes/gist-routes.ts: `/gists` layout (:10), index `/gists` (:19), `/gists/starred` (:28), `/gists/new` (:37), `/gists/:gistId` (:47), all `createQueryRouteConfig` with no queries. **Data is placeholder only**: YourGistsPage.tsx:6/20 uses `exampleGists`, StarredGistsPage.tsx:5/18 uses `exampleStarredGists`, GistViewPage uses `findExampleGist` (data/gist-lookup.ts:26), CommentsFeed.tsx:4 uses `exampleGistComments`. The `fetch(` hits in data/example-*.ts are text inside sample gist files, not real calls. No GraphQL. Avatars come from `/${owner}.png` (GistsListItem.tsx:36). |

Legacy non-React gist code (/work/frontend/app/assets/modules, loaded from modules/gist.ts):
- gitvault/gist/gist-edit.ts: language detection on filename change, `fetch` to the element's `data-language-detection-url` (gist-edit.ts:70-85); Rails route `GET /detect_language` (decoded config/routes/gist.rb:9).
- gitvault/gist/drag-drop.ts, task-lists.ts, permalink-comments.ts: DOM behaviour on server-rendered pages.
- The Rails web routes being replaced: config/routes/gist.rb:6-25 (new, create, discover, forked, starred, search, mine), :49-59 (raw), :140-163 (show, json, edit, revisions, forks, stargazers, update, star/unstar, fork, delete, comments enable/disable).

## 3. web/src today
None. No route in App.tsx:51-55 and nothing in api/client.ts talks to /gists.

## 4. Missing
All gist pages are missing from web/src. What each one needs (Rust routes from crates/api/gitvault-api-gists/src/lib.rs, `routes()` at :73; none merged by gitvault-api app_with, app.rs:458-469):

| page / feature | components needed | backend endpoint | Rust status |
|---|---|---|---|
| Your gists (`/gists`, Rails `/mine`) | list, file preview, sidebar nav | GET /gists (lib.rs:81) | implemented in gitvault-api-gists, not mounted |
| A user's gists | list | GET /users/{login}/gists -> /user/{user_id}/gists (lib.rs:77, rewrite rules.rs:229/443) | implemented in gitvault-api-gists, not mounted |
| Discover (public gists) | list | GET /gists/public (lib.rs:79) | implemented in gitvault-api-gists, not mounted |
| Starred gists | list | GET /gists/starred (lib.rs:83) | implemented in gitvault-api-gists, not mounted |
| Forked gists (Rails `/forked`) | list | none (the REST API has only per-gist forks, lib.rs:90) | missing |
| Gist search (Rails `/search`) | search box, results | none | missing |
| New gist | filename + editor + markdown preview, public/secret choice | POST /gists (lib.rs:81) | implemented in gitvault-api-gists, not mounted |
| Language detection while typing a filename | — | none (Rails `/detect_language`) | missing (could be done client-side) |
| Gist view (files, metadata, header actions) | header, file nav, file renderer | GET /gists/{gist_id} (lib.rs:85) | implemented in gitvault-api-gists, not mounted |
| Raw file / download zip | links | file `raw_url` in the gist body; Rails `/:user/:gist/raw...` and `/download` web routes are not in Rust | missing (no raw or zip route) |
| Edit / delete gist | editor | PATCH/POST, DELETE /gists/{gist_id} (lib.rs:85) | implemented in gitvault-api-gists, not mounted |
| Revisions | revision list + diff | GET /gists/{gist_id}/commits (lib.rs:94), GET /gists/{gist_id}/{version} (lib.rs:106) | implemented in gitvault-api-gists, not mounted. A diff between revisions would be computed on the client. |
| Star / unstar / is starred | buttons | GET/PUT/DELETE /gists/{gist_id}/star (lib.rs:92) | implemented in gitvault-api-gists, not mounted |
| Fork / list forks | button, list | GET/POST /gists/{gist_id}/forks (lib.rs:90) | implemented in gitvault-api-gists, not mounted |
| Stargazers | list | none | missing |
| Comments (list/create/edit/delete) | CommentsFeed, CommentBox (markdown editor) | GET/POST /gists/{gist_id}/comments (lib.rs:96), GET/PATCH/POST/DELETE .../comments/{comment_id} (lib.rs:98) | implemented in gitvault-api-gists, not mounted |
| Enable/disable comments, make public | toggles | none | missing |
| Markdown preview of comments/files | — | none (no /markdown route in any crate; grep for "/markdown" under crates/ finds nothing) | missing |
| Gist clone over git | — | gitvault-git-http is not mounted (see brief) | missing in the served binary |

The client also needs write methods: api/client.ts is GET-only (brief).

## 5. Notes / reassignments
- No reassignments. gist-react is the only gist package.
- The legacy React package itself is unfinished (placeholder data), so the Rails views (gists/gists#show etc.) are the real behaviour to match.
