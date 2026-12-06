# Profile (user profile pages, hovercards, avatars, status) — frontend coverage

## 1. Summary
- Legacy: 5 packages after reassignment (`profile-reference`, `hovercards`, `gitvault-avatar`, `status-avatar`, `user-status-dialog`). The **profile page `/:user` is not a React app**: no package registers a `/:user` route. The page is Rails ERB plus behaviour modules in /work/frontend/app/assets/modules/gitvault/profile/* (about 1.75k lines: contributions calendar, pinned items, achievements, tab counts, inline profile edit, stars).
- web/src: **none**. There is no user page, avatar component, hovercard or user API call.
- Backend: `GET /users/{login}` is implemented in gitvault-api-accounts but **not mounted**. User repos are **served**. Events, starred and gists are in unmounted crates. Followers/following, user orgs, contributions calendar, pinned items, achievements, hovercards and user status are **missing**.

## 2. Legacy packages
Paths are relative to /work/frontend/packages.

| name | what it renders | main components | data/API consumed |
|---|---|---|---|
| profile-reference | user "handle" or "name (handle)" display used in lists (2 tsx) | ProfileReference.tsx:10 (`login`, `profileName`, `isAgent`), UserNameDisplayContext.tsx:4-16 | props only |
| hovercards | hovercard attribute builder and loader for user/org/team/repo/issue/commit/discussion hovercards (6 ts) | hovercards.ts, use-get-hovercard-attributes-for-type.ts | `data-hovercard-url` (constants.ts:1) → user hovercard `/users/{login}/hovercard` (paths/path.ts:38 `userHovercardPath`); repo `/{owner}/{repo}/hovercard` (hovercards.ts:244); commit/discussion/advisory paths (hovercards.ts:226-259). Legacy: routes.rb:1445 `hovercards/users#show` |
| gitvault-avatar | avatar image component (1 tsx) | GitVaultAvatar | avatar URL props (`/{owner}.png` style, e.g. blackbird-search/components/FacetsPane/FacetOption.tsx:61) |
| status-avatar | avatar with user-status badge (2 tsx) | — | props |
| user-status-dialog | "Set status" dialog (emoji, message, busy, expiry) partial (10 ts/tsx) | UserStatusDialog.tsx, user-status-dialog.ts:5 | `POST /users/status` (UserStatusDialog.tsx:48); emoji list `/users/status/emoji.json` (hooks/use-status-emoji-query.ts:28) |

Non-package legacy profile code (server-rendered `/:user` page), in /work/frontend/app/assets/modules/gitvault/profile/:
- contributions.ts: contribution calendar and activity overview. It fetches HTML fragments from `data-url` (:23,151,208,367). Legacy routes: `/users/:user_id/contributions` (/work/decoded/config/routes.rb:3865) and the `tab=contributions` XHR (routes.rb:6077).
- calendar-sample.ts: `/users/:user_id/contributions/sample` (routes.rb:3866).
- tab-counts.ts: `/users/:user_id/tab_counts` (routes.rb:3868).
- profile-pins-element.ts and pinned-item-reordering.ts: `PUT /users/:user_id/set_pinned_items`, `reorder_pinned_items`, `GET pinned_items_modal` (routes.rb:3967-3969).
- achievements.ts: `/users/:user_id/achievements/:slug/detail` (routes.rb:1455-1460).
- inline-editable-profile.ts, edit-social-account.ts, profile-sidebar.ts: inline bio/social edit (settings/profile).
- stars.ts: `/stars/:user`, `/stars/:user/repositories`, `/stars/:user/lists/:slug` (routes.rb:2484-2490).
- contributions-spider-graph*.ts: activity overview radar chart.
- Also app/components/profiles/profile-timezone-element.ts, app/components/feed/conduit-profile-feed-visibility-element.ts, app/assets/modules/gitvault/behaviors/hovercards.ts, behaviors/user-status-loader.ts, user-status*.ts.
- Follow/unfollow: `POST /users/follow`, `POST /users/unfollow` (routes.rb:1973-1974).

Related packages owned by other areas:
- `repo-pin-button` (repo area): pins a repo to the profile (hooks/use-user-pin-mutation.ts:15, use-org-pin-mutation.ts:23).
- `repos-list` (repo area): repository list UI reused on profile/org repo tabs.
- `org-repos-list` (org area): `/orgs/:org/repositories` (routes/org-repos-page-route.ts:7).

## 3. web/src today
- None. There are no profile routes (app/App.tsx:51-55 has only `/signin`, `/repo/:id/:tab?`, `*`) and no user API methods (api/client.ts:125-147). RepoPage shows the owner name as text only (views/RepoPage.tsx header).

## 4. Missing
| feature | needs (UI) | backend endpoints | Rust status |
|---|---|---|---|
| Profile header / sidebar (avatar, name, bio, company, location, blog, followers/following counts) | ProfilePage, Avatar | `GET /users/{login}` → `/user/{user_id}` (rewrite rules.rs:229,443) | implemented in gitvault-api-accounts, not mounted (gitvault-api-accounts/src/lib.rs:96). Body includes `followers`/`following` counts and `followers_url` (gitvault-api-accounts/src/body.rs:81-82,132-133) |
| Repositories tab | repo list with filter/sort | `GET /users/{login}/repos` | **served** (gitvault-api/src/repos/mod.rs:84) |
| Stars tab | starred repo list | `GET /users/{login}/starred` | implemented in gitvault-api-repo-admin, not mounted (gitvault-api-repo-admin/src/lib.rs:203) |
| Gists link/tab | gist list | `GET /users/{login}/gists` | implemented in gitvault-api-gists, not mounted (gitvault-api-gists/src/lib.rs:77) |
| Activity / overview feed | event list | `GET /users/{login}/events`, `/events/public` | implemented in gitvault-api-activity, not mounted (gitvault-api-activity/src/lib.rs:107,109) |
| Followers / following lists, follow/unfollow button | user list, button | `GET /users/{login}/followers`, `/following`, `PUT/DELETE /user/following/{login}` | missing (no route in any crate; only the URL strings in accounts body.rs:81-82) |
| Organizations badges | org avatars | `GET /users/{login}/orgs` | missing |
| Contribution calendar / activity overview | heatmap | contributions data (legacy HTML fragment or GraphQL `contributionsCollection`) | missing. There is no GraphQL endpoint in Rust (only a string in gitvault-api/src/platform/versioning.rs:28) |
| Pinned items | pinned repos/gists cards, pin dialog | pinned items read/write | missing |
| Achievements | badges | achievements | missing |
| Profile README | rendered README from `{login}/{login}` repo | `GET /repos/{login}/{login}/readme` or `contents/README.md` | contents **served** (gitvault-api/src/git_objects/mod.rs:90-92); `GET /repositories/{id}/readme` implemented in gitvault-api-archives, not mounted (gitvault-api-archives/src/lib.rs:195-197). Markdown rendering is missing (see below) |
| Markdown rendering for README/bio | renderer | `POST /markdown` | missing (no `/markdown` route in any crate) |
| User hovercard | popover | `/users/{login}/hovercard` (legacy) or `GET /users/{login}` | missing as hovercard; `GET /users/{login}` not mounted (above) |
| User status (set/show) | status dialog and badge | user status read/write | missing |
| Avatar images | `<img>` | avatar URL / image serving | `avatar_url` is part of the user body (accounts, not mounted). Avatar image serving: missing (likely) |
| Org profile page | org header, repos, people | `GET /orgs/{org}` → `/organizations/{id}`, members | implemented in gitvault-api-accounts, not mounted (lib.rs:105,107); org repos **served** (repos/mod.rs:86). See org area |

## 5. Notes / reassignments
- Moved out: `contributor-footer` → **repo** (renders CONTRIBUTING / SECURITY / CODE_OF_CONDUCT / SUPPORT links for a repository, ContributorFooter.tsx props `contributingFileUrl`, `securityPolicyUrl`…). `user-selector` → **other** (generic user picker; consumers are commits/hooks/use-load-author-data.ts, commits/components/Commits/ListHeader.tsx and delegated-bypass/*).
- Moved in: `hovercards`, `gitvault-avatar`, `status-avatar` (from other); `user-status-dialog` (from settings; it is opened from the profile/user menu, though it could stay in settings).
- Checked and left in place: `emu-contribution-blocked-hint-element` (other; a form hint), `sidebar-pinned-topics-element` (other; topics sidebar), `repo-pin-button` (repo).
- No `/:user` route exists in react-core or any package. A grep for `path: '/:user'` / `'/:login'` / `'/:owner'` found only repo-scoped apps (commits, secret-scanning, repo-agents, settings-next, repos-contributors-chart, user-status-dialog query deps).
