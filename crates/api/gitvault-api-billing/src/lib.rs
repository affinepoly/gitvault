//! Billing REST endpoints, ported from `app/api/billing.rb`.
//!
//! - The retired per-product endpoints (`/settings/billing/actions`,
//!   `packages`, `shared-storage` for users, organizations and
//!   enterprises): access-checked, then 410 with the legacy moved message
//!   (billing.rb:95-230).
//! - The enhanced billing usage reports (`/settings/billing/usage`,
//!   billing.rb:233-365).
//! - Organization budgets: list, get, create, update, delete
//!   (billing.rb:1714-2166, 2404-2496).
//!
//! Paths are the legacy internal ones (`/organizations/{id}`, `/user/{id}`,
//! `/enterprises/{id}`); the edge rewrites the public `/orgs/{org}` forms.
//!
//! [`BillingBackend`] supplies authentication, the [`BillingAuthorizer`]
//! port (legacy `control_access` abilities), account lookups
//! ([`BillingAccounts`]) and the usage and budget stores from
//! `gitvault-billing-usage`. [`memory::MemBillingBackend`] wires in-memory
//! adapters. Mount with `.merge(routes::<B>().with_state(backend))`.

mod handlers;
pub mod memory;
mod serial;

use std::future::Future;
use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_billing_usage::budget::RepoRef;
use gitvault_billing_usage::{BudgetStore, UsageStore};
use gitvault_core::auth::{Authenticator, Decision, Principal};

/// The usage domain whose stores [`BillingBackend`] names, for assemblies
/// that do not depend on it directly.
pub use gitvault_billing_usage;

/// The abilities the billing endpoints check (`control_access` names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BillingAction {
    /// `:read_user_plan`.
    ReadUserPlan,
    /// `:view_org_settings`.
    ViewOrgSettings,
    /// `:view_org_usage`.
    ViewOrgUsage,
    /// `:update_org`.
    UpdateOrg,
    /// `org_admin_or_billing_manager?` (billing.rb:1812).
    ManageOrgBilling,
    /// `:manage_business_billing`.
    ManageBusinessBilling,
    /// `:view_business_billing_with_fgp` / `read_enterprise_billing`.
    ViewBusinessBilling,
}

/// The account an ability is checked on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BillingResource {
    User(u64),
    Org(u64),
    Enterprise(u64),
}

/// Account-level authorization. A missing answer is a deny. Narrowing
/// credentials (tokens with grants, installations) must be answered for
/// the credential, not only for its user.
pub trait BillingAuthorizer: Send + Sync {
    fn decide(&self, principal: &Principal, action: BillingAction, resource: BillingResource) -> Decision;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserAccount {
    pub id: u64,
    pub login: String,
    /// Billing customer (`user.customer`).
    pub customer_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgAccount {
    pub id: u64,
    pub login: String,
    pub customer_id: Option<String>,
    /// `delegate_billing_to_business?`.
    pub delegate_billing_to_business: bool,
    /// The enterprise's customer when delegated (`org.business.customer_id`).
    pub business_customer_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnterpriseAccount {
    pub id: u64,
    pub slug: String,
    pub customer_id: String,
}

/// Account, repository and catalogue lookups.
pub trait BillingAccounts: Send + Sync {
    fn user(&self, id: u64) -> impl Future<Output = Option<UserAccount>> + Send + '_;
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Option<UserAccount>> + Send + 'a;
    fn org(&self, id: u64) -> impl Future<Output = Option<OrgAccount>> + Send + '_;
    fn enterprise(&self, id: u64) -> impl Future<Output = Option<EnterpriseAccount>> + Send + '_;
    fn org_member(&self, org_id: u64, user_id: u64) -> impl Future<Output = bool> + Send + '_;
    /// `org.find_repo_by_name`.
    fn org_repo<'a>(&'a self, org_id: u64, name: &'a str) -> impl Future<Output = Option<RepoRef>> + Send + 'a;
    /// `Repository.with_name_with_owner`.
    fn repo_by_nwo<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Option<RepoRef>> + Send + 'a;
    /// Repository names and organization logins for report items
    /// (`add_org_and_repo_name_to_response`, billing.rb:3238-3279).
    fn repo_name(&self, id: u64) -> impl Future<Output = Option<String>> + Send + '_;
    fn org_login(&self, id: u64) -> impl Future<Output = Option<String>> + Send + '_;
    /// Whether the enterprise customer has this cost center (billing.rb:291-305).
    fn cost_center_exists<'a>(&'a self, customer_id: &'a str, cost_center_id: &'a str) -> impl Future<Output = bool> + Send + 'a;
    /// Products and SKUs enabled for a customer (`Billing::ProductsDependency`).
    fn enabled_products<'a>(&'a self, customer_id: &'a str) -> impl Future<Output = (Vec<String>, Vec<String>)> + Send + 'a;
}

/// Everything the billing handlers need.
pub trait BillingBackend: Send + Sync + 'static {
    type Authn: Authenticator;
    type Authz: BillingAuthorizer;
    type Accounts: BillingAccounts;
    type Usage: UsageStore;
    type Budgets: BudgetStore;

    fn authn(&self) -> &Self::Authn;
    fn authz(&self) -> &Self::Authz;
    fn accounts(&self) -> &Self::Accounts;
    fn usage(&self) -> &Self::Usage;
    fn budgets(&self) -> &Self::Budgets;
    fn config(&self) -> &ApiConfig;
    fn now_unix(&self) -> u64;
}

/// The billing routes. Legacy operation ids in comments.
pub fn routes<B: BillingBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // billing/get-gitvault-actions-billing-{user,org,ghe}
        .route("/user/{id}/settings/billing/actions", get(moved_user::<B>))
        .route("/organizations/{id}/settings/billing/actions", get(moved_org::<B>))
        .route("/enterprises/{id}/settings/billing/actions", get(moved_enterprise::<B>))
        // billing/get-gitvault-packages-billing-{user,org,ghe}
        .route("/user/{id}/settings/billing/packages", get(moved_user::<B>))
        .route("/organizations/{id}/settings/billing/packages", get(moved_org::<B>))
        .route("/enterprises/{id}/settings/billing/packages", get(moved_enterprise::<B>))
        // billing/get-shared-storage-billing-{user,org,ghe}
        .route("/user/{id}/settings/billing/shared-storage", get(moved_user::<B>))
        .route("/organizations/{id}/settings/billing/shared-storage", get(moved_org::<B>))
        .route("/enterprises/{id}/settings/billing/shared-storage", get(moved_enterprise::<B>))
        // billing/get-gitvault-billing-usage-report-{user,org,ghe}
        .route("/user/{id}/settings/billing/usage", get(usage_user::<B>))
        .route("/organizations/{id}/settings/billing/usage", get(usage_org::<B>))
        .route("/enterprises/{id}/settings/billing/usage", get(usage_enterprise::<B>))
        // billing/get-all-budgets-org, billing/create-organization-budget
        .route("/organizations/{id}/settings/billing/budgets", get(list_budgets_org::<B>).post(create_budget_org::<B>))
        // billing/get-budget-org, billing/update-budget-org, billing/delete-budget-org
        .route(
            "/organizations/{id}/settings/billing/budgets/{budget_id}",
            get(get_budget_org::<B>).patch(update_budget_org::<B>).delete(delete_budget_org::<B>),
        )
}
