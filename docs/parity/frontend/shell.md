# Shell (layout, header, nav, auth, signup, sudo/WebAuthn, command palette, cookie consent, error pages) — frontend coverage

## 1. Summary
- Legacy: 45 packages (47 assigned, minus `quick-search` and `jump-to-element`, which moved to search). Most are thin `registerReactPartial` or Catalyst `@controller` entry points mounted into server-rendered Rails pages. The login, 2FA and sudo pages themselves are server-rendered ERB, with helper elements only. There is no React login page (see 5).
- web/src: **skeleton**. It has a header (brand link, theme toggle, Sign in/Sign out), a rate-limit footer, a token-paste sign-in page and a catch-all Home route. It has no global nav, user menu, notifications indicator, search bar, command palette, create menu, flash/toast system, 404/500 pages, cookie consent, signup, password/OAuth/2FA/WebAuthn login or sudo.
- Backend: the Rust server authenticates only per request (an `Authorization` token, or Basic with a token; Basic with a password works only when `api_password_auth_supported()` is true, which is false by default, gitvault-api/src/auth/mod.rs:51-56). The only auth route is `POST /credentials/revoke` (served, auth/mod.rs:314). There are no session, login, signup, 2FA, WebAuthn or sudo endpoints anywhere in /work/rust/crates (grep for webauthn/sudo/session finds no endpoint code). `GET /user` (current user) exists in gitvault-api-accounts but is **not mounted**.

## 2. Legacy packages
Paths are relative to /work/frontend/packages. "partial" = `registerReactPartial`, "element" = Catalyst `@controller`.

### Layout / header / global navigation
| name | what it renders | main components | data/API consumed |
|---|---|---|---|
| app-shell | data-router shell layout route `/` (4 files) | app-shell/routes/app-shell-layout-route.ts | mainQuery `pathname: '/_shell/layout'` (app-shell-layout-route.ts:14) returns `globalNavigation: GlobalNavBarProps` |
| global-navigation | logged-in global header bar, side nav menu, user menu, account switcher, local (repo/org) nav tabs, repo picker, notifications bell, Copilot items (45 ts/tsx, 38 tsx) | bar/GlobalNavBar.tsx, bar/LocalNavigation.tsx, bar/items/{HeaderLogo,Notification,RepoPicker,Search,ContextRegion}.tsx, menu/GlobalNavMenu.tsx, menu/SideNavMenu.tsx, user-menu/GlobalNavUserMenu.tsx, user-menu/AccountSwitchDialog.tsx | `/notifications/indicator` via verifiedFetchJSON (bar/items/Notification.tsx:12,73), live updates via `useAlive` (Notification.tsx:3); `/_global-navigation/repositories/{owner}` (bar/items/use-repository-suggestions.ts:96); `/_side-panels/global.json`, `/_side-panel-items/global/repositories` (menu/dynamic-content/DynamicSidePanelContent.tsx:20-21); deferred nav payload (utils/DeferredNavPayloadContext.tsx:42); dismiss notice POST (menu/dynamic-content/TeamsBanner.tsx:20); header search lazily imports `@gitvault-ui/quick-search` (bar/items/Search.tsx:17) |
| global-nav-bar, global-nav-menu, global-user-nav-drawer | partial wrappers around global-navigation (1 file each) | global-nav-bar.ts:4, global-nav-menu.ts:4, global-user-nav-drawer.ts:4 | props from server |
| global-create-menu | "+" create menu partial | GlobalCreateMenu.tsx | links only: `/new` (:216), `/new/import` (:224), `/gist` (:258), `/account/organizations/new` (:270); Copilot/Spark/Codespaces links are out of scope |
| site-header-logged-in-user-menu-element | element for the legacy (non-React) header user menu | site-header-logged-in-user-menu-element.ts:3 | DOM only |
| org-selector, owner-dropdown | owner/org pickers used in header and forms | OrgSelector.tsx, OwnerDropdown.tsx | owner items via verifiedFetchJSON(ownerItemsPath) (OwnerDropdown.tsx:67) |
| staffbar | staff-only toolbar helper (1 file) | staffbar.ts | DOM only |
| keyboard-shortcuts-dialog | "?" keyboard shortcuts dialog partial | KeyboardShortcutsDialog.tsx | `GET /site/keyboard_shortcuts?…` (keyboard-shortcuts-query-options.ts:25) |
| feature-preview-dialog | Feature preview (beta toggles) dialog | FeaturePreviewDialog.tsx, useFeaturePreview.tsx | enrol/unenrol toggles (server URLs passed as props; likely `/users/{id}/feature_previews`, legacy routes.rb scope `/users/:user_id` `feature_previews`) |
| appearance-settings-dialog | quick theme dialog (1 file) | — | theme preference POST (settings area) |
| marketing-header, marketing-navigation, marketing-footer, marketing-global-banner | logged-out marketing header/nav/footer/banner partials (14/9/11/11 files) | MarketingHeader.tsx (props `login_path='/login'`, `signup_path='/signup'`, :42-44), marketing-navigation.data.ts (static links) | static content and props |

### Banners, flash, toast
| name | what it renders | data |
|---|---|---|
| banner-stack | stacked page banners (6 files) | props |
| dismissible-flash, flash-error | flash messages (1 file each) | props/DOM |
| toast | toast notifications (3 tsx) | client only |
| global-banner-disable | empty package (0 ts/tsx) | — |
| global-sso-banner, global-sso-banner-ui | SAML SSO "re-authenticate for orgs" banner and dialog (13 files) | link `/settings/organizations` (components/dialog/ConfirmationDialog.tsx:55) |
| single-sign-on-banner | SSO banner | link `/orgs/{org}/sso?return_to=…` (SingleSignOnBanner.tsx:72) |
| single-sign-on-dropdown-partial | SSO org dropdown partial | single-sign-on-dropdown-partial-entry.ts:5 |

### Auth, signup, sudo, WebAuthn
| name | what it renders | data |
|---|---|---|
| sessions-auth-header | header shown on login/2FA pages (5 files) | sessions-auth-header.ts:4 partial, props |
| visible-password-element | show/hide password toggle on login form | visible-password-element.ts:3 |
| change-password-element | change-password form behaviour | change-password-element.ts:3 |
| webauthn-get-element | passkey / security-key sign-in button. Calls `navigator.credentials.get`, writes the response into `.js-webauthn-response` and submits the surrounding `.js-webauthn-form` (webauthn-get-element.ts:24,195-199) | posts to the server form action (Rails sessions/webauthn) |
| webauthn-subtle-element, webauthn-support-level | passkey autofill prompt; `supported`/`unsupported` detection | webauthn-subtle-element.ts:8; webauthn-support-level.ts |
| sudo | sudo-mode re-auth prompt. Loads the modal fragment from `link[rel=sudo-modal]` (sudo.ts:27-32) and checks `/sessions/in_sudo` (sudo.ts:333,355) | `/sessions/in_sudo`, sudo modal HTML fragment |
| signup-form-element | signup form | social info lookup via verifiedFetchJSON(socialInfoUrl) (signup-form-element.ts:76) |
| signups-marketing-consent-fields-element | marketing consent checkboxes on signup | signups-marketing-consent-fields-element.ts:5 |
| custom-signup-content, custom-signup-content-manager | configurable signup page content and its admin manager (11 + 2 files) | partials (custom-signup-content.ts:4, custom-signup-content-manager.ts:4) |

### Command palette
| name | what it renders | data |
|---|---|---|
| command-palette-core | shared types (Icon, items) (1 file) | — |
| command-palette-element | provider base classes for the Ctrl+K palette (command-palette.ts:75,96,220 `fetch(query)`) | provider `src` URLs |
| (app/, non-package) /work/frontend/app/assets/modules/gitvault/command-palette/* (about 40 files) and app/components/command_palette/* | the palette UI itself: elements, providers (remote, prefetched, files, help, commands, server-defined), jump-to items | remote-provider.ts:31-41 fetches `this.src`; legacy routes `GET /command_palette/:provider`, `POST /command_palette/command` (/work/decoded/config/routes.rb:2050-2051) |

### Cookie consent
| name | what it renders | data |
|---|---|---|
| consent-banner, consent-experience | cookie consent banner and preferences (7 tsx + partial consent-experience.ts:4) | client cookie |
| cookie-consent, cookie-consent-link-element, cookies | consent state library, "manage cookies" link element, cookie helper | client only |

### Error pages
| name | what it renders | data |
|---|---|---|
| error-pages | 404, 500 and a template page (4 tsx) | ErrorPage404Component.tsx (search form `action="/search"`, :104), ErrorPage500Component.tsx, ErrorPageTemplateComponent.tsx |

Related non-package legacy code (server-rendered pages): /work/frontend/app/assets/modules/gitvault/sessions/{two-factor,emu-login,webauthn-support,gitvault-mobile-two-factor,transform-notice}.ts, app/assets/modules/gitvault/behaviors/{sudo-required,sudo-credential-options,stale-session,session-resume,header,site-search}.ts, app/assets/modules/signup.ts, app/assets/modules/octocaptcha.ts, app/components/site/header/*.ts.

## 3. web/src today
- Router: /work/rust/web/src/app/App.tsx:51-55. Routes are `/signin`, `/repo/:id/:tab?` and `*` → Home. HashRouter (main.tsx:12).
- Header: App.tsx:15-18 (brand `Link to="/"` "GitVault" plus TopNav). TopNav App.tsx:25-40 has ThemeToggle (app/theme.tsx:20), then "Sign out" (clears the token and navigates to /signin, :32) or a "Sign in" link (:36).
- Skip link App.tsx:12. Focus moves to `<main>` on navigation, App.tsx:42-48.
- Footer: RateLimitFooter App.tsx:60-72 shows the `X-RateLimit-*` headers (parser in api/client.ts:32).
- Auth: views/SignIn.tsx:5. You paste a personal access token (password input, :27-28). The token is not checked on submit; the first API call that returns 401 sends you back to /signin with the message (app/ApiContext.tsx:12,35). The token is stored in sessionStorage under key `gitvault.token` (web/src/session.ts:1-2).
- Home: views/Home.tsx:5 is an "open repository by numeric id" form. It doubles as the 404 (catch-all route).
- Errors: components/common.tsx:6 ErrorBox (inline error box only).
- API calls: none specific to the shell. All calls carry `Authorization: token …` (api/client.ts).

## 4. Missing
| feature | needs (UI) | backend data | Rust status |
|---|---|---|---|
| Current-user identity in header (avatar, login, user menu) | GlobalNavUserMenu-like menu | `GET /user` | implemented in gitvault-api-accounts, not mounted (gitvault-api-accounts/src/lib.rs:94) |
| Validate token on sign-in | call `GET /user` on submit | `GET /user` | same as above, not mounted |
| Password / OAuth web-flow / 2FA / passkey login, logout, sessions | login form, 2FA form, webauthn-get | session/cookie login, OAuth authorize/token, WebAuthn challenge endpoints | missing (only per-request token/Basic auth middleware, gitvault-api/src/auth/mod.rs:124-125; `api_password_auth_supported` defaults to false, :51-56) |
| Sudo mode re-auth | sudo dialog | `/sessions/in_sudo`, sudo verify | missing |
| Signup, change password | forms | account creation and password APIs | missing (accounts can only be created via the CLI `gitvault-admin create-admin <login> <email>`, gitvault-admin/src/lib.rs:7) |
| Token revocation UI (optional) | form | `POST /credentials/revoke` | served (gitvault-api/src/auth/mod.rs:314) |
| Global nav: owner/repo picker, "your repositories" side panel | RepoPicker, SideNavMenu | list the viewer's repos: `GET /user/repos` | missing as GET (only `POST /user/repos` is served, gitvault-api/src/repos/mod.rs:82). Workaround: `GET /users/{login}/repos` → `/user/{user_id}/repos`, served (repos/mod.rs:84; rewrite rules.rs:229/443) |
| Global nav: org switcher / owner dropdown | OwnerDropdown | `GET /user/orgs` | missing (no route in any crate) |
| Notifications bell indicator | Notification item | unread count: `GET /notifications?per_page=1` (or the legacy `/notifications/indicator`) and live updates | `GET /notifications` implemented in gitvault-api-notify, not mounted (gitvault-api-notify/src/lib.rs:80). No push channel (alive/websocket) in Rust: missing |
| Header search box / jump-to | see search.md | `/search/*` | see search.md |
| Command palette | palette UI and providers | repo/file/user/org lookups (`GET /repositories/{id}`, contents/tree, `/search/repositories`, `/search/users`) | partial: repo/tree/contents served (repos/mod.rs:74, git_objects/mod.rs:82,90-92); search implemented in gitvault-api-search, not mounted (lib.rs:67-71) |
| Create menu (+) | menu with links | New repo `POST /user/repos`, `POST /organizations/{id}/repos`; new gist `POST /gists` | repos served (repos/mod.rs:82,86); gists implemented in gitvault-api-gists, not mounted (see gists area) |
| Keyboard shortcuts dialog | dialog | static data (legacy `/site/keyboard_shortcuts`) | can be client-only; no backend needed |
| 404 / 500 pages | real NotFound route and error boundary | — | client-only. Today `*` renders Home (App.tsx:54) |
| Flash / toast / banner stack | toast provider | — | client-only |
| Cookie consent | banner and preferences | — | client-only (likely not needed for self-hosted) |
| SSO banners | — | SAML/OIDC org SSO | missing (out of scope for now, likely) |
| Marketing header/footer (logged out) | — | static | client-only, likely not needed |
| Feature preview dialog | dialog | feature-preview toggles | missing |
| Live updates (alive) | websocket client | push channel | missing (no websocket/SSE route in gitvault-api) |

## 5. Notes / reassignments
- Moved out: `quick-search` (header search suggestions; data `/search/suggestions`, `/search/custom_scopes`, `/_filter/users`) and `jump-to-element` (legacy header jump-to suggestions) → **search**.
- `appearance-settings-dialog` overlaps settings (appearance). It is kept here because it opens from the header.
- `feedback-dialog` is used by dashboard and is listed there.
- No React login/2FA page exists in packages. A grep for `path: '/login'` / `'/session'` and for 2FA components found only repo-layout banners (repo-layout/src/banners/account-two-factor-requirement-banner) and education autocomplete. Login is Rails ERB plus the elements above and app/assets/modules/gitvault/sessions/*.
- `App.tsx` brand/header naming matches the legacy `HeaderLogo` only loosely. No legacy global-navigation code is ported into web/src/legacy/.
