# Notifications (inbox, subscriptions/watch, notification settings) — frontend coverage

## 1. Summary
- Legacy: 5 packages, all subscription/settings UI. They are a `/settings/notifications` navigator app, the repo "Watch" menu partial and three subscription-form elements. The **notifications inbox `/notifications` is not React**: it is Rails ERB plus about 1.4k lines in /work/frontend/app/assets/modules/gitvault/notifications*.ts and notifications/v2/*. The header bell lives in global-navigation (shell).
- web/src: **none**. There are no notification routes, components or API calls.
- Backend: the REST notifications API (list, mark read/done, thread subscription, repo subscription, watchers) is **implemented in gitvault-api-notify but not mounted** (gitvault-api-notify/src/lib.rs:76-110, and gitvault-server does not depend on it). A MySQL store adapter exists (crates/adapters/gitvault-store-mysql::notify). Missing: notification settings/preferences, custom (per-event) watch, saved/starred notifications, custom inboxes, `GET /user/subscriptions`, and any push channel.

## 2. Legacy packages
Paths are relative to /work/frontend/packages.

| name | what it renders | main components | data/API consumed |
|---|---|---|---|
| notification-settings | `/settings/notifications` and `/settings/notifications/custom_routing` pages (navigator app, 18 ts/tsx). Covers default watch settings, participating/watching delivery (web/email/mobile), system settings (Actions, Dependabot), and per-org custom email routing | notification-settings.ts:6-9 (`registerNavigatorApp`, `jsonRoute`s), pages/IndexPage, pages/CustomRoutesPage.tsx, components/{NotificationsSettings,WatchingSettings,SystemSettings,CustomRouteSettings,CustomRouteRow,Table}.tsx | jsonRoute data for both paths; `PUT /settings/notifications` (services/api.ts:21); `PUT`/`DELETE /settings/notification_preferences/organizations/{login}` (services/api.ts:26,31) |
| notifications-subscriptions-menu | repo header "Watch" dropdown partial. Choices are Participating and @mentions / All Activity / Ignore / Custom (custom picks event types: issues, PRs, releases, discussions, security alerts; optional label filter) (10 ts/tsx) | NotificationsSubscriptionsMenu.tsx, components/{SubscriptionList,ThreadList,DeferredFilterLabels,FooterActions}.tsx, utils/subscriptions.ts:4-25 | `POST /notifications/subscribe` (services/api.ts:24; legacy routes.rb:2117); link `/watching` (NotificationsSubscriptionsMenu.tsx:242) |
| notifications-list-subscription-form-element | legacy (non-React) watch form for lists/repos | notifications-list-subscription-form-element.ts:25 | `fetch(form.action)` (:60). Server form action (`/notifications/subscribe`) |
| notifications-team-subscription-form-element | team discussion subscription toggle | notifications-team-subscription-form-element.ts:3 | server form |
| notifications-dialog-label-item-element | label item in the custom-watch label filter dialog | notifications-dialog-label-item-element.ts:9 | DOM only |

Non-package legacy inbox code (server-rendered):
- /work/frontend/app/assets/modules/gitvault/notifications-v2.ts (fetch :132) and notifications.ts.
- notifications/v2/{update-notification-states,update-notifications,bulk-action-dropdowns,notification-list-focus,notification-shelf-helpers,notification-shelf-referrer-params,search-input-providers}.ts: inbox list, bulk mark read/done/save/unsubscribe, filter suggestions, "notification shelf" on issue/PR pages.
- notifications/{preheat-issues,configure-thread-subscription-dialog}.ts.
- app/components/notifications/notification-shelf-watcher-element.ts and app/components/site/header/notification-indicator-element.ts (`data-fetch-indicator-src`, :88).
- Legacy routes (/work/decoded/config/routes.rb): `GET /notifications` (:2060,2106); `/notifications/beta/{mark,unmark,archive,unarchive,subscribe,unsubscribe,star,unstar}` (:2073-2080); custom inboxes (:2081-2083); suggestions `/notifications/beta/suggestions/{repositories,owners,authors}` (:2101-2103); `GET /notifications/subscriptions` and `DELETE` (:2131-2134); `GET /watching` (:2124); `POST /notifications/thread` (:2119); unsubscribe links (routes/notifications.rb:8-20).
- Header bell (shell, global-navigation): `GET /notifications/indicator` (global-navigation/bar/items/Notification.tsx:12,73) plus alive websocket (:3).

## 3. web/src today
- None. No route (app/App.tsx:51-55) and no API method (api/client.ts:125-147) touches notifications or subscriptions.

## 4. Missing
| feature | needs (UI) | backend endpoints | Rust status |
|---|---|---|---|
| Inbox list (`/notifications`), filters (unread/participating/repo/reason), pagination | NotificationsPage, list rows, filter bar | `GET /notifications?all=&participating=&since=&before=` | implemented in gitvault-api-notify, not mounted (gitvault-api-notify/src/lib.rs:80) |
| Repo-scoped inbox | same, scoped | `GET /repos/{o}/{r}/notifications` → `/repositories/{id}/notifications` | implemented, not mounted (lib.rs:99) |
| Mark all read / mark repo read | bulk action | `PUT /notifications`, `PUT /repositories/{id}/notifications` | implemented, not mounted (lib.rs:80, :99) |
| Open thread, mark read, mark done | row actions | `GET`/`PATCH`/`POST`/`DELETE /notifications/threads/{id}` | implemented, not mounted (lib.rs:84-90) |
| Thread subscribe/unsubscribe (issue/PR sidebar "Subscribe" button, notification shelf) | button | `GET`/`PUT`/`DELETE /notifications/threads/{id}/subscription` | implemented, not mounted (lib.rs:92-97) |
| Repo Watch menu (participating / all / ignore) | NotificationsSubscriptionsMenu port | `GET`/`PUT`/`DELETE /repositories/{id}/subscription` (`subscribed`/`ignored`, handlers.rs:256-257) | implemented, not mounted (lib.rs:101-106) |
| Repo Watch "Custom" (per event type, label filter) | custom panel | custom subscription types | missing (REST subscription has only `subscribed`/`ignored`) |
| Watchers count/list | count in repo header, list page | `GET /repositories/{id}/subscribers` | implemented, not mounted (lib.rs:108) |
| Watching page (`/watching`), subscriptions page (`/notifications/subscriptions`) | list of watched repos/threads with unwatch | `GET /user/subscriptions` (watched repos); thread subscription list | missing (no `/user/subscriptions` or `/users/{login}/subscriptions` route in any crate) |
| Saved (starred) notifications, done/archive views, custom inboxes | inbox tabs | saved/archived state, custom inbox CRUD | missing (REST has read/done only) |
| Inbox filter suggestions (repos/owners/authors) | autocomplete | suggestions | missing (could be derived client-side from the list) |
| Unread indicator and live updates | header bell (shell) | `GET /notifications?per_page=1` (count via Link/body) plus push | list not mounted (lib.rs:80); push channel missing |
| Notification settings (`/settings/notifications`): delivery channels, default auto-watch, email routing per org, Actions/Dependabot notifications | NotificationSettings port | user notification preferences read/write | missing (no notification-preference routes in any crate; routes.txt has no `notification` path outside gitvault-api-notify) |
| Email unsubscribe links | — | one-click unsubscribe | missing |

## 5. Notes / reassignments
- No reassignments. The header bell (`global-navigation/bar/items/Notification.tsx`) is counted under shell.
- gitvault-api-notify is a dependency only of gitvault-api-review-comments (crates/api/gitvault-api-review-comments/Cargo.toml:11), not of gitvault-server. Mounting it needs `.merge(gitvault_api_notify::routes::<B>().with_state(backend))` via `app_with` extra (gitvault-api/src/app.rs:450,469).
