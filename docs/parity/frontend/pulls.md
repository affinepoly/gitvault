# Pull requests — frontend coverage

## 1. Summary
- Legacy: 19 packages (about 555 non-test `.tsx` files, about 950 TS/TSX files in all). Most of this is `pull-requests` (312 tsx), `mergebox` (112) and `diff-lines` (60). Legacy uses no Relay GraphQL in this area. Every package talks to Rails JSON endpoints: jsonRoutes plus a `page_data/<name>` RPC family.
- web/src coverage is **none** for pull requests: there is no PR route, no PR component and no PR API call. The one partial reuse is a reduced `DiffFileHeader` port. The compare view uses it with a raw patch renderer (no diff-lines grid).
- Rust backend: the REST pulls, reviews, review comments, statuses and check runs are **implemented in crates but not mounted** in gitvault-server (see brief: app.rs:458-469 merges core modules only). Only compare and commits are served. The legacy `page_data/*` JSON RPC and the web URLs (`/:owner/:repo/pull/:n/...`) do not exist in Rust. The REST API also lacks several things the UI needs: resolve thread, auto-merge, merge queue, draft toggle, diff and patch media types, and diff-view preferences.

## 2. Legacy packages

| Package | Path | Renders | Main components | Data / API consumed |
|---|---|---|---|---|
| pull-requests | packages/pull-requests (312 tsx) | Data-router app (`pull-requests.ts:10` registerDataRouterApp). Contains the repo PR list ("dashboard") and the PR page with tabs Conversation/Overview, Commits, Checks, Files changed/Changes, plus Findings (future). | routes/RepoPullsDashboardLayout, RepoPullsDashboardContent, RepoPullsDashboardHeader, Layout, Conversations, Overview, Commits, Checks, FilesChanged, FindingsRoute. components/{header-tabs, overview (Assignees, Description, DescriptionEditor, Deployments, Development, ChangeSummary, CommentsSection…), comments, conversation, progressive-diff, file-tree, diff-filtering, review-menu, toolbar, banners} | **Web routes (jsonRoute)**: `/:owner/:repo/pulls` (+ `/created_by/:creator`, `/assigned/:assignee`, `/mentioned/:mentioned`, `/review-requested/:review_requested`, `/:login`), see routes/repo-pulls-dashboard-content-route.ts:21-107. List params are `q` (search query, default `is:pr` style), `page` and `milestone` (:95-103). `/:owner/:repo/pull/:pr_number` (layout-route.ts:11, conversations-route.ts:11), `/overview` (overview-route.ts:15), `/commits[/:range]` (commits-route.ts:9,20), `/checks` (checks-route.ts:7), `/files[/:range]` and `/changes[/:range]` (files-changed-routes.ts:8-35), `/findings` and `/walkthrough` (route-paths.ts:9-10). **page_data RPC**: `{prBase}/page_data/<name>` (pull-request-page-data-tooling/hooks/use-page-data-url.ts). Reads: header, description, timeline, conversation_comments, issue_comments, review_summary_comments, threads, thread_previews, thread_preview_positioning, diff_entries, diff_entry_lines, rich_diff, diffstat, file_tree, base_comparison_info, annotations, status_checks, merge_box, merge_request_status, merge_instructions, pending_review, review_requests, reviewers, suggested_reviewers, codeowners, assignees, labels, participants, development, tab_counts, user_diff_view_settings, code_button, catch_up, stacks, preview_stack, change_groups (payloads/page-data.ts:2-46). Mutations: submit_review (PUT, mutations/use-submit-review-mutation.ts:36), abandon_review, create_review_comment, update_review_comment, create_timeline_comment, resolve_thread/unresolve_thread, apply_suggestions/apply_review_suggestions (suggested changes), add/remove_comment_reaction, hide/unhide_comment, modify_assignees/labels/reviewers, re_request_review_from_user, change_base, update_title, update_description, update_pull_request_branch, update_whitespace_preference, convert_to_draft, mark_ready_for_review, close/reopen_pull_request (payloads/page-data.ts:49-96). **Direct fetches**: toggleGenericFeaturePath, pullRequestDockedPanelWidthSettingPath, orgBlockedUsersPath, dismissUserNoticePath (verifiedFetch). Live updates come through alive channels (hooks/use-*-live-updates.ts). |
| pull-request-page-data-tooling | packages/pull-request-page-data-tooling (1 tsx) | Context and URL builder for page_data | PageDataContextProvider | Defines the `PageData` names above (payloads/page-data.ts:98) |
| mergebox | packages/mergebox (112 tsx) | Merge box: mergeability, required checks, reviews, merge, squash and rebase, auto-merge, merge queue, branch update, delete/restore head ref | MergeBox, MergeBoxPanelContent, ConfirmMerge, MergeStatusButton, MergeabilityIcon, MergeabilitySidesheet, ClosedOrMergedStateMergeBox, components/sections/* (checks, CIFindings…) | page_data: merge_box, merge_request_status, merge_instructions, status_checks, stack_mergeability, stack_rebase_status, ci_findings. Mutations: merge, enable/disable_auto_merge, dequeue_pull_request, enqueue_stack, update_pull_request_branch, delete_head_ref, restore_head_ref, dismiss_review, re_request_review_from_user, close/reopen, convert_to_draft, mark_ready_for_review, run_action_required_workflows, update_merge_box_user_preference, agent_merge* (grep `PageData\.` in mergebox) |
| mergebox-partial | packages/mergebox-partial (1) | React partial `mergebox-partial` for the classic (Rails) PR page | MergeBoxPartial | Props from Rails, plus the mergebox data above |
| pull-request-composer | packages/pull-request-composer (10) | Partial `pull-request-composer` (pull-request-composer.ts:5): the PR create form on compare | PullRequestComposer, ComposerTabs, ComposerCommitsTable, ComposerBranchName, Composer{Reviewer,Assignee,Label}Picker, MergeabilityCheckButton, CreatePullRequestButton | Form POST `/{owner}/{repo}/pull/create` (PullRequestComposer.tsx:67,125). GET `/{o}/{r}/branches/pre_mergeable/{base}...{head}` (MergeabilityCheckButton.tsx:59, paths/path.ts:648). GET `/{o}/{r}/compare/commit-list?range=base...head&page=` (ComposerCommitsTable.tsx:111, paths/path.ts:654) |
| pull-requests-processing-indicator | packages/pull-requests-processing-indicator (1) | Partial showing "processing" state after a push | PullRequestsProcessingIndicator | GET processingIndicatorUrl prop (PullRequestsProcessingIndicator.tsx:47; pullRequestProcessingIndicatorPath) |
| commit-checks-status | packages/commit-checks-status (7) | Checks badge and dialog for a commit (used in PR commits and elsewhere) | ChecksStatusBadge, LiveChecksStatusBadge, CheckStatusDialog, CheckRunItem, PendingWorkflowApprovalBanner | GET `/{o}/{r}/commit/{oid}/status-details` (hooks/use-commit-checks-status-details.ts:26, paths/path.ts:463). POST `/{nwo}/pull/{n}/run_workflows` (hooks/use-approve-workflows.ts:27) |
| diffs | packages/diffs (12) | Diff primitives: unified diff table, find-in-diff worker | UnifiedDiffTable, UnifiedDiffLines, DiffLinePart, DiffText, DiffSquares, DiffPlaceholder | None (pure) |
| diff-lines | packages/diff-lines (60) | Diff grid used by PR Files changed: split and unified view, hunk expansion, inline review threads, suggested changes, annotations, rich and submodule diffs | Diff, DiffLines, ExpandableHunkHeaderDiffLine, HiddenDiffPatch, RichDiff, SubmoduleDiff, conversations/* (StartConversation, AddCommentEditor, ReviewThreadComment, Annotation, AutomatedReview…), grid-cells/* | IncludeFragment dependencyDiffPath (RichDiff.tsx:78). page_data status_checks and run_action_required_workflows (conversations/AutomatedReview/use-workflow-approval.ts:79,91). The rest comes in through the pull-requests page_data |
| diff-file-tree | packages/diff-file-tree (5) | File tree sidebar for diffs | DiffFileTree, PullRequestDiffFileTree, FileFilter, FileStatusIcon | None (props) |
| diff-view-settings | packages/diff-view-settings (5) | Split/unified, comments, and line-spacing toggles | DiffViewSettings, DiffViewPreferenceToggle, DiffCommentsPreferenceToggle, DiffLinePresentationToggles, DiffCompactLinesPopover | PUT `/users/diffview` (hooks/mutations/use-update-user-diff-view-preference-mutation.ts:18,40) |
| diff-file-header | packages/diff-file-header (2 tsx; DiffFileHeader.tsx is 416 lines) | Per-file header: path, rename, lines-changed counter, actions | DiffFileHeader, LinesChangedCounterLabel | None (props) |
| diff-file-filter-element | packages/diff-file-filter-element (catalyst `diff-file-filter`) | Classic (non-React) files-changed file-type filter | — | DOM |
| diff-layout-element | packages/diff-layout-element (catalyst `diff-layout`) | Classic diff sidebar layout | — | DOM |
| diff-file-helpers | packages/diff-file-helpers (ts only) | Helpers for the classic diff | — | — |
| review-thread-collapsible-element | packages/review-thread-collapsible-element (catalyst) | Classic review thread collapse | — | DOM |
| use-review-thread-collapse-state | packages/use-review-thread-collapse-state (ts) | Hook | — | local storage |
| pull-request-sidebar-nudge | packages/pull-request-sidebar-nudge (partial) | Sidebar nudge | — | props |
| pull-request-ccr-adoption-nudge | packages/pull-request-ccr-adoption-nudge (partial) | Nudge to adopt Copilot code review (borderline out of scope) | — | props |

## 3. web/src today
- Routes: none for PRs (app/App.tsx:51-55 has only `/signin`, `/repo/:id/:tab?`, `*`). RepoPage tabs are Code/Branches/Refs/Compare/Releases, with no Pull requests tab (views/RepoPage.tsx:14-20).
- API: none. web/src/api/client.ts has no pulls, reviews, comments, statuses or check methods, and is GET only.
- Partial reuse: `web/src/legacy/diff-file-header/DiffFileHeader.tsx` (31 lines, `DiffFileHeader({file})` at :16) and `LinesChangedCounterLabel.tsx` (20 lines). These are reduced ports of packages/diff-file-header (416 lines), with no actions menu, tooltips or viewed checkbox. They are used only by views/CompareView.tsx:7,75, which then prints `f.patch` line by line as raw text (CompareView.tsx:76-80) rather than through the diffs/diff-lines grid. The data is GET `/compare/{base}...{head}` (client.ts:144), which is served (branches/mod.rs:79).

## 4. Missing
Rust status legend: **served** = gitvault-api core, mounted. **crate X, not mounted** = router exists in crates/api/X but gitvault-server does not merge it. **missing** = no route anywhere. Public `/repos/{o}/{r}/...` paths reach these routes through rewrite rules.rs:172/:361.

### 4.1 PR list (`/:owner/:repo/pulls`)
- Components: list page with an open/closed toggle, filter bar (author, label, assignee, review requested, milestone), rows (title, labels, checks badge, review state, comment count), pagination, bulk actions. Adds a RepoPage "Pull requests" tab.
- Endpoints:
  - GET /repositories/{id}/pulls?state&head&base&sort is in **gitvault-api-pulls, not mounted** (lib.rs:169; list handler handlers.rs:229).
  - Search qualifiers (author:, review-requested:, label:) need GET /search/issues with `is:pr`, which is in **gitvault-api-search, not mounted** (lib.rs:69).
  - Labels and assignees pickers use GET /repositories/{id}/labels and GET /repositories/{id}/assignees, both in **gitvault-api-issues, not mounted** (lib.rs:107, :103).
  - Bulk update is **missing** (legacy used a Rails endpoint).

### 4.2 PR page header and Conversation/Overview
- Components: header (title edit, state badge, base←head, tab counts), description (markdown viewer and editor), timeline (comments, reviews, commits, events), comment composer, sidebar (reviewers, assignees, labels, projects, milestone, development, participants), reactions, hide comment.
- Endpoints:
  - GET/PATCH /repositories/{id}/pulls/{number} covers title, body, state (close/reopen) and base; **gitvault-api-pulls, not mounted** (lib.rs:171; update handlers.rs:463, which handles `state` :497, `base`, `maintainer_can_modify` :478).
  - Draft toggle (convert to draft, ready for review) is **missing**. It is GraphQL-only upstream. PATCH does not handle `draft`; it is accepted only on create (handlers.rs:330).
  - Timeline: GET /repositories/{id}/issues/{n}/timeline is in **gitvault-api-timeline, not mounted** (lib.rs:213).
  - Issue comments GET/POST /issues/{n}/comments, plus PATCH/DELETE comments and reactions, are in **gitvault-api-timeline, not mounted** (lib.rs:172-203).
  - Requested reviewers GET/POST/DELETE /pulls/{n}/requested_reviewers are in **gitvault-api-pulls, not mounted** (lib.rs:208).
  - Assignees and labels on the PR's issue (`{issue}/assignees`, `{issue}/labels`) are in **gitvault-api-issues, not mounted** (lib.rs:105, :112).
  - Hide/minimize comment and suggested reviewers (codeowners) are **missing**.
  - Live updates (alive websockets) are **missing**.
  - Markdown rendering: no markdown render endpoint is visible in this area's crates (likely missing; check the issues area doc).

### 4.3 Commits tab
- Components: commit list grouped by date, with a checks badge per commit (commit-checks-status) and a commit range picker.
- Endpoints:
  - GET /pulls/{n}/commits is in **gitvault-api-pulls, not mounted** (lib.rs:183; handlers.rs:942).
  - Per-commit combined status GET /repositories/{id}/status/{ref} is in **gitvault-api-checks, not mounted** (lib.rs:122).
  - GET /statuses/{ref} is in the same crate, also not mounted (lib.rs:120).
  - Check runs for a ref (`/commits/{ref}/check-runs`) exist only as `commit_suffix` / `commit_routes` in **gitvault-api-checks, not mounted**. The path also collides with the served core GET /commits/{*ref} (git_objects/mod.rs:72), so mounting it means dispatching inside the core handler (checks lib.rs:9-14, :153-156). rules.rs:306-313 already rewrites `commits/{ref}/check-runs|check-suites`.
  - The commit range view could use served GET /compare/{base}...{head} (**served**, branches/mod.rs:79).

### 4.4 Checks tab
- Components: check suite list, check run detail (output summary, annotations), re-run button, workflow approval banner.
- Endpoints:
  - GET/PATCH /check-runs/{run_id}, POST /check-runs, GET /check-suites/{id}, and GET /check-suites/{id}/check-runs are in **gitvault-api-checks, not mounted** (lib.rs:124-132).
  - There is no list of check suites for a ref (only via the commit_suffix splat, as above).
  - Check-run annotations (`/check-runs/{id}/annotations`) and check-suite rerequest are **missing**.
  - Approving workflow runs for a fork PR (POST /actions/runs/{id}/approve) is in **gitvault-api-actions, not mounted** (lib.rs:112). The legacy `/pull/{n}/run_workflows` web endpoint is missing.

### 4.5 Files changed / diff view
- Components: port of diffs and diff-lines (split and unified grid, hunk expansion, syntax highlighting), diff-file-tree (file tree and filter), diff-view-settings (split/unified, whitespace), a full DiffFileHeader (extend the existing web/src port), viewed-file checkbox, rich diff (images and dependencies), large-diff progressive loading.
- Endpoints:
  - GET /pulls/{n}/files returns per-file `patch`; **gitvault-api-pulls, not mounted** (lib.rs:185; handlers.rs:988, patch at :1026). The diff is capped at MAX_FILES (handlers.rs:98).
  - The `application/vnd.*.diff/patch` media types are **missing**. They are explicitly not served (handlers.rs:442-443).
  - Hunk context expansion would need GET /contents/{path}?ref= or git/blobs, both **served** (git_objects/mod.rs:84, :90-92).
  - Per-user diff view preferences (legacy PUT `/users/diffview`) and "viewed" file state are **missing**. These could be client-side only.

### 4.6 Review threads, inline comments, suggested changes, review submit
- Components: start thread on a line or range, reply, edit, delete, reactions, resolve/unresolve, outdated threads, pending review (batch), review submit dialog (comment, approve, request changes), dismiss review, suggestion block plus "commit suggestion" or "add to batch".
- Endpoints:
  - Review comments are in **gitvault-api-review-comments, not mounted**:
    - GET/POST /pulls/{n}/comments (lib.rs:95)
    - POST /pulls/{n}/comments/{id}/replies (lib.rs:97)
    - GET /pulls/comments (lib.rs:76)
    - GET/PATCH/DELETE /pulls/comments/{id} (lib.rs:79)
    - reactions (lib.rs:85, :90)
  - Reviews are in **gitvault-api-pulls, not mounted**:
    - GET/POST /pulls/{n}/reviews (lib.rs:187)
    - GET/PUT/DELETE /reviews/{id} (lib.rs:192)
    - POST /reviews/{id}/events, i.e. submit (lib.rs:197)
    - PUT /reviews/{id}/dismissals (lib.rs:202)
  - Limitation: inline `comments` and `threads` in create-review are refused ("not supported", reviews.rs:172-196). A pending review that holds inline comments therefore cannot be built through the reviews endpoint today.
  - Resolve/unresolve thread is **missing**. It is GraphQL-only in legacy, with no REST to port (review-comments lib.rs:12-13), and Rust has no GraphQL endpoint.
  - Apply suggested changes is **missing** as a dedicated endpoint. It could be composed with PUT /contents (not in this area; contents crate, status per repo doc), but the batch commit is not served.

### 4.7 Merge box
- Components: mergeability summary, required reviews and checks sections, merge method select (merge, squash, rebase), commit message editor, update branch, delete/restore head branch, auto-merge, merge queue.
- Endpoints:
  - Mergeability comes from GET /pulls/{n} (`mergeable`, `rebaseable`, serial in handlers.rs:165-173); **gitvault-api-pulls, not mounted**.
  - PUT /pulls/{n}/merge with `merge_method` merge/squash/rebase (lib.rs:176, handlers.rs:680/:696) and GET (check merged) are in **gitvault-api-pulls, not mounted**.
  - PUT /pulls/{n}/update-branch is in **gitvault-api-pulls, not mounted** (lib.rs:181).
  - Delete head ref: DELETE /git/refs/{*name} is **served** (gitvault-api lib.rs:143-171).
  - Restore head ref: POST /git/refs is **served**.
  - Required checks need combined status and check runs (see 4.3, not mounted).
  - Branch protection rules are in gitvault-api-protection (see the repo/settings doc).
  - Auto-merge, merge queue (enqueue/dequeue) and merge instructions are **missing**.

### 4.8 PR create (composer on compare)
- Components: extend the existing CompareView (web/src/views/CompareView.tsx) with a "Create pull request" form: title, body, reviewers, assignees, labels, draft, mergeability check, commits table.
- Endpoints:
  - POST /repositories/{id}/pulls (title, head, base, body, draft) is in **gitvault-api-pulls, not mounted** (lib.rs:169; create handlers.rs:311, draft :330).
  - Commits and files come from GET /compare/{base}...{head}, which is **served** (branches/mod.rs:79).
  - A mergeability pre-check (legacy `/branches/pre_mergeable/...`) is **missing**.
  - Reviewers, labels and assignees after create use the endpoints in 4.2 (not mounted).

### 4.9 Cross-cutting
- web/src/api/client.ts needs POST, PATCH, PUT and DELETE support. It is currently GET only (see brief).
- None of the endpoints above can be used from the browser until gitvault-server merges gitvault-api-pulls, gitvault-api-review-comments, gitvault-api-checks (plus commit_suffix dispatch), gitvault-api-timeline, gitvault-api-issues and gitvault-api-search.

## 5. Notes / reassignments
- No reassignments. Related packages owned by other areas:
  - **timeline-items** (issues area) renders the shared timeline, which the PR conversation also uses. I left it in issues and only note the dependency here.
  - **automated-review-comment(-actions)** and **copilot-*review*** stay out of scope (Copilot).
- **pull-request-ccr-adoption-nudge** is a Copilot code-review nudge, so it is borderline out of scope. I kept it here, but it could move to out-of-scope.
- **commit-checks-status** is also used on the commits list and repo pages. I kept it here.
- **actions-ci-findings** (actions area) reuses `mergebox/components/sections/checks/*` (FailureAnalysisPanel, CIFindingsBatchContext).
- The classic (Rails ERB) PR files view uses the catalyst elements diff-file-filter, diff-layout, review-thread-collapsible and diff-file-helpers. The React app above supersedes them.
- Uncertain:
  - The exact base of `page_data` URLs. It is likely `/:owner/:repo/pull/:n`, but it comes from the `basePageDataUrl` prop and I did not confirm it against Rails.
  - Whether a markdown render API exists elsewhere in the Rust crates. I did not grep beyond this area.
