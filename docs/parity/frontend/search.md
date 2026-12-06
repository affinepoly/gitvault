# Search (code search, global search, repository/issue/user search, header search) — frontend coverage

## 1. Summary
- Legacy: 11 packages after reassignment. These are the `/search` page (`blackbird-search` data-router app, 84 ts/tsx), its dialogs, query parsers and experiments, the header search box (`quick-search`, `jump-to-element`, `query-builder(-element)`, `search-bar-events`) and the cache-warming helper. Plus non-package code in /work/frontend/app/components/search/* (qbsearch input and suggestion providers).
- web/src: **none**. There is no search route, box or API call.
- Backend: `GET /search/repositories`, `/search/issues` and `/search/users` are **implemented in gitvault-api-search but not mounted** (gitvault-api-search/src/lib.rs:64-72). Behind them is the domain crate gitvault-search with an **in-memory adapter only** ("Elasticsearch itself and code search (Blackbird) are not here", crates/domain/gitvault-search/src/lib.rs:1-4). Code, commit, topic, label, discussion, package and wiki search are **missing** (gitvault-api-search/src/lib.rs:10-13 "Not ported: … code, commit, topic and label search").

## 2. Legacy packages
Paths are relative to /work/frontend/packages.

| name | what it renders | main components | data/API consumed |
|---|---|---|---|
| blackbird-search | `/search` results page and home (data-router app). Search types: code, repositories, issues, pullrequests, discussions, users, commits, registrypackages, wikis, topics, marketplace (pages/Search.tsx:136-192). Facets pane, sort menu, result counts, code result snippets, star/follow/sponsor buttons, Copilot "AI resource" results (out of scope) | index.ts:7-17 (`registerDataRouterApp`), routes/search-route.ts:7 (`path: '/search'`), pages/Search.tsx, pages/Home.tsx, components/results/{Code,LegacyCode,Repositories,Issues,PullRequests,Discussions,Users,Commits,Packages,Wikis,Topics,MarketplaceListings,StarButton}.tsx, components/FacetsPane/*, SortMenu.tsx, SearchSubHeader.tsx | mainQuery for `/search?{q,type,…}` (routes/search-route.ts:7-11); `GET /search/blackbird_count?saved_searches=&q=` and `GET /search/count?q=&type=` (hooks/use-search-result-counts.ts:204-241); `POST /search/stats` (hooks/use-search-analytics.ts:124; legacy routes.rb:2041); star/follow via `reactFetch(actionPath, POST)` (components/results/StarButton.tsx:19, Users.tsx:170); sponsor buttons (Users.tsx:21); link `/search/advanced` (pages/Home.tsx:175). Legacy routes: /work/decoded/config/routes.rb:2025-2041 |
| blackbird-dialogs | search Feedback, Prefixes (qualifier help), Saved searches, Experiments dialogs (4 tsx) | FeedbackDialog.tsx, PrefixesDialog.tsx, SavedSearchesDialog.tsx, ExperimentsDialog.tsx | saved searches `/search/custom_scopes` (legacy routes.rb:2036-2039); feedback `POST /search/feedback` (routes.rb:2040) |
| blackbird-parser | code-search query grammar (PEG, `grammar.js`, blackbird.ts, glob.ts) | src/* | client only |
| blackbird-query-parsing | parse/format helpers over the parser (common.ts, parsing.ts) | — | client only |
| blackbird-experiments | staff experiment flags stored client-side (experiments.ts:6-13) | — | client only |
| blackbird-warm-caches | warms permission caches before searching | blackbird-warm-caches.ts:9 | `GET /search/warm_blackbird_caches` (:33; routes.rb:2034) |
| quick-search | header search overlay with typeahead suggestions (repos, owners, orgs, languages, saved searches, code-symbol suggestions, explore links), 25 ts/tsx | quick-search.tsx, quick-search-overlay.tsx, quick-search-input.tsx, suggestion-item.tsx, suggestions/use-quick-search-suggestions.ts | `/search/suggestions` (suggestions/queries/code-search-suggestions-query.tsx:43); `/search/custom_scopes` (saved-search-suggestions-query.tsx:13); `/_filter/users` (owner-suggestions-query.ts:9); repo/org/language providers (repo-suggestions-query.ts, org-suggestions-query.ts, language-suggestions-query.ts); full-page nav builds `/search?…` (use-quick-search-bar-events.ts:137-155). Loaded by global-navigation/bar/items/Search.tsx:17 |
| search-bar-events | event bus between header and quick-search (2 ts) | event-dispatch.ts, search-bar-events.ts | client only |
| jump-to-element | legacy header "jump to" suggestions | jump-to-element.ts:23, model.ts | suggestions from a server-provided URL via reactFetch (model.ts:117-129); scoped search URLs from `data-scoped-search-url` / `data-owner-scoped-search-url` (jump-to-element.ts:94,195) |
| query-builder-element | `<query-builder>` custom element (qualifier-aware input with provider API) used by the legacy header search | query-builder-element.ts:46, query-builder-api.ts | provider-defined. Consumer: /work/frontend/app/components/search/qbsearch-input-element.ts:13-20 |
| query-builder | React QueryBuilder input plus filter providers (17 ts/tsx) | QueryBuilder.tsx (form `action="/search"`, :157), providers/billing/* | billing filter URLs and GraphQL queries `billingEnterpriseUserFilterProviderQuery`, `organizationRepoFilterProviderQuery`, `userRepoFilterProviderQuery`, etc. (providers/billing/*.ts:20). Consumers: billing-app, memex |

Non-package legacy search code: /work/frontend/app/components/search/{qbsearch-input-element,custom-scopes-element,feature-preview-auto-enroll-element}.ts; providers/{blackbird,repos,owners,teams,projects,languages,saved,history,fixed,input,explore,copilot}.ts; suggestions/{languages,explore-pages}.ts; /work/frontend/app/assets/modules/gitvault/search/{advanced,nav,topics}.ts (advanced search form, `/search/advanced`); behaviors/site-search.ts.

Scoped searches that live in other areas (not counted here): the repo/global issues search bar (issues-react/components/search/SearchBar.tsx, issues area); `/pulls/search` (dashboard-surface, dashboard area); notifications filter (app notifications/v2/search-input-providers.ts).

## 3. web/src today
- None. No route (app/App.tsx:51-55), component or API method (api/client.ts:125-147) for search. CodeView has no in-file find either.

## 4. Missing
| feature | needs (UI) | backend endpoints | Rust status |
|---|---|---|---|
| Repository search (`/search?type=repositories`) | results page, sort (stars/forks/updated), qualifiers | `GET /search/repositories?q=&sort=&order=` | implemented in gitvault-api-search, not mounted (gitvault-api-search/src/lib.rs:67). In-memory index only (gitvault-search/src/lib.rs:3-4) |
| Issue / PR search (global and repo-scoped `repo:o/r is:issue`) | results page | `GET /search/issues?q=` | implemented, not mounted (lib.rs:69). Repo issue list alternative: `GET /repositories/{id}/issues` in gitvault-api-issues, not mounted (gitvault-api-issues/src/lib.rs:100) |
| User search | results page | `GET /search/users?q=` | implemented, not mounted (lib.rs:71) |
| Code search (blackbird) incl. result counts, snippets, symbol suggestions | results page, code snippets with highlights | `GET /search/code` (or legacy `/search`, `/search/blackbird_count`, `/search/suggestions`) | missing (no code index; lib.rs:12-13 and gitvault-search/src/lib.rs:4) |
| Commit search | results | `GET /search/commits` | missing (lib.rs:12-13) |
| Topic search / explore topics | results | `GET /search/topics` | missing |
| Label search | autocomplete | `GET /search/labels` | missing |
| Discussions, packages, wikis, marketplace search | results | — | missing (out of scope or depends on those areas) |
| Text-match highlights | snippet highlighting | `Accept: …text-match` | missing ("Not ported: … `text-match` highlights", lib.rs:10-11) |
| Header search box with typeahead (repos/owners/orgs) | QuickSearch port | `/search/repositories`, `/search/users` (or the viewer's repos `GET /user/repos`, orgs `GET /user/orgs`) | search not mounted (above); `GET /user/repos` missing as GET (only POST, gitvault-api/src/repos/mod.rs:82); `GET /user/orgs` missing |
| Jump-to by owner/repo name | — | `GET /repos/{o}/{r}` (rewrite → `/repositories/{id}`) | **served** (gitvault-api/src/repos/mod.rs:74; rewrite rules.rs:172,361). Useful now: lets web/src replace the "open by numeric id" Home form with owner/name lookup |
| Saved searches (custom scopes), search history | dialog | saved-search CRUD | missing (history can be client-side) |
| Search result star/follow buttons | buttons | `PUT/DELETE /user/starred/{o}/{r}`; follow `PUT /user/following/{login}` | starred implemented in gitvault-api-repo-admin, not mounted (gitvault-api-repo-admin/src/lib.rs:198); follow missing |
| Advanced search form | form that builds qualifiers | — | client-only |
| Query parsing / qualifier help | port blackbird-parser or a simpler parser | — | client-only |
| Search rate-limit family | — | separate `search` limit | not ported ("the platform applies one family to every route", lib.rs:10) |

## 5. Notes / reassignments
- Moved in from shell: `quick-search`, `jump-to-element` (header search and suggestions).
- Moved out: `search-results` → **enterprise-admin** (stafftools search: `/stafftools/search/search_results_async`, `/stafftools/search/search_audit_log_queries_async`, search-results/SearchResults.tsx:27-28); `search-dropdown` → **repo** (generic SelectPanel dropdown; its only consumer is git-ignore-dropdown/GitIgnoreDropdown.tsx); `code-nav` → **repo** (code-view symbol definitions/references via `/{owner}/{repo}/find-react-{type}?…`, paths/path.ts:856-870; consumed only by code-view; needs a symbol index, which is missing in Rust); `find-in-file-worker-job` → **repo** (client-side in-file find worker used by use-in-file-search-results).
- `query-builder` is shared with billing-app and memex (billing filter providers use GraphQL; Rust has no GraphQL endpoint). It is kept here because the header search is its main generic use.
- The search crate's backend trait `SearchApiBackend` (gitvault-api-search/src/lib.rs:39-61) renders hits through `render(...)`. Wiring it into gitvault-server needs an index that is kept up to date; only the in-memory adapter exists (crates/domain/gitvault-search/src/memory.rs).
