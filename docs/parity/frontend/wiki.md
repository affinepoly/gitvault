# Wiki — frontend coverage

## 1. Summary
- Legacy: **0 React packages** (no package under /work/frontend/packages has "wiki" in its name, and grep finds no React wiki app). Wiki pages are **server-rendered Rails views** (decoded config/routes.rb:5716-5737, `wiki#...`). The client side is the Gollum editor and sidebar JS in /work/frontend/app/assets/modules/wiki.ts and modules/gitvault/wiki/.
- web/src coverage: **none**.
- Backend: `gitvault-api-wikis` exposes only `POST /internal/wikis/audits` (HMAC-authenticated, internal) and is **not mounted**. The domain crate `gitvault-wikis` implements page listing, read, history, create, update and remove over the `<nwo>.wiki.git` repository, but **no HTTP API** exposes it. Legacy had no public wiki REST API either (crates/api/gitvault-api-wikis/src/lib.rs:1-6).

## 2. Legacy packages and code

| name | path | what it renders | main components | data/API consumed |
|---|---|---|---|---|
| (no React package) | — | — | — | — |
| wiki.ts entry | app/assets/modules/wiki.ts | Gollum editor setup on `#gollum-editor` (observe at ~:23), sidebar TOC and pages toggles, markup language registration (AsciiDoc, Markdown, Org, Pod, Textile, Creole, RDoc; imports :4-11) | gitvault/wiki/editor/gollum-editor + editor/langs/* | DOM only |
| wiki-edit.ts | app/assets/modules/gitvault/wiki/wiki-edit.ts | Edit-conflict check: polls the head commit every 5s and warns if the page changed | — | `fetch(el.getAttribute('data-url'))` returning the head SHA as text (wiki-edit.ts:16-20). Rails `wiki/:id/_current` (routes.rb:5730) |
| gollum.ts, legacy.ts | app/assets/modules/gitvault/wiki/ | editor helpers; rewrites legacy `#wiki-foo` anchors to `#foo` (legacy.ts:6) | — | none |

Rails web routes behind the HTML (decoded config/routes.rb): preview `POST wiki/_preview` (:5716), index (:5717), create (:5718), update/delete `wiki/:id` (:5719-5720), compare (:5721-5725), history (:5723, :5731), pages list `wiki/_pages` (:5726), new `wiki/_new` (:5727), revert (:5728, :5733), edit `wiki/:id/_edit` (:5729), current head (:5730), TOC (:5732), show `wiki/:id` and versioned/path forms (:5734-5736). Repo settings toggles: routes.rb:4654-4655 (`update_wiki_settings`, `update_wiki_access`).

## 3. web/src today
None. There is no wiki tab in RepoPage.tsx:14-20.

## 4. Missing

| page / feature | components needed | backend endpoint / data | Rust status |
|---|---|---|---|
| Wiki home / page view (`/:owner/:repo/wiki`, `/wiki/:page`) with sidebar, footer, TOC | page renderer for many markup formats, sidebar/footer, TOC | read a page and render markup: domain `WikiService::find`/`read` (crates/domain/gitvault-wikis/src/service.rs:201, :215). Sidebar/footer detection is `is_sidebar`/`is_footer` in page.rs:179-184 | missing (domain only, no route). No markup renderer route either. |
| Pages list (`wiki/_pages`) | list | domain `pages` (service.rs:193) | missing (domain only) |
| Page history and compare/diff | history list, diff view | domain `history` (service.rs:221). Diff could use git compare, but the core compare route is for the main repo (branches/mod.rs:79) and not for the `.wiki.git` repo id | missing (domain only) |
| Revert | button | none | missing |
| New / edit page (Gollum editor with format picker, preview, edit-conflict check) | markdown/markup editor, format select, preview | domain `create` (service.rs:277), `update` (:316); write permission `writable` (:164); head SHA `head` (:159) | missing (domain only); no preview route |
| Delete page | dialog | domain `remove` (service.rs:371) | missing (domain only) |
| Clone wiki over git | — | gitvault-git-http (not mounted, per brief) | missing in the served binary |
| Wiki settings (enable wiki, restrict editing) | repo settings toggles | `has_wiki` on the repo model (crates/domain/gitvault-repos/src/model.rs:137); PATCH /repositories/{id} (repos/mod.rs:74) accepts `has_wiki` (repos/handlers.rs:470-473); "restrict editing" maps to `world_writable_wiki` in the wiki policy (crates/domain/gitvault-wikis/src/policy.rs:11-18), but no API sets it | served (enable/disable only); restrict-editing missing |
| Internal audit | not a UI feature | POST /internal/wikis/audits (crates/api/gitvault-api-wikis/src/lib.rs:49) | implemented in gitvault-api-wikis, not mounted |

A wiki UI would need new API routes over the domain service (list, get, history, create, update, delete, render) before any page can be built.

## 5. Notes / reassignments
- No packages assigned and none found. Nothing to reassign.
