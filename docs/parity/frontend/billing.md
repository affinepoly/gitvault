# Billing and licensing — frontend coverage

## 1. Summary
- Legacy: 24 React packages (after reassignment). The core is `billing-app` (163 tsx): usage, premium request / AI usage, budgets, multi-user budgets, cost centers for user (`/settings/billing/...`), org (`/organizations/:organization/settings/billing/...`), enterprise (`/enterprises/:business/billing/...`) and stafftools. The rest are licensing partials on Rails pages, checkout/payment Catalyst elements and banners. Plans/upgrade, payment method and invoices pages are largely Rails ERB (controllers billing_settings, billing/, invoices, orgs/plan, orgs/seats, businesses/billing*).
- web/src coverage: **none** (0 routes, 0 components, 0 API calls).
- Backend: gitvault-api-billing implements usage reports (user/org/enterprise), org budgets CRUD and three "moved" endpoints; it is not mounted in gitvault-server. Cost centers, enterprise/user budgets, premium-request usage, invoices, payments, licensing/seats have no endpoint.

## 2. Legacy packages

Paths relative to /work/frontend/packages.

| Package | What it renders | Main components (tsx) | Data / API consumed |
|---|---|---|---|
| billing-app | Navigator app `billing-app`: OverviewPage, UsagePage, PremiumRequestsUsagePage, AIUsagePage, BudgetsPage, BudgetNewPage, BudgetEditPage, MultiUserBudgetsPage, CostCentersPage, CostCenterPage, CostCenterNewPage, CostCenterEditPage; stafftools: DiscountsPage, CreditsPage, InvoicesPage, ProductsPage, ProductDetailsPage, BillingJobsPage, AzureEmissionPage, ZuoraEmissionPage, ReconcileOrgTransferUsagesPage | 163 | **Routes** (billing-app/routes.ts; registered billing-app.ts:101-175): bases `/settings` (routes.ts:218), `/organizations/:organization/settings` (:163), `/enterprises/:business` (:96), `/stafftools/enterprises/:business` (:253), `/stafftools/users/:user` (:367), `/stafftools/billing` (:414); children `/billing` (overview), `/billing/usage`, `/billing/premium_requests_usage`, `/billing/ai_usage`, `/billing/budgets[/new\|/:budgetUUID/edit]`, `/billing/multi_user_budget/:budgetUUID`, `/billing/cost_centers[/new\|/:costCenterUUID[/edit]]`, stafftools `/billing/discounts`, `/credits`, `/invoices`, `/azure_emissions`, `/zuora_emission`. **Data endpoints** (routes.ts:24-35, :38-41, :49-58, :78-88): `/billing/usage_chart`, `/usage_table`, `/usage/repo`, `/usage/total`, `/net_usage`, `/copilot_usage_*`, `/budgets/:budgetUUID` (upsert), `/multi_user_budget`, `/cost_centers/:uuid[/team_membership_sync]`, `/enterprise_teams`, `/payment_history`, `/payment_information`, `/next_charge`, `/past_invoices`, `/settings/billing/invoices/:invoiceNumber[/payment_method]`, `/settings/billing/one_time_payment`; fetched via hooks/use-request.ts:31 verifiedFetchJSON, hooks/usage/use-total-usage-data.ts:44,67, services/*.ts (invoices.ts:11,19; billing_jobs.ts:9; azure_emissions.ts:7; zuora_emissions.ts:7; included-usage-notifications.ts:36). **GraphQL** (Relay, 9 files in components/pickers/, also fetch-graphql persisted in PaginatedPicker.tsx): OrgRepositoryPickerInitialQuery, OrgRepositoryPickerRecentQuery, OrgUserPickerQuery, OrganizationPickerInitialQuery, OrganizationPickerRecentQuery, PaginatedEnterpriseTeamPickerFetchedByIDQuery, PaginatedEnterpriseTeamPickerGraphqlQuery, PaginatedOrganizationPickerFetchedByIDQuery, PaginatedOrganizationPickerGraphqlQuery, PaginatedRepositoryPickerFetchedByIDQuery, PaginatedRepositoryPickerGraphqlQuery, RepositoryPickerInitialQuery, RepositoryPickerRecentQuery, UserPickerEnterpriseOwnersQuery, UserPickerInitialUsersByRoleQuery, UserPickerInitialUsersQuery, UserPickerSearchQuery, UserRepositoryPickerInitialQuery, UserRepositoryPickerRecentQuery (used by budget/cost-center scope pickers) |
| licensing-common | Shared licensing UI (seat change, price) | 23 | verifiedFetchJSON(`${basePath}/change_seats?seats=`), `${basePath}/seat_price?seats=` |
| licensing-advanced-security-overview | Advanced Security licensing card | 12 | verifiedFetchJSON(`${advancedSecuritySettingsPath}/subscriptions`), `/trials`, `/pending_subscription_item_changes/{id}` |
| licensing-code-quality-overview | Code Quality licensing card (views/orgs/settings/licensing/_code_quality_section.html.erb) | 3 | props |
| licensing-enterprise-overview | Enterprise licensing overview | 4 | verifiedFetchJSON(`${basePath}/pending_plan_changes/?cancel_seats=true`) |
| licensing-enterprise-cloud-details | Enterprise Cloud seats detail | 12 | props |
| licensing-enterprise-banners | Licensing banners | 1 | props |
| licensing-enterprise-server-overview / -server-instances | GHES licensing cards | 2 / 2 | props |
| licensing-volume-enterprise-server-licenses | Volume GHES licenses | 1 | props |
| metered-enterprise-server-licenses | Metered GHES licenses | 2 | verifiedFetch(`${meteredServerLicensesBaseUrl}/{reference_number}`) |
| licensify-licenses / licensify-product-enablements | Stafftools licenses (views/stafftools/billing/licenses/index.html.erb) / product enablement | 4 / 2 | props |
| linked-sku-select-element, licensing-apply-coupon-code-element | Catalyst elements on licensing/checkout forms | 0 | Rails forms |
| billing-checkout-element, billing-country-and-region-selection-element, business-shipping-information-element, business-use-billing-information-for-shipping-element | Catalyst elements for checkout / billing address forms | 0 | Rails forms |
| zuorajs | Zuora payment widget constants/helpers | 0 (.ts) | Zuora hosted payment page |
| ipm-budget-threshold-banner, ipm-tbb-setup-budget-banner, tbb-announcement-banner, trade-screening-status-banner | Banners (budget threshold, set up budget, token-based billing announcement, trade screening) | 1 each | props |

## 3. web/src today
None. No billing route (web/src/app/App.tsx:51-55), component or API call (web/src/api/client.ts).

## 4. Missing

| Page / feature | Components needed | Backend endpoints | Rust status |
|---|---|---|---|
| Billing overview (user/org/enterprise) | OverviewPage: current spend, usage cards, next charge, payment info | usage report + plan/next charge | usage: implemented in gitvault-api-billing, not mounted (lib.rs:151-153, handlers.rs:168, :186, :211); plan/next charge/payment info: missing |
| Usage page (charts, table, by repo, totals) | UsagePage, chart, usage table, filters | GET /user/{id}/settings/billing/usage, /organizations/{id}/settings/billing/usage, /enterprises/{id}/settings/billing/usage (year/month/day/hour, cost_center_id for enterprise) | implemented in gitvault-api-billing, not mounted (lib.rs:151-153; params handlers.rs:122, :222). Reached from public paths via rewrite UserSettings/OrganizationSettings/EnterpriseSettings (rules.rs:277-282, :470-472) |
| Legacy Actions / Packages / shared-storage billing | — | GET .../settings/billing/{actions,packages,shared-storage} | implemented, not mounted (lib.rs:139-149) but they only return a "moved" response pointing to the new usage API (handlers.rs:82-98) |
| Premium requests / AI usage | PremiumRequestsUsagePage, AIUsagePage | premium request usage | missing (Copilot-related; likely out of scope) |
| Budgets (org) | BudgetsPage, BudgetNewPage, BudgetEditPage, scope pickers | GET,POST /organizations/{id}/settings/billing/budgets; GET,PATCH,DELETE .../budgets/{budget_id} | implemented in gitvault-api-billing, not mounted (lib.rs:155, :157; handlers.rs:256-444) |
| Budgets (user, enterprise), multi-user budgets | same + MultiUserBudgetsPage | user/enterprise budgets | missing |
| Budget scope pickers (org/repo/user/enterprise-team) | pickers (legacy use GraphQL queries listed above) | REST lists: GET /organizations/{id}/repos (**served**, repos/mod.rs:86), GET /user/{user_id}/repos (**served**, :84), org members (accounts lib.rs:107, not mounted); no GraphQL endpoint exists in Rust | partial |
| Cost centers | CostCentersPage, CostCenterPage, forms, team sync | cost center CRUD | missing (gitvault-api-billing only checks `cost_center_id` exists, handlers.rs:222-225) |
| Licensing / seats (enterprise cloud, GHES, Advanced Security, Code Quality) | licensing-* ports | seats, seat price, pending plan changes, subscriptions | missing |
| Plans, upgrade, checkout, payment method, invoices, payment history, one-time payment | checkout forms, Zuora widget, invoice list | Rails only | missing |
| Stafftools billing (discounts, credits, invoices, products, billing jobs, emissions) | stafftools pages | Rails only | missing |
| Banners (budget threshold, trade screening) | banners | budget/usage state, trade status | missing |

## 5. Notes / reassignments
- Moved OUT to out-of-scope (Copilot): licensing-copilot-details, licensing-copilot-overview, licensing-copilot-standalone-licenses. billing-app also contains Copilot/models routes (routes.ts:12-21, COPILOT_* and MODELS_*) that are out of scope.
- Moved OUT to other: subscription (a generic TC39-style Subscription class, subscription/*.ts:1-15, not billing).
- web/LEGACY_MAP.md:75 lists billing as "out of scope" for the new UI (planning claim).
- The budgets endpoints in Rust exist for organizations only; the legacy UI uses UUID-addressed budgets across user/org/enterprise scopes, so a port would need more backend work even after mounting.
