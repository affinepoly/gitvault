# Dashboard — frontend coverage

## 1. Summary
- Legacy: 15 packages. These cover the logged-in home dashboard at `/` / `/dashboard` (partials: issues/PR/agents lists, top-repositories sidebar, new-user onboarding, nudge cards) and the global **pull requests dashboard** at `/pulls` (`dashboard-surface`, a data-router app). The activity feed itself is non-package code in /work/frontend/app (conduit feed elements).
- web/src: **none**. Home (views/Home.tsx:5) is only an "open repository by numeric id" form. It has no dashboard lists, feed, or top repositories.
- Backend: the needed list endpoints exist only in unmounted crates (activity events, search/issues) or are missing (`GET /user/repos`, `GET /issues`, `GET /user/orgs`, dashboard preferences).

## 2. Legacy packages
Paths are relative to /work/frontend/packages.

| name | what it renders | main components | data/API consumed |
|---|---|---|---|
| dashboard-surface | `/pulls` global PR dashboard (data-router app, 35 ts/tsx). Layout, saved-view content route `/pulls/:mode`, inbox `/pulls/inbox`, redirects for `/pulls/mentioned` and `/pulls/review-requested` | dashboard-surface.ts:20-41 (`registerDataRouterApp`), routes/PullsDashboardSurfaceLayout, PullsDashboardSurfaceContent, PullsDashboardInbox, PullsDashboardIndexGate | jsonRoute data `{PULLS_PATH}/_layout` (routes/pulls-dashboard-surface-layout-route.ts:9-12); `/pulls/:mode` (pulls-dashboard-surface-content-route.ts:11); `/pulls/inbox/queries` (pulls-dashboard-inbox-route.ts:31); `/pulls/inbox/deferred?ids[]/pr_ids[]` (helpers/section-fetchers.ts:33); enriched pulls via queryFnFetch (hooks/use-enriched-pulls.ts:54); search `/pulls/search` (constants/routes.ts:3). Legacy routes: /work/decoded/config/routes/dashboard_surface.rb:7-11 |
| shared-dashboard-surface | shared header, layout, error boundary and preferences for the `/pulls` and `/issues` surfaces (22 ts/tsx) | components/shared/SharedHeader.tsx, DashboardRouteErrorBoundary | `PUT /pulls/preferences` (helpers/pulls-preferences-api.ts:3,41; hooks/use-update-compact-mode-setting.ts:47); feature-preview toggle POST (SharedHeader.tsx:209); routes constants (constants/routes.ts:3-4) |
| shared-dashboard-lists | PR/issue list rows, inbox sections, checks badges, assignee avatars, label badges (32 ts/tsx) | pulls/PullsList.tsx, pulls/PullsInboxSection.tsx, pulls/PullsChecksStatusBadge.tsx, issues/IssuesList.tsx, shared/AssigneeAvatars.tsx | data via props from dashboard-surface; links `/pulls?q=` (pulls/SectionQueryPopover.tsx:66,74) |
| shared-dashboard-sidebar | collapsible saved-view sidebar for the surfaces (8 files) | DashboardSidebar.tsx, DashboardSidebarCollapsible.tsx | props |
| dashboard-sorting-dropdown | sort menu for the lists (2 files) | sorting helpers | client only |
| dashboard-lists | home dashboard partial: "My issues", "My pull requests", agents list (25 ts/tsx) | dashboard-lists.ts:4, DashboardLists.tsx, components/IssuesList.tsx, PullRequestsList.tsx, DashboardListView.tsx | `GET /productivity_dashboard/issues?q=…` (components/IssuesList.tsx:109-112); `GET /productivity_dashboard/pulls?q=…` (components/PullRequestsList.tsx:113-116); `/dashboard/agents_module` (hooks/use-agents-module-enabled.ts:4,41, Copilot, out of scope); links `/issues` (:147), `/pulls` (:151). Legacy: routes.rb:2402-2403 |
| dashboard-repositories | home sidebar "Top repositories" partial (2 files) | DashboardRepositories.tsx | `/_side-panels/global.json` (RICH_CONTENT_DEFAULT_PATH, global-navigation/menu/dynamic-content/DynamicSidePanelContent.tsx:20) with paging; legacy `/dashboard/my_top_repositories` (routes.rb:2408) |
| dashboard-tab-panels-element | home tab switcher element (Following / For you) | dashboard-tab-panels-element.ts:4 | `PUT /dashboard/preferences` (:12; legacy routes/dashboard.rb:6) |
| nux-dashboard-refresh | new-user dashboard: getting-started checklist, beginner playlist, docs, recommendations (18 ts/tsx) | NuxDashboardRefresh.tsx, components/NewUserGettingStartedChecklist, BeginnerPlaylist, Recommendations | `PUT /dashboard/preferences` (helpers/settings-helper.ts:7); dismissals (helpers/dismissals-helper.ts) |
| getting-started-todo-list | getting-started todo partial (2 files) | todo-list.ts:4 | props |
| nudge-card-stack, banner-nudge-card | promo/nudge card partials (1 file each) | nudge-card-stack.ts:4, banner-nudge-card.ts:4 | props |
| onboarding-tip-banner | onboarding tip banner (1 tsx) | OnboardingTipBanner | props |
| dashboard-feedback-dialog | dashboard feedback dialog | DashboardFeedbackDialog.tsx | `POST /dashboard/feedback` (:95) |
| feedback-dialog | generic feedback dialog | FeedbackDialog.tsx | `POST /feedback` default endpoint (:57) |

Non-package legacy dashboard code: /work/frontend/app/assets/modules/gitvault/dashboard.ts, dashboard/{shortcuts,repo-list}.ts, dashboard/favorites/favorite-pins-element.ts, dashboard/feed/{feed-container,feed-live-container,feed-filter,feed-filter-next}-element.ts (feed URLs `/conduit/filter`, `/conduit/topic_feeds`, `/conduit/for_you_feed`, `/feed_posts/tags_menu`, feed-container-element.ts:11-14), app/components/dashboard/*.ts, app/components/conduit/feed-post-element.ts. Legacy Rails routes are `/dashboard`, `/dashboard/recent-activity` and `/dashboard/ajax_context_list` (/work/decoded/config/routes.rb:2406-2413).

## 3. web/src today
- None. The only "home" is views/Home.tsx:5 (repo-id form), reached via the catch-all route at app/App.tsx:54. The API client has no user, event, issue, PR or search calls (api/client.ts:125-147 are repo/git/releases only).

## 4. Missing
| feature | needs (UI) | backend endpoints | Rust status |
|---|---|---|---|
| Dashboard page at `/` | layout with sidebar, feed, lists | — | — |
| Top repositories / your repositories sidebar | repo list with filter | `GET /user/repos` (viewer's repos incl. private/org) | missing as GET (only `POST /user/repos`, gitvault-api/src/repos/mod.rs:82). Partial workaround: `GET /users/{login}/repos` → `/user/{user_id}/repos`, served (repos/mod.rs:84; rewrite rules.rs:229,443); `GET /orgs/{org}/repos` served (repos/mod.rs:86) |
| Org/context switcher | owner list | `GET /user/orgs` | missing |
| Activity feed (following) | event list with event-type renderers | `GET /users/{login}/received_events`, `/events` | implemented in gitvault-api-activity, not mounted (gitvault-api-activity/src/lib.rs:103, :93) |
| "For you" / topic feeds | — | recommendations | missing (out of REST scope) |
| My issues / My PRs lists | IssuesList / PullRequestsList | `GET /search/issues?q=is:issue assignee:@me …`, or `GET /issues` | `/search/issues` implemented in gitvault-api-search, not mounted (gitvault-api-search/src/lib.rs:69); `GET /issues` / `GET /user/issues` missing |
| Global `/pulls` dashboard (saved views, inbox sections, checks badges) | dashboard-surface app | `GET /search/issues?q=is:pr …`; per-PR check status `GET /repositories/{id}/commits/{ref}/check-runs` / `status` | search not mounted (above); checks implemented in gitvault-api-checks, not mounted (`/repositories/{id}/commits/{*rest}` check-runs/check-suites, gitvault-api-checks/src/lib.rs:155; combined status `/repositories/{id}/status/{*rest}`, :122); saved views and inbox queries missing |
| Dashboard / pulls preferences (compact mode, default tab) | settings toggles | user preference store | missing (could be client-side localStorage) |
| New-user checklist, nudges, feedback dialogs | static UI | dismissals / feedback | missing (optional) |

## 5. Notes / reassignments
- No reassignments. `dashboard-surface` / `shared-dashboard-*` power the **global** `/pulls` page. The PR area may want to reference them; the global `/issues` page is in the `issues` package (issues/constants/routes.ts, issues area).
- `feedback-dialog` is generic (used outside dashboard too). It is kept here.
- `dashboard-repositories` reuses the global-navigation side-panel data (shell).
