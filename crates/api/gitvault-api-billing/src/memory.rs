//! In-memory backend: accounts, an explicit allow-list authorizer, and the
//! in-memory usage and budget stores.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use gitvault_api::ApiConfig;
use gitvault_billing_usage::budget::RepoRef;
use gitvault_billing_usage::{MemBudgets, MemUsage};
use gitvault_core::auth::{Decision, Principal};
use gitvault_core::memory::MemTokens;

use crate::{
    BillingAccounts, BillingAction, BillingAuthorizer, BillingBackend, BillingResource, EnterpriseAccount, OrgAccount,
    UserAccount,
};

/// Allows exactly the listed (principal, action, resource) triples.
///
/// Users with a non-narrowing credential are matched by user id. A
/// narrowing credential (token grant) is denied unless the triple is also
/// granted to that token's user through [`MemBillingAuthz::allow_credential`]
/// (credentials only narrow). Installations are matched by installation id
/// through [`MemBillingAuthz::allow_installation`].
#[derive(Default)]
pub struct MemBillingAuthz {
    users: Mutex<HashSet<(u64, BillingAction, BillingResource)>>,
    credentials: Mutex<HashSet<(u64, BillingAction, BillingResource)>>,
    installations: Mutex<HashSet<(u64, BillingAction, BillingResource)>>,
}

impl MemBillingAuthz {
    pub fn allow(&self, user: u64, action: BillingAction, resource: BillingResource) {
        self.users.lock().unwrap().insert((user, action, resource));
    }
    pub fn allow_credential(&self, user: u64, action: BillingAction, resource: BillingResource) {
        self.credentials.lock().unwrap().insert((user, action, resource));
    }
    pub fn allow_installation(&self, installation: u64, action: BillingAction, resource: BillingResource) {
        self.installations.lock().unwrap().insert((installation, action, resource));
    }
}

impl BillingAuthorizer for MemBillingAuthz {
    fn decide(&self, p: &Principal, action: BillingAction, resource: BillingResource) -> Decision {
        let ok = match p {
            Principal::Anonymous => false,
            Principal::Installation { installation_id, .. } => {
                self.installations.lock().unwrap().contains(&(*installation_id, action, resource))
            }
            Principal::Actor { id, .. } => {
                let user = self.users.lock().unwrap().contains(&(*id, action, resource));
                user && (p.grant().is_none() || self.credentials.lock().unwrap().contains(&(*id, action, resource)))
            }
        };
        if ok {
            Decision::Allow
        } else {
            Decision::Deny
        }
    }
}

#[derive(Default)]
pub struct MemAccounts {
    pub users: Mutex<Vec<UserAccount>>,
    pub orgs: Mutex<Vec<OrgAccount>>,
    pub enterprises: Mutex<Vec<EnterpriseAccount>>,
    pub members: Mutex<HashSet<(u64, u64)>>,
    /// Repositories with their owner login.
    pub repos: Mutex<Vec<(RepoRef, String)>>,
    pub cost_centers: Mutex<HashSet<(String, String)>>,
    pub products: Mutex<HashMap<String, ProductLists>>,
}

impl MemAccounts {
    pub fn add_user(&self, u: UserAccount) {
        self.users.lock().unwrap().push(u);
    }
    pub fn add_org(&self, o: OrgAccount) {
        self.orgs.lock().unwrap().push(o);
    }
    pub fn add_enterprise(&self, e: EnterpriseAccount) {
        self.enterprises.lock().unwrap().push(e);
    }
    pub fn add_member(&self, org: u64, user: u64) {
        self.members.lock().unwrap().insert((org, user));
    }
    pub fn add_repo(&self, repo: RepoRef, owner_login: &str) {
        self.repos.lock().unwrap().push((repo, owner_login.to_owned()));
    }
    pub fn add_cost_center(&self, customer: &str, id: &str) {
        self.cost_centers.lock().unwrap().insert((customer.to_owned(), id.to_owned()));
    }
    pub fn set_products(&self, customer: &str, products: &[&str], skus: &[&str]) {
        let v = |s: &[&str]| s.iter().map(|x| (*x).to_owned()).collect();
        self.products.lock().unwrap().insert(customer.to_owned(), (v(products), v(skus)));
    }
}

impl BillingAccounts for MemAccounts {
    fn user(&self, id: u64) -> impl Future<Output = Option<UserAccount>> + Send + '_ {
        ready(self.users.lock().unwrap().iter().find(|u| u.id == id).cloned())
    }
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Option<UserAccount>> + Send + 'a {
        ready(self.users.lock().unwrap().iter().find(|u| u.login.eq_ignore_ascii_case(login)).cloned())
    }
    fn org(&self, id: u64) -> impl Future<Output = Option<OrgAccount>> + Send + '_ {
        ready(self.orgs.lock().unwrap().iter().find(|o| o.id == id).cloned())
    }
    fn enterprise(&self, id: u64) -> impl Future<Output = Option<EnterpriseAccount>> + Send + '_ {
        ready(self.enterprises.lock().unwrap().iter().find(|e| e.id == id).cloned())
    }
    fn org_member(&self, org_id: u64, user_id: u64) -> impl Future<Output = bool> + Send + '_ {
        ready(self.members.lock().unwrap().contains(&(org_id, user_id)))
    }
    fn org_repo<'a>(&'a self, org_id: u64, name: &'a str) -> impl Future<Output = Option<RepoRef>> + Send + 'a {
        ready(
            self.repos
                .lock()
                .unwrap()
                .iter()
                .find(|(r, _)| r.owner_id == org_id && r.name.eq_ignore_ascii_case(name))
                .map(|(r, _)| r.clone()),
        )
    }
    fn repo_by_nwo<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Option<RepoRef>> + Send + 'a {
        ready(
            self.repos
                .lock()
                .unwrap()
                .iter()
                .find(|(r, owner)| format!("{owner}/{}", r.name).eq_ignore_ascii_case(nwo))
                .map(|(r, _)| r.clone()),
        )
    }
    fn repo_name(&self, id: u64) -> impl Future<Output = Option<String>> + Send + '_ {
        ready(self.repos.lock().unwrap().iter().find(|(r, _)| r.id == id).map(|(r, _)| r.name.clone()))
    }
    fn org_login(&self, id: u64) -> impl Future<Output = Option<String>> + Send + '_ {
        ready(self.orgs.lock().unwrap().iter().find(|o| o.id == id).map(|o| o.login.clone()))
    }
    fn cost_center_exists<'a>(&'a self, customer_id: &'a str, cost_center_id: &'a str) -> impl Future<Output = bool> + Send + 'a {
        ready(self.cost_centers.lock().unwrap().contains(&(customer_id.to_owned(), cost_center_id.to_owned())))
    }
    fn enabled_products<'a>(&'a self, customer_id: &'a str) -> impl Future<Output = (Vec<String>, Vec<String>)> + Send + 'a {
        ready(self.products.lock().unwrap().get(customer_id).cloned().unwrap_or_default())
    }
}

/// Enabled products and SKUs.
pub type ProductLists = (Vec<String>, Vec<String>);

/// A backend over in-memory adapters, for tests and local runs.
pub struct MemBillingBackend {
    pub authn: MemTokens,
    pub authz: MemBillingAuthz,
    pub accounts: MemAccounts,
    pub usage: MemUsage,
    pub budgets: MemBudgets,
    pub config: ApiConfig,
    pub now: AtomicU64,
}

impl MemBillingBackend {
    pub fn new(config: ApiConfig, now_unix: u64) -> Self {
        Self {
            authn: MemTokens::default(),
            authz: MemBillingAuthz::default(),
            accounts: MemAccounts::default(),
            usage: MemUsage::new(),
            budgets: MemBudgets::new(),
            config,
            now: AtomicU64::new(now_unix),
        }
    }
}

impl BillingBackend for MemBillingBackend {
    type Authn = MemTokens;
    type Authz = MemBillingAuthz;
    type Accounts = MemAccounts;
    type Usage = MemUsage;
    type Budgets = MemBudgets;

    fn authn(&self) -> &MemTokens {
        &self.authn
    }
    fn authz(&self) -> &MemBillingAuthz {
        &self.authz
    }
    fn accounts(&self) -> &MemAccounts {
        &self.accounts
    }
    fn usage(&self) -> &MemUsage {
        &self.usage
    }
    fn budgets(&self) -> &MemBudgets {
        &self.budgets
    }
    fn config(&self) -> &ApiConfig {
        &self.config
    }
    fn now_unix(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}
