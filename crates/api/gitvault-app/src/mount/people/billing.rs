//! `gitvault-api-billing`: the retired per-product endpoints (410), usage
//! reports and organization budgets.
//!
//! Accounts are the core accounts, organization membership and ownership
//! the core `AnyOrgs`, repositories the core repository store; usage
//! and budgets are in memory here. Billing customers, cost centers and
//! enabled products are not modelled: accounts have no customer, and
//! enterprises are not found (their billing needs a customer id).
//!
//! `control_access` ([`BillingAuthz`]): the user themself for
//! `read_user_plan`, an organization owner for the organization abilities
//! (billing managers are not modelled), never for enterprises; a token
//! needs the verb's account scope (`user` / `plan: read` for the user plan,
//! `admin:org` or `repo` / `organization_administration` for the
//! organization abilities). Installations are refused (their user layer,
//! the bot, owns nothing).

use gitvault_api::stores::AnyTokens;
use std::future::{ready, Future};
use std::sync::Arc;

use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_billing_usage::budget::RepoRef;
use gitvault_billing_usage::{MemBudgets, MemUsage};
use gitvault_api_billing::{
    BillingAccounts, BillingAction, BillingAuthorizer, BillingBackend, BillingResource, EnterpriseAccount, OrgAccount,
    UserAccount,
};
use gitvault_auth::TokenAuthenticator;
use gitvault_core::auth::{account, AccountFacts, AccountScope, Decision, Principal};
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_repos::model::{AccountKind, Repository};
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::users::now_ready;
use crate::state::{Core, Full};

pub struct Stores {
    pub authz: BillingAuthz,
    pub accounts: BillingPeople,
    pub usage: MemUsage,
    pub budgets: MemBudgets,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            authz: BillingAuthz(core.clone()),
            accounts: BillingPeople(core.clone()),
            usage: MemUsage::new(),
            budgets: MemBudgets::new(),
        }
    }
}

fn org_of(core: &Core, id: u64) -> Option<Organization> {
    now_ready(core.orgs.get_org(OrgId(id)))?.ok()
}

/// See the module docs.
pub struct BillingAuthz(Arc<Core>);

impl BillingAuthorizer for BillingAuthz {
    fn decide(&self, p: &Principal, action: BillingAction, resource: BillingResource) -> Decision {
        let Some(id) = p.person_id() else { return Decision::Deny };
        let owner = |org: u64| org_of(&self.0, org).is_some_and(|o| o.member_role(UserId(id)) == Some(MemberRole::Owner));
        let scoped = |scope: &AccountScope, account: AccountFacts| p.has_account_scope(scope, &account);
        let org_scope = |action| match action {
            BillingAction::ViewOrgSettings => Some(&account::VIEW_ORG_SETTINGS),
            BillingAction::ViewOrgUsage => Some(&account::VIEW_ORG_USAGE),
            // `org_admin_or_billing_manager?` (billing.rb:1812) is checked
            // with `update_org`'s roles.
            BillingAction::UpdateOrg | BillingAction::ManageOrgBilling => Some(&account::UPDATE_ORG),
            _ => None,
        };
        let ok = match (action, resource) {
            (BillingAction::ReadUserPlan, BillingResource::User(u)) => {
                u == id && scoped(&account::READ_USER_PLAN, AccountFacts { id: u, is_org: false })
            }
            (a, BillingResource::Org(o)) => match org_scope(a) {
                Some(scope) => owner(o) && scoped(scope, AccountFacts { id: o, is_org: true }),
                None => false,
            },
            _ => false,
        };
        if ok {
            Decision::Allow
        } else {
            Decision::Deny
        }
    }
}

/// Account and repository lookups over the core stores.
pub struct BillingPeople(Arc<Core>);

fn repo_ref(r: Repository) -> RepoRef {
    RepoRef { id: r.id.get(), name: r.name, owner_id: r.owner_id, owner_is_org: r.owner_kind == AccountKind::Organization }
}

impl BillingPeople {
    fn user_now(&self, a: Option<gitvault_repos::model::Account>) -> Option<UserAccount> {
        a.filter(|a| a.kind == AccountKind::User).map(|a| UserAccount { id: a.id, login: a.login, customer_id: None })
    }
}

impl BillingAccounts for BillingPeople {
    fn user(&self, id: u64) -> impl Future<Output = Option<UserAccount>> + Send + '_ {
        ready(self.user_now(self.0.accounts.by_id(id)))
    }
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Option<UserAccount>> + Send + 'a {
        ready(self.user_now(self.0.accounts.by_login(login)))
    }
    fn org(&self, id: u64) -> impl Future<Output = Option<OrgAccount>> + Send + '_ {
        let org = self.0.accounts.by_id(id).filter(|a| a.kind == AccountKind::Organization).map(|a| OrgAccount {
            id: a.id,
            login: a.login,
            customer_id: None,
            delegate_billing_to_business: false,
            business_customer_id: None,
        });
        ready(org)
    }
    fn enterprise(&self, _id: u64) -> impl Future<Output = Option<EnterpriseAccount>> + Send + '_ {
        ready(None)
    }
    fn org_member(&self, org_id: u64, user_id: u64) -> impl Future<Output = bool> + Send + '_ {
        ready(org_of(&self.0, org_id).is_some_and(|o| o.member_role(UserId(user_id)).is_some()))
    }
    async fn org_repo<'a>(&'a self, org_id: u64, name: &'a str) -> Option<RepoRef> {
        self.0.repos.find_by_name(org_id, name).await.ok().flatten().map(repo_ref)
    }
    async fn repo_by_nwo<'a>(&'a self, nwo: &'a str) -> Option<RepoRef> {
        let (owner, name) = nwo.split_once('/')?;
        let owner = self.0.accounts.by_login(owner)?;
        self.0.repos.find_by_name(owner.id, name).await.ok().flatten().map(repo_ref)
    }
    async fn repo_name(&self, id: u64) -> Option<String> {
        let id = gitvault_core::RepoId::new(id)?;
        self.0.repos.get(id).await.ok().flatten().map(|r| r.name)
    }
    fn org_login(&self, id: u64) -> impl Future<Output = Option<String>> + Send + '_ {
        ready(self.0.accounts.by_id(id).filter(|a| a.kind == AccountKind::Organization).map(|a| a.login))
    }
    fn cost_center_exists<'a>(&'a self, _customer_id: &'a str, _cost_center_id: &'a str) -> impl Future<Output = bool> + Send + 'a {
        ready(false)
    }
    fn enabled_products<'a>(&'a self, _customer_id: &'a str) -> impl Future<Output = (Vec<String>, Vec<String>)> + Send + 'a {
        ready((Vec::new(), Vec::new()))
    }
}

impl BillingBackend for Full {
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = BillingAuthz;
    type Accounts = BillingPeople;
    type Usage = MemUsage;
    type Budgets = MemBudgets;

    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &BillingAuthz {
        &self.people.billing.authz
    }
    fn accounts(&self) -> &BillingPeople {
        &self.people.billing.accounts
    }
    fn usage(&self) -> &MemUsage {
        &self.people.billing.usage
    }
    fn budgets(&self) -> &MemBudgets {
        &self.people.billing.budgets
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn now_unix(&self) -> u64 {
        Full::now(self).max(0) as u64
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_billing::routes::<Full>()
}
