# Repository (overview, code, commits, branches, tags, releases, compare, insights, rules, settings) — frontend coverage

## 1. Summary

- Legacy: 79 packages in this area after reassignments (85 assigned, 6 moved out; see section 5). The large ones are `code-view` (182 .tsx files, not counting tests or stories), `commits` (104), `repos-rules` (101), `code-view-shared` (49), `repos-branches` (23), `branch-protections-read-only` (20) and `repos-overview` (18). All of them load Rails JSON-route payloads or call Rails-only internal endpoints. None of them use GraphQL: grepping for `graphql`, `fetchGraphQL` and `persistedQuery` in the main repo packages finds nothing.
- web/src covers this area only **partially**, and it is the only area where web/src has any real code. There is one read-only page, `/repo/:id/:tab?`, with 5 tabs: Code (tree and blob), Branches, Refs, Compare and Releases. It has 6 view files, 4 ported legacy components and 8 GET API calls. It cannot write anything, and it has no overview/README, blame, history, commit detail, tags page, insights, rules or settings.
- Backend: every endpoint web/src calls today is **served** by gitvault-api core. Most endpoints the missing pages need are **implemented but not mounted**: contents writes, archives and readme, repo-admin (keys, autolinks, topics, stars, forks, collaborators), webhooks, pages, protection and rulesets, notify subscription, checks and statuses, and commit comments. Some are **missing** from every crate: languages, tags list, contributors, stats, traffic, blame, symbols and code navigation, code search, release assets, branch rename, GET /user/repos, and the network graph.

## 2. Legacy packages

Paths are relative to `/work/frontend/packages/`. "Web routes" are jsonRoute paths: the data is the Rails JSON payload for that URL. None of these URLs are served by Rust.

### 2.1 Repo shell, overview and sidebar

| Package | What it renders | Main components | Data consumed |
|---|---|---|---|
| repo | Umbrella data-router app. Composes the code-view, commits, issues, pulls and agents routes under one `RepoLayout` (`repo/repo.ts:60-76`), gated by `repo-app-flags`. | pages/RepoLayout, RepoErrorBoundary | Route payloads of the sub-apps |
| repo-layout | Repo-level banners (2FA, weak password, stale session, content warning, abuse report…) | `src/banners/*` (7 tsx) | Payload |
| code-view-header | Repo title and header actions (watch, fork, star, sponsor), mobile details | RepoTitle, RepoHeaderActions, RepoMobileDetails, HeaderSponsorButton | Payload |
| repos-overview | Repo home page (`/:owner/:repo`): file list, README tabs, header banners | ReposOverview, OverviewContent, OverviewRepoFiles, header/*, popovers/BranchRenamePopover, RecentlyTouchedBranches | `overview-files` query (`repos-overview/components/OverviewRepoFiles.tsx:45-52`), POSTs from banners (ProtectBranchBanner, DeployBanner…) |
| code-view-sidebar | About sidebar: description, topics editor, releases, packages, sponsors, template info | SidebarAbout, TopicTagInput, SidebarReleases, SidebarPackages, SidebarSponsors | `/{o}/{r}/_sidebar`, `/_sidebar/citation`, `/{o}/{r}/settings/update_meta` (verifiedFetchJSON in code-view-sidebar / code-view) |
| code-view (overview/sidebar) | Languages, contributors, deployments, releases, used-by | `code-view/components/overview/sidebar/Sidebar{Languages,Contributors,Deployments,Releases,UsedBy,…}.tsx` | `sidebar-about-query.ts` |
| repo-star-button | Star/unstar, star lists | StarButton, StarListMenu, CreateListDialog | POST starPath/unstarPath (`hooks/use-star-mutation.ts:88`), list PUT/POST |
| repo-fork-button | Fork button and count | ForkButton | Payload links |
| repo-pin-button | Pin repo to org profile | PinButton | POST `{repoUrl}/pin_organization_repo` |
| repo-sponsor-button | Sponsor dialog | SponsorButton, SponsorDialog | Payload |
| repo-template-button | "Use this template" | TemplateButton | Payload |
| code-dropdown-button | Green "Code" menu: clone URLs, download ZIP, open with | CodeMenuButton | Payload (clone URLs, archive link) |
| get-repo-element, git-clone-help-element | Catalyst elements for the clone/get-repo tabs | `@controller('get-repo')`, `@controller('git-clone-help')` | none |
| current-repository, repo-app-flags | Context and feature flags | | |

### 2.2 Code view (tree, blob, blame, edit, finder, code navigation)

| Package | What it renders | Main components | Data consumed |
|---|---|---|---|
| code-view | Main code browser. Routes (`code-view/routes/*.ts`): `/:owner/:repo` (repo-route :16), `/tree/:branch/*` (:26), `/blob/:branch/*` (:11), `/blame/:branch/*` (:13), `/edit/:branch/*` (:9), `/new/:branch/*` (:9), `/delete/:branch/*` (:9), `/tree/delete/:branch/*` (:9) | pages/CodeView*Entrypoint; blob/BlobContent/Code/{CodeBlob, CodeLines (virtualized), Blame, SyntaxHighlightedLine, HighlightedLine*}; CSV/CSVBlob; Renderable/ImageBlob; CodeNav/{CodeNavInfoPanel, CodeNavSymbolTree, FindInFilePopover, ScrollMarks}; headers/{BlobTabButtons, RawMenuActionItems, BlameAgeLegend, TableOfContents}; directory/DirectoryReadmePreview; blob-edit/{BlobEditor, CodeMirror, WebCommitDialog, FileUpload, EditorPreview}; delete/DeleteViewContent | Queries: `latest-commit` (`queries/latest-commit-query.ts`), `tree-commit-info` (`queries/tree-commit-info-query.ts:20`), `branch-and-tag-count` (`routes/code-view-repo-route.ts:31`), `_file_tree` (verifiedFetchJSON), `deferred-metadata`, `deferred-ast`, `_styled`, `_layout` (`paths/path.ts:294-320`); code nav `/{o}/{r}/find-react-{type}?q=&row=&col=&ref=&blob_path=` (`paths/path.ts:856-891`) and `/search?q=repo:..&type=code` (`paths/path.ts:13`); save: POST FormData to payload `saveUrl` (`components/blob-edit/WebCommitDialog.tsx:288`), then poll `commitQuorumPollPath`; `/site/gitignore/{name}` |
| code-view-shared | Shared pieces: LatestCommit, ref selector button, file search (file finder), add-file dropdown, edit button, TOC panel, checks badge, spoofed-commit warning | LatestCommit, ReposHeaderRefSelector, files-search/FileResultsList, AddFileDropdownButton, ReposChecksStatusBadge | `treeListPath` (file finder list, `hooks/use-tree-list.ts:40`); branch update/discard POST (`hooks/use-branch-updater.ts:15-19`) |
| repos-file-tree-view | Side file tree (Primer TreeView, lazy-loaded, searchable, resizable) | ReposFileTreePane, ReposFileTreeView | `loaders/fetch-tree` (Rails tree payload) |
| repos-breadcrumb | Path breadcrumb with a copy-path button | Breadcrumb | none |
| ref-selector, ref-selector-element, ref-selector-partial, ref-utils | Branch/tag picker with search, create branch, create tag | RefSelector, CreateTagDialog, use-refs | `fetch(${refEndpoint}?type=branch\|tag)` (`ref-selector/search-index.ts:81`), POST create-branch (`create-branch.tsx:12`), POST check-tag-exists (`check-tag-exists.tsx:7`) |
| web-commit-dialog | Commit dialog for web edits (message, direct commit or new branch/PR, protection banner) | WebCommitDialog, CommitButton, BranchProtectionNotEnforcedBanner | Form submit by host (code-view wraps it) |
| create-branch-button, create-branch-button-ui, create-branch-dialog | Create branch (with fork picker) | CreateBranchButton, ForkPicker, NewBranchName | Rails branch create |
| hidden-unicode-banner | Bidi/hidden-char warning on blobs | | none |
| file-renderer-blob | Iframe renderer for rich blobs (notebooks, PDF, …) | | render service |
| syntax-highlighted-lines, highlight, code-mirror, code | Highlighted lines, highlight.js loader, CodeMirror wrapper, layout helpers | | none |
| blob-anchor, navigable-ref | `#L10-L20` anchors, keyboard ref navigation | | none |
| use-blame-age-color, use-code-view-options, use-file-tree-tooltip, use-in-file-search-results, use-latest-commit (`action: 'latest-commit'`), use-unified-file-select, code-view-types | Hooks and types | | |
| git-ignore-dropdown | .gitignore template picker on the new-file page | GitIgnoreDropdown | `/site/gitignore/...` |
| file-attachment, file-attachment-editor | Upload-files flow (used by code-view blob-edit/FileUpload) | FileAttachmentEditor | upload policy endpoints |
| signed-commit-badge, commit-attribution | Verified badge, co-author attribution | SignedCommitBadge, CommitAttribution | Payload |

### 2.3 Commits

| Package | What it renders | Main components | Data consumed |
|---|---|---|---|
| commits | History list and commit detail. Routes (`commits/routes/*.ts`): `/:owner/:repo/commits` (commits-route :9), `/commits/:ref/*` (commits-ref-route :9, file history), `/commit/:oid` (commit-route :9), `/commit/:oid/:path/*` (commit-path-route :9) | Commits/{CommitList, CommitGroup, CommitRow, ListHeader (author/date filters), Pagination, FileHistory}; Commit/{Diffs, Diff, DiffsHeader, FileTree, CommitRichDiff, comments/*}; AsyncChecksStatusBadge | Route payloads; commit comments POST/PUT (`hooks/use-commenting.ts:50-156`, LockConversationDialog); minimize/unminimize; tree preference PUT/POST |
| commit-selector | Commit picker list | CommitSelector | none |

### 2.4 Branches

| Package | What it renders | Main components | Data consumed |
|---|---|---|---|
| repos-branches | Branches page, routes (`repos-branches/repos-branches.ts:10-14`): `/:user_id/:repository/branches`, `/branches/yours`, `/active`, `/stale`, `/all` | Overview, List, BranchesTable, AheadBehindCount, BranchActionMenu, DeleteBranchDialog, RenameBranchDialog, SearchInput, StatusCheckRollup, PullRequestLabel, MergeQueueLabel, BranchProtectionShield, ProtectThisBranchBanner, BranchPagination | Payload; POST deferred metadata `{branches:[...]}` (`hooks/use-deferred-metadata.ts:39`); DELETE/restore `branchesPath/{name}`; rename check POST (`hooks/use-rename-ref-check.ts:40`), `renameRefPath`, `renameBranchEffectsPath` |

### 2.5 Tags and releases

No React package for a tags page or a releases page was found: `ls packages | grep -i 'release\|tag'` finds only issue label/type tokens. These pages are likely Rails ERB. Releases show up in React only as `SidebarReleases` (code-view and code-view-sidebar). Tag creation exists only in `ref-selector/CreateTagDialog.tsx`.

### 2.6 Compare

No dedicated compare package. Compare links are built with `comparePath` in code-view-shared and repos-branches. The compare page itself is likely Rails, using `diffs` and `diff-file-header` from the pulls area.

### 2.7 Insights

| Package | What it renders | Data consumed |
|---|---|---|
| repos-pulse | `/:owner/:repo/pulse` (`routes/pulse-route.ts:11`) | Payload |
| repos-traffic | `/:owner/:repo/graphs/traffic` (`routes/traffic-route.ts:7`) | `/{o}/{r}/graphs/traffic-data` |
| repos-contributors-chart | `/:owner/:repo/graphs/contributors` (`repos-contributors-chart.ts:11`) | Payload |
| repos-code-frequency | `/:owner/:repo/graphs/code-frequency` (`repos-code-frequency.ts:8`) | Payload |
| repos-commit-activity | `/:owner/:repo/graphs/commit-activity` (`routes/commit-activity-route.ts:7`) | `/{o}/{r}/graphs/commit-activity-data` |
| network-graph-element, network-graph-table-view | Network graph canvas, plus a table partial (`network-graph-table-view.ts:9`) | `data-network-graph-meta-url` / `-chunk-url` (`network-graph-element/components/network.ts:104`, `network-graph.ts:311`), `network/table` (fetchPoll) |
| insights-charts, insights-sidenav, insights-sidenav-partial | Chart primitives and the Insights side nav | none |

### 2.8 Rulesets and branch protection

| Package | What it renders | Data consumed |
|---|---|---|
| repos-rules | Ruleset list, editor, history and insights. Repo routes (`repos-rules/repos-rules.ts:11-23`): `/:owner/:repo/settings/rules`, `/rules/insights`, `/rules/:rulesetId`, `/history`, `/history/:historyId/compare/*`, `/:owner/:repo/rules[/:id]`. Also org, enterprise and stafftools variants (`:28-146`). | Payload; POST target-count `{ruleset_ids}` (`hooks/use-target-count.ts:81`); `${rulesetsUrl}validate_import` |
| rule-insights-dashboard | `/:owner/:repo/settings/rules/dashboard` (`routes/dashboard-route.ts:36`), plus org and stafftools variants | Payload (rule suites) |
| branch-protections-read-only | `/:owner/:repo/branch-protections[/:id]` (`routes/index-route.ts:8`, `show-route.ts:8`) | Payload |
| convert-to-ruleset-dialog, import-branch-protection-dialog, branch-protection-row-element, rule-config-list, ruleset-settings-state, repos-rules-types | Convert classic protection to a ruleset, import, row element, rule lists | Payload / `validate_import` |

### 2.9 Repo settings

No React app exists for repo settings General, Collaborators, Webhooks, Deploy keys, Autolinks or Pages. These are likely Rails ERB pages with a few Catalyst elements: `edit-hook-secret-element` (`@controller('edit-hook-secret')`), `deploy-key-policy-warning-element`, and `repos-async-validation` (name availability). The topics and description editor lives in code-view-sidebar (`TopicTagInput`, `SidebarAbout`, POST `settings/update_meta`). `settings-next` (settings area) has a generic `/:owner/:repo/settings/next/*` route (`settings-next/settings-next.ts:15`).

### 2.10 Repo lists and pickers

| Package | What it renders | Data consumed |
|---|---|---|
| repos-finder | `/repos` (the viewer's repositories), at `routes/repos-finder-page-route.ts:8` | Payload with `q` and page params (`hooks/use-list-results.ts`) |
| repos-list, repos-list-blankslate, repos-filter | Shared repo list rows and filter, also used by `org-repos-list` | none |
| repos-picker, repos-selector, repos-select-panel-wrapper | Generic repo pickers, used by settings and other areas | `repos-picker/paths.ts` |

### 2.11 Archives and downloads

There is no dedicated package. The "Download ZIP" link comes from the `code-dropdown-button` payload. Archive URLs are `/{o}/{r}/archive/...` (Rails).

## 3. web/src today

Router (`web/src/app/App.tsx:51-55`): `/signin`, `/repo/:id/:tab?`, `*`. The repo is opened by numeric id only (views/Home.tsx). URL scheme `#/repo/{id}/{tab}?ref=&path=&base=&head=` (`web/src/app/paths.ts`).

| File | What it does | API calls |
|---|---|---|
| views/RepoPage.tsx | Loads the repo (`:33` api.repo). Header shows owner/name, a visibility Label and the description, and sets document.title (`:64-90`). Tabs Code/Branches/Refs/Compare/Releases (`:14-20`). Unknown tabs fall back to Code (`:31`). No star/watch/fork counts, topics, About sidebar or languages. | GET /repositories/{id} |
| views/CodeView.tsx | Fetches branch and branches (`:28`), walks the tree path segment by segment with git/trees (`:30`, `:36`), and loads the blob (`:40`). Shows the file tree pane (`:48`), a native branch `<select>` (`:52`), a branches count link, a breadcrumb, a latest-commit row (`:60`), a directory listing sorted folders-first with a `..` row and submodule sha (`:90-116`), and a blob as plain `<pre>` with line count and size. Binary files show "Binary file not shown" (`:71-87`). | GET branches/{name}, GET branches?per_page=100, GET git/trees/{sha}, GET git/blobs/{sha} |
| views/BranchesView.tsx | Branch table: Default and Protected labels, short sha, ahead/behind bars for the first 20 branches via compare (`:14`, `:37`), and a Compare button (`:98`). | GET branches, GET compare/{base}...{head} (one call per branch) |
| views/RefsView.tsx | Flat table of all refs: name, type, sha (`:7`, `:22-28`) | GET git/matching-refs/ |
| views/CompareView.tsx | Base/head branch selects and a summary (status, ahead/behind, totals, +/-). Lists commits as CommitRows and files as `<details>` with DiffFileHeader and a raw patch colored by line prefix (`:11`, `:73-86`). | GET branches, GET compare |
| views/ReleasesView.tsx | Release cards: date, tag, target, Latest/Pre-release/Draft labels, body as plain `<pre>` (`:10`, `:40-58`) | GET releases?per_page=30 |
| components/BranchSelect.tsx | Native select that stands in for ReposHeaderRefSelector (branches only) | |
| components/common.tsx | useAsync/Async, ErrorBox, Sha, CommitRow (`:55-66`) | |
| legacy/repos-breadcrumb/Breadcrumb.tsx | Port of packages/repos-breadcrumb, without the copy-path button | |
| legacy/repos-file-tree-view/ReposFileTreePane.tsx | Simplified port: a nested list that lazy-loads with git/trees (`:43`). No search, overlay or resize. | GET git/trees/{sha} |
| legacy/repos-branches/AheadBehindCount.tsx (+ Layout/BranchesTable CSS modules) | Copied from repos-branches | |
| legacy/diff-file-header/DiffFileHeader.tsx, LinesChangedCounterLabel.tsx | Reduced port from the pulls-area package: path, rename arrow, status, +/- | |

API client (`web/src/api/client.ts:125-149`) is GET-only. It requests only page 1 of branches (100) and releases (30), and the UI never pages further.

### Feature gaps of the existing tabs compared with legacy

- **Code / tree / blob** (CodeView.tsx vs code-view):
  - Ref resolution goes through `api.branch(id, ref)` (`CodeView.tsx:28`), so a tag or a commit sha in `?ref=` gives a 404.
  - No syntax highlighting, line numbers, `#L` anchors or line selection (blob-anchor, HighlightedLineMenu).
  - No virtualization for large files. No Raw, Download or copy contents (RawMenuActionItems). No permalink (PermalinkShortcut).
  - No blame (`Blame.tsx`, `/blame/` route) and no history link.
  - Markdown and README are not rendered: the root shows no README (DirectoryReadmePreview, repos-overview). No CSV or image renderers (`CSVBlob`, `ImageBlob`) and no rich renderer (file-renderer-blob). No hidden-unicode banner.
  - No symbols pane or code navigation (CodeNav/*, `find-react-*`), no in-file search (FindInFilePopover), and no file finder (`t`, files-search/FileResultsList).
  - Directory rows have no per-entry last-commit message or date (`tree-commit-info`).
  - No edit, new file, upload, delete file or delete directory (blob-edit, WebCommitDialog, delete/*).
  - No Code dropdown (clone URLs, ZIP), no tag tab in the ref picker, and no create branch.
  - The tree pane has no search or resize.
  - The latest-commit row has no avatar, checks status or verified badge.
- **Branches** (BranchesView.tsx vs repos-branches): no Yours/Active/Stale/All tabs, no search, no pagination past 100, no "updated by" or age, no PR or merge-queue labels, no check rollup, no create/delete/restore/rename, no protect-this-branch banner. Ahead/behind uses N compare calls, where legacy uses one deferred-metadata POST.
- **Refs**: there is no legacy React counterpart. The legacy tags page is Rails and lists tags with date, commit, zip/tar.gz and release link. RefsView is a raw ref dump that does not separate tags.
- **Compare**: branches only (no tags or SHAs, no cross-fork). Raw patch only: no split/unified diff renderer, no syntax highlighting, no file tree. No "Create pull request".
- **Releases**: no pagination and no markdown rendering of the body. No assets or source-code archive links, no new/edit/delete, no release detail page or tag link, no reactions.

## 4. Missing

Status key: **served** = routed by gitvault-api core, reachable in gitvault-server today. **not mounted** = router function exists in crate X but gitvault-server never merges it (`crates/api/gitvault-api/src/app.rs:443-469`). **missing** = not found in any crate. Paths are internal (`/repositories/{id}/…`). Public `/repos/{owner}/{repo}/…` is rewritten to them (`crates/api/gitvault-api/src/rewrite/rules.rs:172`). Route file:line refer to a route listing generated during the review, relative to `crates/api/`.

### 4.1 Overview and sidebar

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Open repo by owner/name (Home asks for a numeric id) | Owner/name route | GET /repos/{o}/{r} → /repositories/{id} | **served** (rewrite rules.rs:172, repos/mod.rs:74) |
| README on the repo root and in directories | Markdown renderer, DirectoryReadmePreview | GET /repositories/{id}/readme[/{*dir}] | **not mounted**: gitvault-api-archives/src/lib.rs:195-197. Alternative: GET contents/{path}, **served** (gitvault-api/src/git_objects/mod.rs:90-92), but a markdown renderer is still needed (no `/markdown` route found) |
| License in the sidebar | SidebarAbout | GET /repositories/{id}/license | **not mounted**: gitvault-api-archives/src/lib.rs:199 |
| Topics (view and edit) | TopicTagInput | GET,PUT /repositories/{id}/topics | **not mounted**: gitvault-api-repo-admin/src/lib.rs:175 |
| Edit description and website | SidebarAbout dialog | PATCH /repositories/{id} | **served** (repos/mod.rs:74) |
| Languages bar | SidebarLanguages | GET /repositories/{id}/languages | **missing** (only `languages_url` appears, in gitvault-api/src/repos/body.rs) |
| Contributors list | SidebarContributors | GET /repositories/{id}/contributors | **missing** |
| Releases summary, latest | SidebarReleases | GET releases/latest | **served** (releases/mod.rs:309) |
| Deployments and environments | SidebarDeployments | GET /repositories/{id}/deployments | **not mounted**: gitvault-api-checks/src/lib.rs:134 |
| Star / unstar and count | StarButton | PUT,DELETE /user/starred/{o}/{r}; GET stargazers | **not mounted**: gitvault-api-repo-admin/src/lib.rs:193, :198 |
| Watch / unwatch | Subscription menu (notifications area) | GET,PUT,DELETE /repositories/{id}/subscription; GET subscribers | **not mounted**: gitvault-api-notify/src/lib.rs:101-108 |
| Fork | ForkButton | GET,POST /repositories/{id}/forks | **not mounted**: gitvault-api-repo-admin/src/lib.rs:205 |
| Use template | TemplateButton | POST /repos/{o}/{r}/generate | **missing** (no `generate` route found) |
| Clone URLs and Download ZIP | CodeMenuButton | `clone_url`/`ssh_url` in the repo body (served); zipball | zipball: **not mounted**, gitvault-api-archives/src/lib.rs:191-193 |
| Pin to org | PinButton | none | **missing** (legacy-web only) |

### 4.2 Code view: tree and blob

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Browse by tag or sha | Ref resolver; ref picker with Tags tab | GET commits/{ref} (resolves any ref), git/matching-refs/tags | **served** (git_objects/mod.rs:72, gitvault-api/src/lib.rs:162). This is a frontend-only fix. |
| Single-call path lookup (replaces the N tree calls) | n/a | GET contents/{path}?ref= | **served** (git_objects/mod.rs:90-92) |
| Per-entry last commit in directories | DirectoryContent rows | GET commits?path=&sha=&per_page=1 per entry. No bulk tree-commit-info endpoint exists. | **served**, with N calls (git_objects/handlers.rs:355-377 supports path, sha, author, since, until). Bulk version **missing**. |
| Syntax highlighting, line numbers, anchors, virtualization, CSV, image and markdown rendering | CodeLines, SyntaxHighlightedLine, CSVBlob, ImageBlob, MarkdownContent | Client-side (highlight.js), or a render endpoint | Client-side is possible. Server `/markdown` is **missing**. |
| Raw and download file | RawMenuActionItems | GET contents with `Accept: application/vnd.github.raw` (likely), or blob base64 | contents **served**. Raw media type not verified. |
| File finder (`t`) | files-search/FileResultsList | GET git/trees/{sha}?recursive=1 | **served** (git_objects/handlers.rs:258-260) |
| Blame | Blame.tsx, BlameAgeLegend | blame data (legacy: GraphQL or Rails) | **missing** (no blame route in any crate; no GraphQL endpoint) |
| Symbols and code navigation | CodeNav/* | `find-react-{definition,references}`, deferred-ast | **missing** |
| In-repo code search | | GET /search/code | **missing**: gitvault-api-search only has repositories, issues and users (gitvault-api-search/src/lib.rs:67-71) |
| Edit, new or delete a file (web commit) | BlobEditor (CodeMirror), WebCommitDialog, DeleteViewContent, FileUpload | PUT,DELETE /repositories/{id}/contents/{*path} | **not mounted**: gitvault-api-contents/src/lib.rs:70 |
| Multi-file commit, delete directory, upload several files | | POST git/blobs, git/trees, git/commits plus PATCH git/refs | blobs/trees/commits **not mounted** (gitvault-api-contents/src/lib.rs:72-76). git/refs PATCH **served** (gitvault-api/src/lib.rs:148). |
| Commit to a new branch or propose a change | WebCommitDialog | POST git/refs; POST pulls | git/refs **served** (lib.rs:143). pulls **not mounted** (gitvault-api-pulls). |
| Create branch | CreateBranchButton, ref-selector create-branch | POST /repositories/{id}/git/refs | **served** (gitvault-api/src/lib.rs:143) |
| Latest-commit checks and verified badge | ReposChecksStatusBadge, SignedCommitBadge | GET commits/{ref}/status, check-runs; `verification` in commit body | status/checks **not mounted** (gitvault-api-checks/src/lib.rs:120-155). Verification **served** (git_objects/serial.rs:106). |
| Write-time protection hints | BranchProtectionNotEnforcedBanner | GET /repositories/{id}/rules/branches/{*branch} | **not mounted**: gitvault-api-protection/src/lib.rs:325 |

### 4.3 Commits

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| History list (by ref, file history, author and date filters, pagination) | CommitList, CommitGroup, CommitRow, ListHeader, Pagination, FileHistory | GET /repositories/{id}/commits?sha=&path=&author=&since=&until=&page= | **served** (git_objects/mod.rs:88; params at handlers.rs:355-377) |
| Commit detail with diff | Commit page, Diffs, DiffsHeader, FileTree, diff renderer (pulls-area `diffs`) | GET /repositories/{id}/commits/{ref} (body includes files, likely: `FileBody` at git_objects/serial.rs:169, :209) | **served** (git_objects/mod.rs:72) |
| Commit comments | Commit/comments/* | GET,POST commits/{ref}/comments; /comments/{id}; reactions | **not mounted**: gitvault-api-commit-comments/src/lib.rs:140-171 |
| Checks on commit rows | AsyncChecksStatusBadge | statuses and check-suites | **not mounted**: gitvault-api-checks/src/lib.rs:120-132 |
| Branches and tags containing a commit | Commit header | (legacy Rails `branch_commits`) | **missing** |

### 4.4 Branches

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| List with pagination | BranchesTable, BranchPagination | GET branches?page= | **served** (branches/mod.rs:75). Frontend only fetches page 1. |
| Yours/Active/Stale filters, "updated by", search | Overview/List tabs, SearchInput, UpdatedBy | Needs commit dates per branch: GET branches/{name} (commit) or commits | **served** but N calls. Filter and search are client-side. A bulk "branch metadata" endpoint is **missing**. |
| Delete or restore branch | DeleteBranchDialog, BranchActionMenu | DELETE /repositories/{id}/git/refs/heads/{b}; POST git/refs | **served** (gitvault-api/src/lib.rs:143-148) |
| Rename branch | RenameBranchDialog | POST /repositories/{id}/branches/{b}/rename | **missing**. Core `branches/{*name}` is GET-only (branches/mod.rs:77), and the renamed-branch redirect "is not ported" (branches/mod.rs:198). |
| Protected shield and branch protection settings | BranchProtectionShield, ProtectThisBranchBanner | GET,PUT,DELETE branches/{b}/protection[/…] | `protected` flag **served**. Protection endpoints **not mounted**: gitvault-api-protection/src/handlers.rs:70-80 via `branch_routes` (lib.rs:343). Core returns 404 for those suffixes (gitvault-api/src/branches/mod.rs:187-190). |
| PR and merge-queue labels, check rollup | PullRequestLabel, StatusCheckRollup | GET pulls?head=; status | **not mounted** (gitvault-api-pulls, gitvault-api-checks/src/lib.rs:122) |
| Ahead/behind in one request | AheadBehindCount | compare per branch | **served** (branches/mod.rs:79). No bulk endpoint. |

### 4.5 Tags and refs

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Tags page (name, date, commit, zip/tar.gz, release link) | Tags list (new, the legacy page is ERB) | GET /repositories/{id}/tags | **missing**. Workaround: GET git/matching-refs/tags (**served**, lib.rs:162) plus git/tags/{id} for annotated tags (**served**, git_objects/mod.rs:86) |
| Create tag | CreateTagDialog | POST git/tags; POST git/refs | git/tags POST **not mounted** (gitvault-api-contents/src/lib.rs:78). git/refs **served**. |
| Delete tag | | DELETE git/refs/tags/{t} | **served** (lib.rs:148) |
| Tag protection and rulesets | repos-rules (tag target) | rulesets | **not mounted** (4.9) |

### 4.6 Releases

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Pagination, markdown body | Release list, markdown renderer | GET releases?page= | **served** (releases/mod.rs:304). Server markdown rendering **missing**. |
| Release detail and by-tag link | Release page | GET releases/{id}, releases/tags/{tag} | **served** (releases/mod.rs:311-313) |
| New, edit and delete release | Release form (tag picker, target, notes, draft/prerelease) | POST releases; PATCH,DELETE releases/{id} | **served** (releases/mod.rs:304, :313) |
| Generate release notes | | POST releases/generate-notes | **missing** |
| Assets: list, upload, download | Asset list, uploader | releases/{id}/assets, releases/assets/{id} | **missing** (releases/mod.rs:40: "without assets") |
| Source code archives | Links | tarball/zipball/{ref} | **not mounted**: gitvault-api-archives/src/lib.rs:187-193 |

### 4.7 Compare

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Tag/sha refs, cross-fork `owner:branch` | Ref pickers with tags and forks | GET compare/{base}...{head} | **served** (branches/mod.rs:79). Cross-fork support not verified. |
| Rendered split/unified diff | diffs, diff-lines, diff-file-tree (pulls area) | `patch` from compare | **served** |
| "Create pull request" | pull-request-composer (pulls area) | POST /repositories/{id}/pulls | **not mounted** (gitvault-api-pulls) |

### 4.8 Insights

| Page | Components needed | Backend | Status |
|---|---|---|---|
| Pulse | repos-pulse | events plus issues/pulls counts | GET /repositories/{id}/events **not mounted** (gitvault-api-activity/src/lib.rs:95). Pulse summary **missing**. |
| Contributors graph | repos-contributors-chart, insights-charts | GET stats/contributors | **missing** |
| Code frequency | repos-code-frequency | GET stats/code_frequency | **missing** |
| Commit activity | repos-commit-activity | GET stats/commit_activity, stats/participation, stats/punch_card | **missing** |
| Traffic | repos-traffic | GET traffic/views, clones, popular/paths, popular/referrers | **missing** |
| Network graph and forks list | network-graph-element, network-graph-table-view | network meta/chunk (legacy Rails); forks list | Network data **missing**. Forks list **not mounted** (gitvault-api-repo-admin/src/lib.rs:205). `/networks/{owner}/{repo}/events` **not mounted** (gitvault-api-activity/src/lib.rs:99). |
| Insights side nav | insights-sidenav | none | frontend only |

### 4.9 Rulesets and branch protection

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| Ruleset list, create, edit, delete | repos-rules (RulesetList, RulesetPage, rule-config-list, bypass-actors from the security area) | GET,POST /repositories/{id}/rulesets; GET,PUT,DELETE rulesets/{id} | **not mounted**: gitvault-api-protection/src/lib.rs:314, :320 |
| Rule insights / rule suites | rule-insights-dashboard | GET rulesets/rule-suites[/{id}] | **not mounted**: gitvault-api-protection/src/lib.rs:316-318 |
| Rules applying to a branch | repos-rules BranchSelector | GET rules/branches/{*branch} | **not mounted**: gitvault-api-protection/src/lib.rs:325 |
| Ruleset history and compare | HistorySummaryPage | ruleset history | **missing** (no history route found) |
| Classic branch protection (read-only view, edit, convert to ruleset, import) | branch-protections-read-only, convert-to-ruleset-dialog, import-branch-protection-dialog | branches/{b}/protection/* | **not mounted**: gitvault-api-protection/src/handlers.rs:70-80 (lib.rs:343). Convert and import endpoints **missing**. |
| Target counts, validate import | repos-rules hooks | legacy-only helpers | **missing** |

### 4.10 Repository settings

| Page | Components needed | Backend | Status |
|---|---|---|---|
| General (rename, description, visibility, features, default branch, archive) | Settings form (new; legacy is ERB) | PATCH /repositories/{id} | **served** (repos/mod.rs:74) |
| Name availability check | repos-async-validation | (legacy Rails check) | **missing** |
| Delete repository | Danger zone | DELETE /repositories/{id} | **served** (repos/mod.rs:74) |
| Transfer | Danger zone | POST /repositories/{id}/transfer | **not mounted**: gitvault-api-repo-admin/src/lib.rs:207 |
| Collaborators and invitations | Access page | GET collaborators (list); GET collaborators/{user}[/permission]; PUT collaborators/{username}; GET,PATCH,DELETE invitations | List **missing**. Check and permission **not mounted** (gitvault-api-accounts/src/lib.rs:140-145). Add and invitations **not mounted** (gitvault-api-repo-admin/src/lib.rs:177-184). DELETE collaborator **missing**. Teams with repo access: accounts teams routes **not mounted** (gitvault-api-accounts/src/lib.rs:126-136). |
| Webhooks (list, create, edit, secret, deliveries, redeliver, ping) | Hooks pages, edit-hook-secret-element | /repositories/{id}/hooks… | **not mounted**: gitvault-api-webhooks/src/lib.rs:180-206 |
| Deploy keys | Keys page, deploy-key-policy-warning-element | GET,POST keys; GET,DELETE keys/{id} | **not mounted**: gitvault-api-repo-admin/src/lib.rs:167-169 |
| Autolinks | Autolinks page | GET,POST autolinks; GET,DELETE autolinks/{id} | **not mounted**: gitvault-api-repo-admin/src/lib.rs:171-173 |
| Topics | (sidebar) | topics | **not mounted** (4.1) |
| Pages | Pages settings (source, builds, health, deployments) | /repositories/{id}/pages… | **not mounted**: gitvault-api-pages/src/lib.rs:85-105 |
| Rules | see 4.9 | | **not mounted** |
| Environments, secrets, runners | (actions area) | | see actions doc |

### 4.11 Repo lists and archives

| Feature | Components needed | Backend | Status |
|---|---|---|---|
| "Your repositories" (`/repos`) | repos-finder, repos-list, repos-filter | GET /user/repos | **missing**: only POST /user/repos is routed (repos/mod.rs:82). GET /user/{user_id}/repos is **served** (repos/mod.rs:84) and can stand in for public repos. |
| Search repositories | repos-filter | GET /search/repositories | **not mounted**: gitvault-api-search/src/lib.rs:67 |
| Starred repos | | GET /user/starred, /user/{id}/starred | **not mounted**: gitvault-api-repo-admin/src/lib.rs:195, :203 |
| Archive download (tar/zip at a ref) | Code dropdown, tags and releases links | tarball, zipball, legacy.tar.gz/legacy.zip | **not mounted**: gitvault-api-archives/src/lib.rs:187-193, :206-207 |
| Create repository | New repo form (shell/global-create) | POST /user/repos, POST /organizations/{id}/repos | **served** (repos/mod.rs:82, :86) |

## 5. Notes and reassignments

- Moved out of this area (6):
  - `stats`, `stats-metadata`, `history` go to **other**. They are telemetry and router-history helpers, not repo UI.
  - `instrument-files-element` goes to **pulls**. It tracks Ctrl+F on the "Files changed" tab.
  - `code-referencing` goes to **out-of-scope**. It is the Copilot code-referencing page at `/gitvault-copilot/code_referencing`.
  - `download-cards` goes to **dashboard**. It is used by nux-dashboard-refresh.
- Kept here but cross-cutting: `repos-picker`, `repos-selector` and `repos-select-panel-wrapper` are generic pickers used by actions and org settings. `org-repos-list` stays in **org**, though it reuses `repos-list`. `settings-next` (settings area) also serves `/:owner/:repo/settings/next/*`.
- Borrowed from **pulls**: web/src ports a reduced `diff-file-header` (`web/src/legacy/diff-file-header/`). A real commit or compare diff view would also need pulls-area `diffs`, `diff-lines` and `diff-file-tree`.
- The tags page, releases pages, compare page and repo settings pages have no React package. They are likely Rails ERB, so the new frontend must design them from scratch against the REST endpoints above.
- Likely route conflict: gitvault-api-accounts registers `GET /repositories/{id}/collaborators/{user}` (accounts lib.rs:140) and gitvault-api-repo-admin registers `PUT /repositories/{id}/collaborators/{username}` (repo-admin lib.rs:184). The parameter names differ, so merging both crates into one axum Router would likely panic at startup. The same risk applies to gitvault-api-protection `branch_routes` (`/branches/{*rest}`, lib.rs:343) next to core `/branches/{*name}` (branches/mod.rs:77). Core already 404s protection suffixes and expects a dispatcher, which is probably why `branch_routes` is documented as standalone-only.
- Possible quick wins that need no backend work (all endpoints **served**):
  - Browse by tag or sha.
  - Commits history tab and commit detail page.
  - Recursive-tree file finder.
  - Contents-based path lookup.
  - Branch and release pagination.
  - Create, delete and restore branch and delete tag via git/refs.
  - Release create, edit and delete.
  - Repo general settings (PATCH) and delete.
  - Open repo by owner/name via the `/repos/{o}/{r}` rewrite.
  - The client is GET-only today (`web/src/api/client.ts:100-123`), so write methods must be added first.
- `web/src/main.js` is the old vanilla app and is not loaded. web/FEATURES.md and web/LEGACY_MAP.md were not used as evidence.
