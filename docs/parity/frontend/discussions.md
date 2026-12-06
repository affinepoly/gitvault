# Discussions — frontend coverage

## 1. Summary
- Legacy: only 1 package (`discussion-spotlight-container-element`, a small Catalyst element). Discussions in the legacy app are **server-rendered Rails views** (decoded config/routes/discussions.rb, org_level_discussions.rb). The client side is about 20 DOM-behaviour modules in /work/frontend/app/assets/modules/gitvault/discussions/ (about 2.2k lines).
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: `gitvault-api-discussions` has 3 **read-only** routes (list, get, comments) and is **not mounted**. The domain crate `gitvault-discussions` has write operations (create, comment, vote, answer, lock, pin, poll, categories), but no API exposes them.

## 2. Legacy packages and code

| name | path | what it renders | main components | data/API consumed |
|---|---|---|---|---|
| discussion-spotlight-container-element | packages/discussion-spotlight-container-element | Catalyst `<discussion-spotlight-container>` (@controller at discussion-spotlight-container-element.ts:3): makes a whole spotlight card clickable unless text is selected or a meta key is held | 1 TS file, 0 tsx | none (DOM only) |

Non-React legacy modules (app/assets/modules/gitvault/discussions/*.ts, plus orgs/discussion.ts, graphs/discussion-*.ts, command-palette/main-window-commands/discussion.ts). They enhance server HTML and call Rails web endpoints:
- search-input-providers.ts:19-57: query-builder suggestions; `fetch` JSON from the `data-suggestable-authors-path` and `data-suggestable-labels-path` attributes (Rails `author_suggestions`, `label_suggestions`, config/routes/discussions.rb:38-41). Categories come inline from `data-suggestable-categories`.
- voting.ts:10/48 (upvote via form `data-url`), polls-voting.ts:8/160 (poll vote, then refetch the poll HTML), polls-preview.ts:12 (poll preview, routes/discussions.rb:48-49, 89-90).
- edit-comment-form.ts:58-59 (fetch comment permissions JSON, routes/discussions.rb:63, 72), comment-actions-dialog.ts:25 (loads `data-src` actions menu, :60/:70).
- answer-button.ts, optimistic-reactions.ts, categories.ts, create-discussion.ts, schedule-submit.ts, spotlights.ts, thread-expansion.ts, whats-new.ts, validation.ts: form and DOM behaviour on server-rendered pages.
- No GraphQL and no React app.

Rails web routes behind the HTML (decoded config/routes/discussions.rb): `resources :discussions, param: :number` (:31) with category filter (:33), categories CRUD (:22), sections (:28), comments + threads (:58-64), body/sidebar/timeline/title/poll/spotlights/category_pin/repository_transfer/lock (:70-112). Org-level discussions: org_level_discussions.rb:13-16 (`/orgs/:org/discussions`, categories, new, choose).

## 3. web/src today
None. There is no discussions tab in RepoPage.tsx:14-20.

## 4. Missing

Rust routes are in crates/api/gitvault-api-discussions/src/lib.rs (`routes()` at :95). gitvault-server does not merge them (app.rs:458-469).

| page / feature | components needed | backend endpoint | Rust status |
|---|---|---|---|
| Repo discussions list (`/:owner/:repo/discussions`, with category filter) | list with category sidebar, filters/search, pinned/spotlights | GET /repositories/{id}/discussions (lib.rs:97) | implemented in gitvault-api-discussions, not mounted. The handler only paginates, oldest first, with no category, sort or search filter (handlers.rs:77-96). Labels come from a backend port because the domain does not model them (lib.rs:90-92). |
| Discussion page (body, answer, poll, reactions, labels, sidebar) | header, markdown body, answer marker, poll view, sidebar | GET /repositories/{id}/discussions/{number} (lib.rs:98) | implemented in gitvault-api-discussions, not mounted |
| Comment timeline with threaded replies | comment list, thread expansion | GET /repositories/{id}/discussions/{number}/comments (lib.rs:99) | implemented in gitvault-api-discussions, not mounted (read only) |
| Categories list / management | category editor, emoji picker | none (domain `create_category`/`update_category`/`delete_category` exist in crates/domain/gitvault-discussions/src/service.rs) | missing (no API) |
| New discussion (choose category, form, poll) | form, markdown editor, poll builder | none (domain `create_discussion`) | missing (no API) |
| Edit / delete / close / reopen / lock / unlock / transfer | menus, dialogs | none (domain `update_discussion`, `delete_discussion`, `close`, `reopen`, `lock`, `unlock`) | missing (no API; transfer is not in the domain) |
| Add / edit / delete comment, reply, mark answer | CommentBox, answer button | none (domain `add_comment`, `update_comment`, `delete_comment`, `mark_answer`, `unmark_answer`) | missing (no API) |
| Upvote, poll vote | vote buttons | none (domain `set_upvote`, `vote`) | missing (no API) |
| Pin / spotlight / pin to category | pin dialog | none (domain `pin`, `unpin`, `pin_to_category`) | missing (no API) |
| Convert issue to discussion | dialog in issue view | none (domain `convert_issue`) | missing (no API) |
| Reactions | reaction picker | none found in this crate | missing |
| Author / label suggestions for search | query builder | none | missing |
| Org discussions (`/orgs/:org/discussions`) | list | none (domain `configure_org`, `org_repo`; no API route) | missing |
| Insights graphs (page views, contributors) | charts | none | missing |

## 5. Notes / reassignments
- No package reassignments. Most of this area has no legacy React to port: the pages would be new React built from the Rails views and the modules listed above.
- Category filter, sorting and search would need new query parameters, or filtering on the client.
