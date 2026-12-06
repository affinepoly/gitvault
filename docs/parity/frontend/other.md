# Other (infrastructure, marketing, education, misc) — frontend coverage

## 1. Summary

- 323 legacy packages started in "other". 25 are reassigned in section 5, which leaves **298**. Most are infrastructure: app framework and routing (react-core, react-router, turbo, soft-nav, SSR), data fetching (verified-fetch, fetch-graphql, relay-*, react-query), hooks, UI primitives, analytics and telemetry (hydro, datadog, web-vitals, failbot), and live updates over the alive websocket. About 20 are product-facing pages: marketing and landing pages, newsroom, resources, the collaborative "writing" docs, the repo importer, education forms, the demo-repo tour, banners and nudges.
- web/src coverage: **none** for every product-facing page here. For infrastructure it is a **skeleton**. A few small files stand in for parts of verified-fetch, react-core, use-remote-data, paths and screen-reader-heading (section 3).
- Backend: these pages are all Rails HTML/JSON-route URLs (`/home`, `/newsroom`, `/writing/...`, `/:owner/:repo/import`), and Rust does not serve any of them. Rust has no GraphQL endpoint and no websocket or SSE. Of the REST data a ported page would need, user and org lookups are implemented in gitvault-api-accounts but not mounted. Markdown rendering is missing.

## 2. Legacy packages

All paths are `/work/frontend/packages/<name>/`. "Partial" means registered with `registerReactPartial` (a React island inside a Rails page, with props from Rails). "App" means `registerNavigatorApp` or `registerDataRouterApp` with jsonRoutes. File counts are .ts/.tsx files excluding tests.

### 2.1 Product-facing pages (detailed)

| Package | Kind / routes | What it renders | Data consumed |
|---|---|---|---|
| landing-pages (219 files, 116 tsx) | App, `landing-pages/landing-pages.ts`: `/contact-sales/thank-you`, `/enterprise/contact/thanks`, `/events/universe/recap`, `/features/ai/gitvault-app`, `/features/copilot/plans`, `/home`, `/security/plans`, `/contentful-lp-tests/boomtown` (throws on purpose to test error reporting), `*` → ShowPage (catch-all) | Marketing home and landing pages. Layouts: ContactSalesTemplate, F2Template, FreeFormTemplate, Universe23WaitlistTemplate. Built on swp-core, swp-flex-suite and brand-webgl | JSON route payload holding the raw Contentful response (`routes/ShowPage.tsx:5-6,39` uses swp-core `FlexTemplate` and `useContentfulData`). `isLoggedIn`/`hasOrganization` flags (`routes/home/_components/CtaGroup/CtaGroup.tsx:21`). Contact-sales POST to `/contact-sales` (`layouts/ContactSalesTemplate/components/Form/ContactSalesFormSwp.tsx:98`, `paths/path.ts:1476`). Mobile email handoff POST (`.../MobileEmailHandoff/MobileEmailHandoff.tsx:57`). Vendor tracking pixels (`lib/vendor-pixels/fire-vendor-pixel.ts:54`). Note: `/features/copilot/plans` and `/features/ai/gitvault-app` are Copilot marketing pages, which are out of scope |
| swp-core (308 files) | Library ("site web platform") | Marketing layouts, Contentful renderers, forms with Octocaptcha. Used by landing-pages, newsroom, resources and shell's marketing-header/footer/navigation (9 consumers) | Contentful form submit goes to an external `${marketingFormsApiHost}/forms/{id}/submissions` (`components/contentful/ContentfulForm/ContentfulForm.tsx:87`) |
| swp-flex-suite (106 files) | Library | Contentful "flex" section components for landing-pages (its only consumer) | Contentful payload |
| brand-core (7), brand-webgl (82) | Library | Brand accordion and IDE list. WebGL dither/divider/page effects | none (static) |
| brand-pages (3) | App `brand-pages/brand-pages.ts`: `/` | Scaffold only: `routes/Home.tsx` renders the heading "Home for brand-pages" and `payload.someField` | route payload `{someField}` |
| newsroom (20) | App `newsroom/newsroom.ts`: `/newsroom`, `/newsroom/press-releases`, `/newsroom/press-releases/:topic` | Newsroom home, category list and press release pages (Lede, FeaturedContent, TableOfContents, StatisticsGroup, Footnotes) | `contentfulRawJsonResponse` in the route payload (`routes/PressReleases/PressReleases.tsx:40`, `routes/Category/Category.tsx:40`) |
| resources (51) | App `resources/resources.ts`: `/resources/{articles,whitepapers,insights,research,use-cases}[/:slug][/confirmation]`, `/resources/:index/:resource`, `/partners/resources[/:resource]`, `/education/teachers/toolbox/resources[/:resource]` | Resource index and detail pages, whitepapers with a gated form and confirmation page | Contentful payload (`routes/IndexPage/IndexPage.tsx:10`, `routes/ResourceDetailsPage/ResourceDetailsPage.tsx:35`). Forms go through swp-core |
| docs (7) + docs-index (1) + docs-viewer (21) + marky (71) | App (data router) `docs/docs.ts`: `/writing` (list), `/writing/doc/:docId` (document), `/new/doc` (renders the DocsUnavailable placeholder) | Collaborative documents ("writing"): a paginated DataTable list with copy link and delete (docs-index). A real-time collaborative editor built on Yjs (docs-viewer) with the marky rich editor and anchored comment threads | List: GET `/writing?page=&per_page=10[&org=]` as the JSON main query (`docs/routes/writing-route.ts:6-24`). Doc: GET `/writing/doc/:id.json` returning `{document, owner, aliveChannel, content (base64 Yjs snapshot), threads, updates}` (`docs-viewer/types/document.ts:75-88`). DELETE `/writing/doc/:id.json` (`docs-index/docs-index.tsx:101`). POST `/writing/docs/:id/updates` (`docs-viewer/hooks/use-update-sender.ts:103`). POST `/writing/doc/:id/comments` (`docs-viewer/utils/routes.ts`, `hooks/use-create-comment-thread.ts:39`). Live updates via `useAlive(aliveChannel)` (`docs-viewer/hooks/use-document-live-updates.ts:22`). Avatars from `/user_avatars/:id` (`components/document-footer-chip.tsx:131`) |
| gitvault-importer (8) | App `gitvault-importer/gitvault-importer.ts`: `/:owner/:repo/import` | Repository import progress: ImportHeader, ProgressView, ErrorView, ImportStatusMessage | Route payload `{channel, status, failure_reason, error_details}` (`routes/ImportView.tsx:14-19`). Status updates pushed over alive with `useAlive(aliveChannel)` (`routes/ImportView.tsx:100`). Candidate for the repo area |
| demo-repo-tour (2) + flywheel-return-to-tour-element (1) | Partial `demo-repo-tour` | Guided step-by-step tour overlay on a demo repository, with an upgrade CTA. Progress stored in localStorage | Rails props `{tour_steps[{title,description,key,path,called_out_element_css_class}], upgrade_cta_path, referral_organization_id, repository_name}` (`DemoRepoTour.tsx:24-35`) |
| hovercards (6) | Library (attribute generator) | Builds `data-hovercard-type` / `data-hovercard-url` attributes. The popover itself is rendered from server HTML. 50 packages consume it | URL builders in `paths/path.ts`: `/users/{login}/hovercard` (:38), `/orgs/{org}/hovercard` (:46), `/hovercards?user_id=` (:48), `/advisories/cwes/{id}/hovercard` (:62), `/hovercards/integrations/{id}` (:118), plus commit (:473), issue (:943), team, discussion, project, security alert and others |
| user-feedback (1) | Library | "Give feedback" dialog with rating radio buttons and a textarea. Used by 8 packages (feedback-dialog, issue-viewer, memex, and Copilot packages) | None of its own: the caller passes `onSubmit` (`UserFeedback.tsx:51`) |
| feature-request (3) | Library | "Request this feature" button and state, used by web-commit-dialog and Copilot packages | `verifiedFetch(url, {method})` with a caller-supplied URL (`services/api.ts:3-15`) |
| education-schools-auto-complete (4) | Partial | Developer pack application: school autocomplete, application type (student / faculty), checks for 2FA, camera and distance from school | Rails props plus hidden form inputs (`HiddenInputs.tsx`). Used by `/work/decoded/packages/education_web/.../auto_complete_schools_helper_component.rb` |
| browser-geo-location (2) | Partial | Asks for browser geolocation for the education application | `navigator.geolocation` (`BrowserGeoLocation.tsx:26-28`) |
| webcam-upload (3) | Partial | Webcam capture or file upload of proof documents (720px, 1 MB max) | Writes into a form field. Used by `/work/decoded/packages/education_web/app/components/billing/settings/education/webcam_upload_component.rb` |
| education-overview-component-element (1) | Catalyst element | Reloads the page when the education benefits dialog closes | none |
| product-announcement (12) | Partial | Product announcement modal or banner | POST to a dismiss path (`components/ProductAnnouncement/ProductAnnouncement.tsx:241`) |
| in-product-targeting (26) | Library | IPM banners and nudges: banner-nudge-card, sidebar-nudge, merge-box-nudge-section, pull-request-sidebar-nudge, budget-threshold and Copilot banners | POST to dismiss paths, POST to CTA paths (`banner-nudge-card/BannerNudgeCard.tsx:148,172`) |
| growth-banner (1), growth-banner-partial (5), upsell-banner (1), sidebar-nudge (1), ipm-tip-notification (2), ipm-transactional-message-banner (2), ipm-telemetry (1), shared-checklist-component (4), task-component-element (1), shared-dismissal (1), shared-dismissal-ui (8) | Partials and elements | Growth and IPM banners, tips, onboarding checklists, onboarding task completion (`task-component-element.ts`: PATCH to `data-complete-task-url`, used by `/work/decoded/app/components/onboarding_tasks/task_component.rb`), dismiss buttons | Rails props plus dismiss POSTs |
| internal-api-insights (8) | Partial (staff only) | Staff performance panel: API timing clusters, flamegraphs | Fetches a flamegraph URL (`NameWithDetails.tsx:88,96`) |

### 2.2 Framework, routing, SSR, page lifecycle

| Name | Purpose | Notable endpoints / notes |
|---|---|---|
| react-core (90) | App and partial registry (`register-app.ts`, `register-partial.ts`), Navigator router, JsonRoute, error boundaries, SSR entries, `useRoutePayload` / `useAppPayload`, feature flags, title manager, scroll restoration | JsonRoute fetches the same web URL with `Accept: application/json` (`react-core/JsonRoute.tsx:39-41`) |
| react-router (31) | Router wrappers (react-router and TanStack adapters), `SoftNavOnlyLink` | |
| dynamic (4) | Dynamic chunk loading and SSR chunk collection | |
| data-router-error-helpers (1) | Turns repository data errors into route errors | |
| soft-nav (7), soft-navigate (1), turbo (10), is-hash-navigation (1), updatable-content (1), updatable-content-element (1), input-page-refresh-element (1) | Turbo/soft navigation state, events and stats. Page reload helpers | |
| ssr-shims (17), ssr-utils (4), client-env (2), runtime-environment (1), react-compiler-gates (1), react-profiling-mode (1), react-scan (1), alloy-entry (2) | SSR globals and shims, client env, bundler/runtime flags, React compiler gating, profiling, dev scanning, Rspack entry | |
| lazy-define (2), selector-observer (9), document-ready (1), scheduler (1), schedule-low-priority-update (1), yield-to-main (1), eventloop-tasks (1), noop (1), observable (1), react-observable (1), lru-map (1) | Lazy custom element definition, DOM observation, scheduling, small utilities | |
| service-worker (6), service-worker-connector (2) | Service worker with analytics/failbot and preloaded queries | |
| version-mismatch-detector (4), ui-version (1), client-version (1) | Toast when the deployed UI version changes | |
| react-sandbox (20), react-sandbox-future (34), react-sandbox-sidenav (1), react-core-examples (27), react-partial-example (2), react-partial-anchor-example (2), react-partial-anchor-element (1), sandbox-view (4), navigation-test (5), navigation-test-components (1), navigation-test-nav (2), navigation-tests (9), navigation-tests-other (4) | Internal dev and test apps | `/_react_sandbox[/relay,/filter,/fetch_test]`, `/_react_sandbox_future/...`, `/_react_core_examples`, `/_soft_navigation_tests[_other]` |

### 2.3 Data fetching and caching

| Name | Purpose | Notable endpoints / notes |
|---|---|---|
| verified-fetch (1), use-verified-fetch (1) | fetch wrapper that adds the standard headers and records the request id | headers from fetch-headers (`verified-fetch/verified-fetch.ts:24-31`). Reads `X-GITVAULT-Request-Id` |
| fetch-headers (1), fetch-nonce (1), fetch-overrides (1), fetch-patch (1), fetch-utils (1), recent-request-ids (1) | Default XHR headers (`X-Requested-With: XMLHttpRequest`, `X-GitVault-App-Type`, `fetch-headers/fetch-headers.ts:6-32`), nonces, patched fetch | |
| fetch-graphql (3), server-persisted-queries (1) | GraphQL client with persisted query ids | default base URL `/_graphql` (`fetch-graphql/fetch-graphql.ts:365`) |
| relay-environment (4), relay-route (2), relay-query-cache (11), relay-preloaded-query-boundary (1), relay-error-helpers (1), stale-cache-banner (1), optimistic-connection (8) | Relay environment (subscriptions over alive in `relay-environment/alive-subscription.ts:4-5`), route queries, query cache with circuit breaker, optimistic connection mutations (14 consumers, mostly issues) | GraphQL through fetch-graphql |
| react-query (2), react-query-persister (7), query-client (3), use-remote-data (1) | TanStack Query wrappers, protobuf-backed persister, `useLazyData` / `useMutation` hooks | |
| include-fragment (1), include-fragment-react (1), poll-include-fragment-element (1), rails-partial (1), remote-form (1), form-utils (2), parse-html (1) | Loading Rails HTML fragments and remote forms | |
| alive (4), alive-socket-channel (2), use-alive (2), use-invalidate-on-alive-update (1) | Live updates over a shared websocket run in a SharedWorker (`alive/alive.ts:70`). The session comes from `link[rel=shared-web-socket]` (`alive/alive.ts:33`). Subscriptions use signed channels (`use-alive/use-alive.ts:13`). 15 packages import alive or use-alive | websocket URL from the page `<link rel=shared-web-socket>` |
| dotcom-schema (26) | Generated protobuf message schemas and their hash registry (16 consumers) | |
| safe-storage (2), safe-indexed-db-storage (3), use-safe-storage (7), session-resume-helpers (1) | Guarded local/session/IndexedDB/cookie storage | |
| paths (4) | Central URL builder registry (`paths/path.ts`, about 1650 lines) | |
| js-yaml (1), md2html (1), semver-util (1), formatters (1), text (1), html-safe-nonce (1), error-serialization (1), assert-data-present (1), entity-validators (1), test-id-props (2), feature-flags (1), current-user (1), use-user (1), use-viewer-settings (1), use-csrf-token (1), use-sso (1) | Parsing and format utilities, feature flags, current user / viewer settings from page meta, CSRF token, SSO helpers | md2html is consumed by issue-body, commenting, pull-requests and gist-react |

### 2.4 Security and sanitization

| Name | Purpose |
|---|---|
| sanitize (8), safe-html (2), trusted-types (2), insert-before-patch (1), remove-child-patch (1) | DOMPurify-style sanitize configs, `VerifiedHTML` / `UnsafeHTML`, Trusted Types policies, DOM patch guards |

### 2.5 UI primitives and components

| Name | Purpose |
|---|---|
| layout-primitives (15), platform-patterns (24), three-panes-layout → reassigned, side-panel (2), docked-side-panel (3), sticky-sidebar (2), sticky-css (1), scroll-container (1), page-banner (1), control-group (10), disclosure (13), accordion (1), details-dialog (1), show-dialog-on-load-element (1), portal-tooltip (3), validation-error-popover (1), use-alert-tooltip (1) | Page layout and panels, collapsible sections, tooltips and dialogs |
| list-view (36, 38 consumers), nested-list-view (37), simple-list-view (16), list-filter-button (1), bulk-selector (4), select-all (1), panel-list (9), virtualizer (1), virtual-list-element (1), action-bar (9), action-list-items (1), action-menu-selector (2), experimental-action-list-element (1) | List and table views, selection, virtualization, action menus |
| filter (31, 36 consumers), filter-core (34), filter-picker (16), filter-query (4), filter-sort (2), fuzzy-filter (1), fuzzy-list-element (1), fuzzy-score (3), virtual-filter-input-element (1) | Filter bar (query parser and providers) and fuzzy matching |
| date-picker (17), date-picker-partial (2), color-picker (1), simple-select (5), input-label (1), input-demux-element (1), input-navigation-behavior (2), webcam-upload (see 2.1), document-dropzone-element (1), batch-upload (4), attachments (4), drag-and-drop (20), sortablejs (vendored), image-utils (1), animated-image-element (2) | Inputs, upload and drag-and-drop |
| inline-autocomplete (4), emoji-autocomplete (3), text-suggester-element (1), slash-command-expander-element (6), marked-text-element (1), math-renderer-element (2) | Editor autocomplete (emoji, slash commands) and math rendering. These are markdown editor infrastructure shared with issues and pulls |
| chart-card (20, 13 consumers), data-card (7), percentage-circle (1), progress-circle (1), count (1), ago (1), aria-label-date (1), stack-badge → reassigned, status-avatar (2), gitvault-avatar (1), circle-octicon (1), lazy-octicon (4), custom-icons (20), skeleton (1), error-with-retry (1), expand-button (1), copy-to-clipboard (4), copy (1), use-clipboard (1), confetti (1), toggle-toast (1), preview-card (1), resource-cards (2), unveil-container-element (1), context-region-element (4), tailwind (css), shared-workspace-components → reassigned | Charts and data cards, avatars, icons, loading and error states, copy buttons |
| ui-commands (15), hotkey (3) | Keyboard command registry and hotkeys |
| regex-tester-dialog, actor-list-editor, assignees, shared-single-select-components, shared-filter-providers → reassigned | |

### 2.6 Hooks (use-*)

All are one-file hooks: use-clipboard, use-container-breakpoint, use-debounce, use-disable-user-content-scrolling (+ allow-user-content-scrolling), use-dynamic-textarea-height, use-hide-footer, use-hover-popover, use-ignore-keyboard-actions-while-composing, use-is-mounted, use-is-platform, use-key-press, use-label-styles, use-link-interception (also intercepts hovercard clicks), use-media-query, use-memory-stats, use-multi-ref, use-named-color, use-observe-selector, use-online-status, use-prefers-reduced-motion, use-previous-value, use-resize-observer, use-return-focus, use-safe-async-callback, use-stable-callback, use-stable-random, use-sticky-header (4), use-synced-state, use-synthetic-change, use-tracking-ref, use-viewport, plus screen-size (3), get-scrollable-parent, get-locale, get-os, platform-toggle, onfocus, visible, has-interactions. (use-alive, use-remote-data, use-verified-fetch, use-csrf-token, use-sso, use-user, use-viewer-settings, use-analytics and use-web-vitals are listed under their categories.)

### 2.7 Analytics and telemetry

| Name | Purpose | Endpoint / notes |
|---|---|---|
| hydro-analytics (2), hydro-tracking (1), analytics-provider (2), analytics-overrides (1), use-analytics (1) | Hydro event tracking (`useClickAnalytics`) | context read from meta tags such as `meta[name=visitor-payload]` (`hydro-analytics/hydro-analytics.ts:56`) |
| microsoft-analytics (2, vendored `ms.analytics-web.js`), microsoft-analytics-element (1), microsoft-analytics-event-element (1), fullstory-capture-element (1), do-not-track (1), cohort-widget-element (1) | Third-party analytics with DNT handling. cohort-widget is a cohort counter widget (purpose likely staff only) | |
| datadog-rum (3) | Datadog RUM in a worker | `site: 'datadoghq.com'` plus a proxy URL (`datadog-rum/config.ts:5,22`) |
| failbot (3) | JS error reporting, HTTP error classification | |
| web-vitals (42), use-web-vitals (1), bundle-stats (1), cpu-bucket (1), cpu-cookie (1), api-insights-tracing (1), console-debug (1), browser-detection (2) | Core web vitals, rage/dead clicks, resource timing, CPU bucketing, request tracing hooks used by verified-fetch and fetch-graphql | telemetry URLs ending `/collect` or `/stats` are filtered out (`web-vitals/fetch-url-utils.ts:17`) |
| favicon (1), document-metadata (1), high-contrast-cookie (2), encryption → reassigned | Favicon state, document meta, high-contrast cookie | |

### 2.8 Accessibility

| Name | Purpose |
|---|---|
| aria-live (1), announce-live-element (1), announce-setting-status (1), screen-reader-heading (1), focus-visible (1), focus-hint-context (1), use-return-focus (hook), use-prefers-reduced-motion (hook) | Live-region announcements, screen-reader headings, focus helpers |

### 2.9 Misc product helpers

| Name | Purpose |
|---|---|
| share-button-form-submit-handler-element (1) | Submit handler for share buttons (kept for backward compatibility) |
| editor and markdown: text-expander → reassigned, upload-markdown-image → reassigned | |

## 3. web/src today

web/src has no routes, components or API calls for any product page in this area (`web/src/app/App.tsx:51-55` defines only `/signin`, `/repo/:id/:tab?` and `*`). The small infrastructure it does have partly stands in for legacy infrastructure packages:

| web/src file | Replaces (partially) | Notes |
|---|---|---|
| `web/src/api/client.ts:100-123` `ApiClient.get` | verified-fetch, fetch-headers, use-verified-fetch | GET only. Base `/api`, `Authorization: token` (:103), parses `X-RateLimit-*` (:32-41, :110-111), calls `onUnauthorized` on 401 (:116). No POST/PATCH/DELETE, no CSRF, no request ids |
| `web/src/app/ApiContext.tsx:16-64` `ApiProvider` / `useApi` | react-core providers, current-user / use-user | Token state from `session.ts` (sessionStorage), rate-limit state, redirect to `/signin` on 401 (:35) |
| `web/src/components/common.tsx:23-47` `AsyncState` / `useAsync` / `Async` | use-remote-data, react-query, include-fragment loading states | Plain effect-based loader. No caching, no mutations |
| `web/src/components/common.tsx:6` `ErrorBox` | error-with-retry, react-core ErrorBoundary | Shows the error only. No retry, no boundary |
| `web/src/app/theme.tsx:6-28` `ThemeToggle` | react-core use-color-modes, high-contrast-cookie | `data-color-mode` saved in localStorage |
| `web/src/app/paths.ts:1-18` | paths | Comment at :5 calls it a "Local stand-in for the legacy `@gitvault-ui/paths` package". Hash-route builders for repo tabs only |
| `web/src/legacy/shims/ScreenReaderHeading.tsx:1` | screen-reader-heading | "Local equivalent of the missing `@gitvault-ui/screen-reader-heading` package" |
| `web/src/legacy/shims/clsx.ts` | (npm clsx) | |
| `web/src/components/Icon.tsx` | lazy-octicon, circle-octicon | Fixed set of octicons |
| `web/src/main.tsx:12` `HashRouter` | react-core / react-router / soft-nav / turbo | Client-only hash routing. No SSR, no JSON routes |

Not present in web/src: analytics or telemetry, error reporting, alive/live updates, GraphQL or Relay, query caching, sanitization or safe HTML, markdown rendering, hovercards, avatars, hotkeys, list-view and filter components, date picker, a11y announcement helpers (beyond ScreenReaderHeading), service worker.

## 4. Missing

### 4.1 Product pages

| Page / feature | Would need (frontend) | Backend data | Rust status |
|---|---|---|---|
| Marketing and landing pages (landing-pages, swp-core, swp-flex-suite, brand-*, newsroom, resources, brand-pages) | Contentful renderers, marketing layouts, header and footer (shell), contact-sales and whitepaper forms with captcha | Contentful CMS JSON delivered through Rails JSON routes. POST `/contact-sales`. External marketing-forms API | **missing**: no CMS, marketing or contact-sales route in a route listing generated during the review These are probably not product requirements for the rewrite |
| Writing / collaborative docs (docs, docs-index, docs-viewer, marky) | Yjs editor (marky), comment threads, docked side panel, live updates | `/writing` list, `/writing/doc/:id.json` GET/DELETE, `/writing/docs/:id/updates` POST, `/writing/doc/:id/comments` POST, alive channel | **missing**: no writing/docs routes and no websocket in Rust (see 4.2) |
| Repo importer (gitvault-importer) | Progress and error views | import status, plus live status over alive | **missing**: no import route in routes.txt (grep "import" finds nothing) and no websocket. Polling a REST status endpoint would be the substitute |
| Demo repo tour | Tour overlay | tour steps (Rails props) | **missing** |
| Education (schools autocomplete, geo-location, webcam upload, overview) | Application forms | education_web Rails forms in `/work/decoded/packages/education_web` | **missing** |
| Banners and nudges (product-announcement, in-product-targeting, growth/upsell/sidebar-nudge, ipm-*, shared-dismissal, checklists, onboarding tasks) | Banner components plus dismiss calls | dismiss and CTA POST endpoints | **missing** |
| Hovercards | Popover component, hovercard attribute generator | Legacy endpoints return server HTML (`/users/{login}/hovercard` and others). A REST port could build cards from user/org/repo JSON: GET `/user` and `/user/{user_id}` (`crates/api/gitvault-api-accounts/src/lib.rs:94,96`), GET `/organizations/{organization_id}` (:105), reached via the `/users/{login}` and `/orgs/{org}` rewrites | users/orgs: **implemented in gitvault-api-accounts, not mounted** (gitvault-server/Cargo.toml has no gitvault-api-accounts dependency). Repo: **served** GET `/repositories/{id}` (`crates/api/gitvault-api/src/repos/mod.rs:74`). Issue/commit hovercards: commits **served** (`git_objects/mod.rs:72`); issues see the issues area. Hovercard-specific endpoints: **missing** |
| User feedback / feature request | Feedback dialog | Caller-supplied POST endpoints | **missing** |

### 4.2 Infrastructure a ported page would need

- **Write requests.** `web/src/api/client.ts` is GET only. Every interactive port needs POST/PATCH/DELETE plus error handling (legacy: verified-fetch). The Rust core serves writes (for example PATCH/DELETE `/repositories/{id}`, `repos/mod.rs:74`), so this gap is frontend only.
- **Live updates (alive).** Legacy uses a SharedWorker websocket (`alive/alive.ts:33,70`) for docs, the importer, group-settings, Relay subscriptions and 15 packages in total. Rust has **no websocket or SSE**: `grep -rniE 'websocket' /work/rust/crates --include=*.rs` returns 0 matches, and there is no `axum::extract::ws`, tungstenite or `Sse` use. Ports must poll or wait for a new transport. Status: **missing**.
- **GraphQL / Relay.** fetch-graphql posts to `/_graphql` (`fetch-graphql/fetch-graphql.ts:365`). Rust has no GraphQL route: `/graphql` appears only as a string in `crates/api/gitvault-api/src/platform/versioning.rs:28` and `platform/media_type.rs:27`. Status: **missing**. Ports must use REST.
- **JSON-route payloads.** Every App above reads `useRoutePayload()` from the Rails JSON route (`react-core/JsonRoute.tsx:39-41`). Rust serves none of these web URLs. Each page needs either REST endpoints or a new page-data API.
- **Markdown rendering.** md2html/marky render bodies on the client from server HTML. Rust has no `/markdown` endpoint, no markdown crate (no pulldown/comrak in any Cargo.toml) and no `body_html` field (grep finds nothing). Status: **missing**. web/src shows release bodies as plain text (`views/ReleasesView.tsx`).
- **Avatars.** Legacy uses `/user_avatars/:id` (docs-viewer) and gitvault-avatar. Rust user/org JSON carries `avatar_url` built from a configured avatars base (`crates/api/gitvault-api-accounts/src/memory.rs:86`, `crates/api/gitvault-api-activity/src/response.rs:9-10`). That crate is implemented but not mounted. Rust serves no avatar images.
- **Analytics and telemetry** (hydro, datadog, failbot, web-vitals): there are no Rust collector endpoints. These are probably not needed for parity.
- **Sanitized HTML** (sanitize/safe-html): needed as soon as any server-rendered HTML or markdown is shown.
- **Shared UI kits** (list-view, filter, date-picker, chart-card, data-card, layout-primitives): web/src has none of these. Ports of issues, pulls, actions, security and other areas will need them, and they are probably the first infrastructure worth porting.

## 5. Notes / reassignments

Reassigned out of "other" (25). Each is described only briefly:

| Package | → Area | Reason |
|---|---|---|
| api-insights | org | App on `/orgs/:org/insights/api[/users/:user[/actors/...]]`, `/installations/:id` (`api-insights/api-insights.ts`) |
| group-settings | org | App on `/organizations/:organization_id/[settings/]groups[/new,/:group_id]`, uses verifiedFetch suggestions and alive LiveBanner (`group-settings/group-settings.ts`, `components/LiveBanner.tsx:74`) |
| editor-actions-sidebar | actions | Workflow editor sidebar (`actions-sidebar.ts`, `data-workflow-editor-sidebar-url`) |
| encryption | actions | libsodium sealed-box encryption for secrets. Consumers include actions-secrets-variables-list (the others are Copilot BYOK, out of scope) |
| stack-badge | pulls | Stacked pull request badge and overlay (`StackBadge.tsx`), used by pull-requests |
| delete-configuration-dialog | security | Code scanning tool-status configuration delete (`/work/decoded/app/components/code_scanning/tool_status/delete_configuration_dialog_component.html.erb`) |
| sidebar-pinned-topics-element | dashboard | `/dashboard/pinned_topics` |
| three-panes-layout | issues | Only consumer is repo-issues-page-layout |
| assignees | issues | Assignee visuals for issue-create, issue-metadata, issue-viewer and pull-requests |
| shared-single-select-components | issues | Used by issue-fields-settings, issue-fields-shared, memex |
| shared-filter-providers | issues | Filter providers for issues, pulls, memex, saved-views |
| regex-tester-dialog | repo | Used by repos-rules and custom-properties-core |
| actor-list-editor | repo | Used by repos-rules (bypass actors) |
| upload-markdown-image | repo | Only consumer is file-attachment-editor |
| text-expander | repo | Only consumer is web-commit-dialog |
| shared-workspace-components | projects | Used by workbench (projects) and workspace-editor (out of scope) |
| ghcc-consent-element | shell | Cookie consent (imports cookie-consent) |
| emu-contribution-blocked-hint-element | shell | Account-switcher EMU hint (`/work/decoded/app/views/sessions/_account_switcher_emu_block_hint.html.erb`) |
| inline-security-checkup-notice-element | settings | `/work/decoded/app/views/settings/securities/_inline_security_checkup_notice.erb` |
| entity-lookup-element | enterprise-admin | stafftools billing generate_usages |
| showcase-health-check-element | enterprise-admin | stafftools explore showcase items |
| hypersight | out-of-scope | AI PR walkthrough at `/:user_id/:repository/pull/:id/walkthrough`. Calls `/chat/completions` and a search agent (`hypersight/utils/ai.ts:55`) |
| automation-form | out-of-scope | Agent automations and MCP config (`/agents/automations/...`) |
| metadata-suggestion-staffbar-component | out-of-scope | Copilot classifier agent call (`MetadataSuggestionStaffbarComponent.tsx:47`) |
| pacer | out-of-scope | UI kit used only by Copilot and agent packages |

Uncertain items:
- gitvault-importer is detailed here but could go to repo, since the import is a repository flow.
- docs/docs-viewer/marky ("writing") is a standalone collaborative-docs product. It is not obviously Copilot, so it stays here.
- in-product-targeting and product-announcement contain several Copilot banners. The packages themselves are generic IPM.
- `/features/copilot/plans` and `/features/ai/gitvault-app` landing routes are Copilot marketing (out of scope). The rest of landing-pages is in scope.
- optimistic-connection, md2html, inline-autocomplete, emoji-autocomplete, side-panel, date-picker and chart-card are mostly consumed by issues, pulls and security, but they are shared infrastructure, so they stay here.
- Purposes for some tiny packages (cohort-widget-element, cpu-bucket, cpu-cookie, platform-toggle, marked-text-element) are inferred from file names and are "likely".
