# User settings — frontend coverage

## 1. Summary
- Legacy: 13 React packages (after reassignment, see section 5). Most user settings pages are Rails ERB views with no React package: profile, account, emails, password/2FA/sessions ("securities", "sessions", "auth_recovery_codes"), SSH keys, GPG keys, SSH signing keys, personal access tokens, OAuth apps/authorizations, installations, applications (controllers under /work/decoded/app/controllers/settings/ and top-level public_keys, gpg_keys, git_signing_ssh_public_keys, personal_access_tokens, oauth_tokens, profiles controllers). React is only used for appearance, relative time, email subscriptions, user status, blocked users, teams list, SSO sessions, the PAT permission selector, and the generic "settings-next" renderer.
- web/src coverage: **none** for settings pages. Only related pieces: token-paste sign-in (views/SignIn.tsx:17-28), sign-out that only clears the client token (app/App.tsx:26-33), and a local light/dark toggle (app/theme.tsx:9, :20, stored in localStorage key `gitvault.colorMode`, not synced to any server setting).
- Backend: `GET /user`, `GET /user/{user_id}`, `/user/emails` (GET,POST,DELETE), `PATCH /user/email/visibility` are implemented in gitvault-api-accounts, not mounted. `POST /credentials/revoke` is served (gitvault-api auth/mod.rs:314). Profile update, keys, GPG keys, blocks, tokens, 2FA, sessions have no Rust endpoint.

## 2. Legacy packages

Paths relative to /work/frontend/packages. No Relay / fetch-graphql in any of these (grep: 0 hits).

| Package | What it renders | Main components (tsx) | Data / API consumed |
|---|---|---|---|
| appearance-settings | Partial wrapper registering `AppearanceSettings` from appearance-settings-dialog (shell) | 0 (.ts) | props from Rails |
| appearance-settings-page | Contrast setting block on `/settings/appearance` (views/settings/appearance_preferences/show.html.erb); syncs with Rails `appearance-form-element` via DOM events | AppearanceSettingsPage (1) | no fetch; listens `appearance-form-element:change` (AppearanceSettingsPage.tsx:31); form posts are Rails |
| contrast-setting | Contrast (high-contrast) picker | ContrastSetting (1) | props only |
| date-time-settings | Relative time preference on appearance page | DateTimeSettings (1) | verifiedFetch(relativeTimePreferenceUpdate) (DateTimeSettings.tsx:63); URL comes from Rails props |
| avatar-reset-element | Catalyst element on profile avatar (views/settings/_avatar.html.erb) | 0 | fetch(this.url) JSON (avatar-reset-element.ts:28) |
| email-subscription-form | Marketing email subscription topics (views/settings/email_subscriptions/index.html.erb) | 2 | verifiedFetchJSON(emailSubscriptionTopicsByEmailPath / ByParamsPath) (hooks/use-topic-settings.ts:2, :45) |
| user-status-dialog | Set-status dialog (emoji, message, busy, expiry) | UserStatusDialog + emoji picker (7) | verifiedFetch('/users/status') (UserStatusDialog.tsx:48) |
| settings-next | Generic, payload-driven settings renderer; user scope only used for `/settings/next/notifications` (config/routes.rb:4196-4199 in /work/decoded) and repo settings | SettingsPage + fields/layout/toast (28) | jsonRoutes `/:owner/:repo/settings/next/*`, `/settings/next/*` (settings-next.ts:14-15); save: verifiedFetchJSON(target.action) (services/api.ts:20); entity search verifiedFetchJSON(`${searchPath}?q=&type=`) (services/entities.ts:10-11) |
| settings | Generic rule-based settings framework (SettingsPanel, RuleForm, TargetingPanel, TestSettingDialog); only consumer is code-quality org settings | 17 | services/api.ts:16 GET settingsUrl, :29 update, :51 POST `${settingsUrl}/metadata` (resource search, subtypes, counts, test) |
| teams-settings-page (from org) | Viewer's teams list at `/settings/teams` (views/settings/teams/index.html.erb) with pagination | TeamsSettingsPage (1) | verifiedFetchJSON(`${location.pathname}?page=...`) (TeamsSettingsPage.tsx:43) — re-fetches the same Rails page as JSON |
| blocked-users-table (from org) | Blocked users list with block duration edit/unblock (views/settings/blocked_users/index.html.erb:49-54; also org with `isOrganization`) | BlockedUsersTable, BlockSettingsFlow (4) | reactFetchJSON(row.actionUrl, PATCH) save (BlockedUsersTable.tsx:92), DELETE unblock (:104-110) |
| sso-orgs-settings-list (from org) | User's SAML SSO sessions per org at `/settings/sso` (views/settings/sso/index.html.erb) | SsoOrgsSettingsList (2) | verifiedFetch(org.sso_url_logout) (SsoOrgsSettingsList.tsx:50) |
| integration-permission-selector (from apps-marketplace) | Fine-grained PAT permission picker (views/personal_access_tokens/_grant_form.html.erb, _select_access.html.erb, _reselect_access.html.erb) | 7 | props only (form posts are Rails) |

Shell-owned but relevant to settings (not counted here): change-password-element, visible-password-element, webauthn-get-element / webauthn-subtle-element / webauthn-support-level (2FA/passkeys), sudo, appearance-settings-dialog. Notification settings (notification-settings package, `/settings/notifications`) belong to the notifications area.

## 3. web/src today
- No settings routes (web/src/app/App.tsx:51-55). No settings components.
- views/SignIn.tsx:17-28: paste a personal access token (stored in sessionStorage via web/src/session.ts). No password, OAuth or 2FA.
- app/App.tsx:26-33: Sign out clears the local token only; it does not call `POST /credentials/revoke`.
- app/theme.tsx:9-30: ThemeToggle auto/light/dark in localStorage; closest thing to appearance settings.
- web/src/api/client.ts: no `/user` call; the app never fetches the signed-in user (no avatar/login shown).

## 4. Missing

| Page / feature | Components needed | Backend endpoints | Rust status |
|---|---|---|---|
| Signed-in user identity (header avatar/menu, "Your profile") | user menu | GET /user | implemented in gitvault-api-accounts, not mounted (accounts lib.rs:94) |
| Public profile settings (name, bio, company, location, avatar) | profile form, avatar upload/reset | PATCH /user | missing (accounts lib.rs:94 is GET only) |
| | | avatar upload/reset | missing (Rails only) |
| Account (change username, delete account, export) | danger-zone forms | Rails only | missing |
| Emails (list, add, delete, primary, visibility) | emails list, add form, visibility toggle | GET,POST,DELETE /user/emails | implemented, not mounted (accounts lib.rs:98) |
| | | PATCH /user/email/visibility | implemented, not mounted (accounts lib.rs:103) |
| Password and authentication (password change, 2FA setup, recovery codes, passkeys/WebAuthn) | password form, TOTP setup, recovery codes, passkey list | none in REST | missing (no route in any crate; routes.txt) |
| Sessions (web sessions list/revoke) | sessions list | none in REST | missing |
| SSH keys | keys list, add/delete | /user/keys, /user/keys/{id} | missing (only repo deploy keys exist: gitvault-api-repo-admin lib.rs:167-169, not mounted) |
| GPG keys / SSH signing keys | keys list, add/delete | /user/gpg_keys, /user/ssh_signing_keys | missing |
| Personal access tokens (classic + fine-grained, with integration-permission-selector) | tokens list, create form, permission selector, regenerate/revoke | token CRUD | missing (no endpoint; web/src relies on tokens created elsewhere) |
| | | POST /credentials/revoke (revoke leaked credentials by value) | **served** (auth/mod.rs:314) |
| Authorized OAuth apps / GitVault Apps / installations | lists, revoke | GET /user/installations, GET /user/installations/{id}/repositories | implemented in gitvault-api-apps, not mounted (apps lib.rs:188, :190); OAuth grants missing |
| Blocked users (port blocked-users-table) | table, block dialog | /user/blocks, /user/blocks/{username} | missing |
| Appearance (theme, contrast, relative time) | AppearanceSettings, ContrastSetting, DateTimeSettings | Rails only | missing server-side; local-only toggle exists (theme.tsx:20) |
| User status (port user-status-dialog) | status dialog | Rails `/users/status` (no REST in legacy) | missing |
| Email subscriptions (port email-subscription-form) | topic list | Rails only | missing |
| Teams list (port teams-settings-page) | list + pagination | /user/teams | missing |
| SSO sessions (port sso-orgs-settings-list) | list, logout | Rails only | missing |
| Repositories / deleted repositories (settings/repositories, deleted_repositories controllers) | list, restore | GET /user/{user_id}/repos | **served** (repos/mod.rs:84); restore missing |
| Billing / plans | see billing.md | /user/{id}/settings/billing/* | gitvault-api-billing, not mounted |
| Notifications settings | see notifications area | — | — |

## 5. Notes / reassignments
- Moved IN: teams-settings-page, blocked-users-table, sso-orgs-settings-list (from org; Rails views are under views/settings/), integration-permission-selector (from apps-marketplace; used only by personal_access_tokens views).
- Moved OUT to org: account-issues-settings (`/organizations/:org/settings/account-issues`), credential-revocation-dialog-element (org/enterprise security settings), in-product-messaging-settings (org/enterprise profile settings).
- `settings` is a generic framework whose only consumer is code-quality (security area); kept here as a library, but porting it is only needed for that page.
- Because nearly all user settings are Rails ERB, a React port needs new pages designed from the Rails views, not package ports.
