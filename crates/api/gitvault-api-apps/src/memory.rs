//! An in-memory [`AppsBackend`] for tests. Account and repository JSON are
//! short placeholders (`{"login":..,"id":..,"type":..}`,
//! `{"id":..,"name":..,"full_name":..}`); the real serializers live in
//! `gitvault-api`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::{ready, Future};
use std::pin::pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use serde_json::Value;

use gitvault_api::ApiConfig;
use gitvault_apps::memory::{MemAppStore, MemRepositoryDirectory, MemTokenStore};
use gitvault_apps::ports::{AppStore, RepoInfo};
use gitvault_apps::{
    AccessGrant, Account, AccountKind, AppService, Installation, InstallationId, Integration, IntegrationId,
    IntegrationVersion, RepositorySelection,
};
use gitvault_auth::TokenInfo;
use gitvault_core::auth::{AuthError, Authenticator, Principal};
use gitvault_core::{RepoId, StorageError};

use crate::{AppDetails, AppsBackend, AppsConfig, AppsDirectory};

/// Polls an in-memory (always ready) future.
fn now_ready<F: Future>(f: F) -> F::Output {
    match pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// `MemAppStore` plus what its port lacks: listing and deleting
/// installations.
#[derive(Default)]
pub struct MemApps {
    inner: MemAppStore,
    installations: Mutex<BTreeSet<InstallationId>>,
}

impl MemApps {
    pub fn inner(&self) -> &MemAppStore {
        &self.inner
    }
}

impl AppStore for MemApps {
    fn get_integration(&self, id: IntegrationId) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + '_ {
        self.inner.get_integration(id)
    }

    fn find_integration_by_client_id<'a>(
        &'a self,
        client_id: &'a str,
    ) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + 'a {
        self.inner.find_integration_by_client_id(client_id)
    }

    fn public_keys(&self, id: IntegrationId) -> impl Future<Output = Result<Vec<String>, StorageError>> + Send + '_ {
        self.inner.public_keys(id)
    }

    fn get_version(
        &self,
        id: IntegrationId,
        number: u32,
    ) -> impl Future<Output = Result<Option<IntegrationVersion>, StorageError>> + Send + '_ {
        self.inner.get_version(id, number)
    }

    fn get_installation(&self, id: InstallationId) -> impl Future<Output = Result<Option<Installation>, StorageError>> + Send + '_ {
        let live = self.installations.lock().unwrap().contains(&id);
        let found = if live { now_ready(self.inner.get_installation(id)) } else { Ok(None) };
        ready(found)
    }

    fn save_installation<'a>(&'a self, installation: &'a Installation) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let r = now_ready(self.inner.save_installation(installation));
        if r.is_ok() {
            self.installations.lock().unwrap().insert(installation.id);
        }
        ready(r)
    }
}

#[derive(Default)]
struct Facts {
    details: HashMap<IntegrationId, AppDetails>,
    times: HashMap<InstallationId, (i64, i64)>,
    accounts: HashMap<String, (Account, String)>,
    repos: HashMap<RepoId, RepoInfo>,
    members: HashSet<(u64, u64)>,
    /// (user, installation) pairs the user can access.
    access: HashSet<(u64, InstallationId)>,
    /// (user, repo) pairs the user can read.
    readable: HashSet<(u64, RepoId)>,
    token_apps: HashMap<u64, IntegrationId>,
    grants: HashMap<u64, AccessGrant>,
}

pub struct MemAppsBackend {
    pub service: AppService<MemApps, MemRepositoryDirectory, MemTokenStore>,
    pub config: AppsConfig,
    now: AtomicI64,
    facts: Mutex<Facts>,
}

impl MemAppsBackend {
    pub fn new(now: i64) -> Self {
        MemAppsBackend {
            service: AppService::new(MemApps::default(), MemRepositoryDirectory::new(), MemTokenStore::new()),
            config: AppsConfig {
                api: ApiConfig { api_base: "https://api.example.com".into(), docs_base: "https://docs.example.com".into() },
                web_base: "https://example.com".into(),
            },
            now: AtomicI64::new(now),
            facts: Mutex::new(Facts::default()),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.now.store(now, Ordering::SeqCst);
    }

    /// An app with its public key and latest version.
    pub fn put_app(&self, app: Integration, details: AppDetails, public_key_pem: &str, version: IntegrationVersion) {
        let store = self.service.apps.inner();
        store.add_public_key(app.id, public_key_pem);
        store.put_version(version);
        self.facts.lock().unwrap().details.insert(app.id, details);
        store.put_integration(app);
    }

    pub fn put_version(&self, version: IntegrationVersion) {
        self.service.apps.inner().put_version(version);
    }

    pub fn put_installation(&self, i: &Installation, created_at: i64) {
        now_ready(self.service.apps.save_installation(i)).expect("saved");
        self.facts.lock().unwrap().times.insert(i.id, (created_at, created_at));
    }

    pub fn put_account(&self, account: Account, login: &str) {
        self.facts.lock().unwrap().accounts.insert(login.to_ascii_lowercase(), (account, login.to_owned()));
    }

    pub fn put_repo(&self, repo: RepoInfo) {
        self.service.repos.put(repo.clone());
        self.facts.lock().unwrap().repos.insert(repo.id, repo);
    }

    pub fn add_member(&self, user: u64, org: u64) {
        self.facts.lock().unwrap().members.insert((user, org));
    }

    pub fn grant_installation_access(&self, user: u64, installation: InstallationId) {
        self.facts.lock().unwrap().access.insert((user, installation));
    }

    pub fn grant_repo_read(&self, user: u64, repo: RepoId) {
        self.facts.lock().unwrap().readable.insert((user, repo));
    }

    /// Records that user-to-server token `token_id` belongs to `app`.
    pub fn put_user_token_app(&self, token_id: u64, app: IntegrationId) {
        self.facts.lock().unwrap().token_apps.insert(token_id, app);
    }

    /// Records the grant behind `Principal::Installation` for its installation id.
    pub fn put_installation_grant(&self, grant: AccessGrant) {
        self.facts.lock().unwrap().grants.insert(grant.installation_id.0, grant);
    }

    fn all_installations(&self) -> Vec<Installation> {
        let ids: Vec<InstallationId> = self.service.apps.installations.lock().unwrap().iter().copied().collect();
        ids.into_iter().filter_map(|id| now_ready(self.service.apps.get_installation(id)).ok().flatten()).collect()
    }

    fn login_of(&self, a: Account) -> Option<String> {
        self.facts.lock().unwrap().accounts.values().find(|(acc, _)| *acc == a).map(|(_, l)| l.clone())
    }
}

/// Header fallback for routers mounted without the auth middleware: no
/// credential is anonymous, any credential is refused.
pub struct NoTokens;

impl Authenticator for NoTokens {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError> {
        match credential {
            None => Ok(Principal::Anonymous),
            Some(_) => Err(AuthError::BadCredentials),
        }
    }
}

fn kind_str(k: AccountKind) -> &'static str {
    match k {
        AccountKind::User => "User",
        AccountKind::Organization => "Organization",
        AccountKind::Business => "Enterprise",
    }
}

impl AppsDirectory for MemAppsBackend {
    fn app_by_slug(&self, slug: &str) -> Result<Option<Integration>, StorageError> {
        let ids: Vec<IntegrationId> = self.facts.lock().unwrap().details.keys().copied().collect();
        for id in ids {
            if let Some(app) = now_ready(self.service.apps.get_integration(id))? {
                if app.slug.eq_ignore_ascii_case(slug) {
                    return Ok(Some(app));
                }
            }
        }
        Ok(None)
    }

    fn app_details(&self, app: IntegrationId) -> Result<Option<AppDetails>, StorageError> {
        Ok(self.facts.lock().unwrap().details.get(&app).cloned())
    }

    fn installations_of(&self, app: IntegrationId) -> Result<Vec<Installation>, StorageError> {
        Ok(self.all_installations().into_iter().filter(|i| i.integration_id == app).collect())
    }

    fn installation_times(&self, id: InstallationId) -> Result<(i64, i64), StorageError> {
        Ok(self.facts.lock().unwrap().times.get(&id).copied().unwrap_or((0, 0)))
    }

    fn delete_installation(&self, id: InstallationId) -> Result<(), StorageError> {
        self.service.apps.installations.lock().unwrap().remove(&id);
        Ok(())
    }

    fn target_repository_ids(&self, target: Account) -> Result<Vec<RepoId>, StorageError> {
        let mut ids: Vec<RepoId> =
            self.facts.lock().unwrap().repos.values().filter(|r| r.owner == target).map(|r| r.id).collect();
        ids.sort();
        Ok(ids)
    }

    fn account_by_id(&self, id: u64) -> Result<Option<Account>, StorageError> {
        Ok(self
            .facts
            .lock()
            .unwrap()
            .accounts
            .values()
            .map(|(a, _)| *a)
            .find(|a| a.id == id && a.kind != AccountKind::Business))
    }

    fn account_by_login(&self, login: &str) -> Result<Option<Account>, StorageError> {
        Ok(self.facts.lock().unwrap().accounts.get(&login.to_ascii_lowercase()).map(|(a, _)| *a))
    }

    fn account_login(&self, account: Account) -> Result<Option<String>, StorageError> {
        Ok(self.login_of(account))
    }

    fn repo_by_name(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, StorageError> {
        let Some(owner) = self.account_by_login(owner)? else { return Ok(None) };
        Ok(self
            .facts
            .lock()
            .unwrap()
            .repos
            .values()
            .find(|r| r.owner == owner && r.name.eq_ignore_ascii_case(name))
            .cloned())
    }

    fn user_installations(&self, user: u64, app: IntegrationId) -> Result<Vec<Installation>, StorageError> {
        let access = self.facts.lock().unwrap().access.clone();
        Ok(self
            .installations_of(app)?
            .into_iter()
            .filter(|i| access.contains(&(user, i.id)))
            .collect())
    }

    fn can_access_installation(&self, user: u64, installation: &Installation) -> Result<bool, StorageError> {
        Ok(self.facts.lock().unwrap().access.contains(&(user, installation.id)))
    }

    fn user_installation_repository_ids(&self, user: u64, i: &Installation) -> Result<Vec<RepoId>, StorageError> {
        let ids = match &i.repository_selection {
            RepositorySelection::All => self.target_repository_ids(i.target)?,
            RepositorySelection::Selected(ids) => ids.iter().copied().collect(),
        };
        let f = self.facts.lock().unwrap();
        Ok(ids.into_iter().filter(|r| f.readable.contains(&(user, *r))).collect())
    }

    fn is_org_member(&self, user: u64, org: u64) -> Result<bool, StorageError> {
        Ok(self.facts.lock().unwrap().members.contains(&(user, org)))
    }

    fn account_json(&self, account: Account) -> Result<Option<String>, StorageError> {
        Ok(self.login_of(account).map(|login| {
            format!(
                "{{\"login\":{},\"id\":{},\"type\":\"{}\"}}",
                Value::from(login),
                account.id,
                kind_str(account.kind)
            )
        }))
    }

    fn owner_json(&self, owner: Account) -> Result<Option<String>, StorageError> {
        self.account_json(owner)
    }

    fn bot_json(&self, app: IntegrationId) -> Result<Option<String>, StorageError> {
        let slug = now_ready(self.service.apps.get_integration(app))?.map(|a| a.slug).unwrap_or_default();
        Ok(Some(format!("{{\"login\":{},\"type\":\"Bot\"}}", Value::from(format!("{slug}[bot]")))))
    }

    fn repository_json(&self, repo: RepoId, _viewer: Option<u64>, _custom: bool) -> Result<Option<String>, StorageError> {
        let Some(r) = self.facts.lock().unwrap().repos.get(&repo).cloned() else { return Ok(None) };
        let owner = self.login_of(r.owner).unwrap_or_default();
        Ok(Some(format!(
            "{{\"id\":{},\"name\":{},\"full_name\":{}}}",
            r.id.get(),
            Value::from(r.name.clone()),
            Value::from(format!("{owner}/{}", r.name))
        )))
    }
}

impl AppsBackend for MemAppsBackend {
    type Apps = MemApps;
    type Repos = MemRepositoryDirectory;
    type Tokens = MemTokenStore;
    type Directory = Self;
    type Authn = NoTokens;

    fn service(&self) -> &AppService<MemApps, MemRepositoryDirectory, MemTokenStore> {
        &self.service
    }
    fn directory(&self) -> &Self {
        self
    }
    fn authn(&self) -> &NoTokens {
        &NoTokens
    }
    fn config(&self) -> &AppsConfig {
        &self.config
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
    fn user_token_app(&self, token: &TokenInfo) -> Option<IntegrationId> {
        self.facts.lock().unwrap().token_apps.get(&token.token_id).copied()
    }
    fn installation_grant(&self, principal: &Principal) -> Option<AccessGrant> {
        match principal {
            Principal::Installation { installation_id, .. } => {
                self.facts.lock().unwrap().grants.get(installation_id).cloned()
            }
            _ => None,
        }
    }
}
