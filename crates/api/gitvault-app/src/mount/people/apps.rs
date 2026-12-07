//! `gitvault-api-apps`: GitVault App endpoints (JWT-authenticated
//! `/app/...` routes, which skip the auth middleware through
//! [`gitvault_api_apps::is_jwt_route`]; `/apps/{slug}`; installation
//! repositories for users and installations).
//!
//! Wiring: accounts are the core accounts (bodies: accounts' `user_hash` /
//! `simple_user_hash`), organization membership the core `AnyOrgs`,
//! repositories the core repository store (bodies: `gitvault_api`'s
//! `repository_hash`, permissions from the core grants), authentication the
//! core token authenticator. Apps, installations and installation tokens
//! are in memory here ([`AppRegistry`]); nothing registers an app through
//! the API (legacy does it on the web).
//!
//! Gaps (all fail closed):
//! - installation tokens issued here do not authenticate other routes: the
//!   core authenticator does not know installation tokens, so no
//!   `Principal::Installation` exists and [`AppsBackend::installation_grant`]
//!   answers `None`;
//! - the core token store does not record which app a user-to-server token
//!   belongs to, so [`AppsBackend::user_token_app`] answers `None`;
//! - `can_access_installation?`: the installation's target user, or an
//!   owner of its target organization (legacy also admits members through
//!   repository access);
//! - enterprises are not modelled: an installation on one has no account.

use gitvault_api::stores::{AnyRepos, AnyTokens};
use std::collections::{BTreeSet, HashMap};
use std::future::{ready, Future};
use std::sync::{Arc, Mutex};

use axum::Router;

use gitvault_api::repos::body::{repository_hash, repository_with_custom_properties_hash, HashOptions};
use gitvault_api::repos::ReposConfig;
use gitvault_api::ApiConfig;
use gitvault_api::app::RepoAbilities;
use gitvault_api_accounts::{simple_user, user_hash, AccountDetails, UserOpts, UserView};
use gitvault_apps::memory::{MemAppStore, MemTokenStore as MemInstallationTokens};
use gitvault_apps::ports::{AppStore, RepoInfo, RepositoryDirectory};
use gitvault_apps::{
    AccessGrant, Account, AccountKind, AppService, Installation, InstallationId, Integration, IntegrationId,
    IntegrationVersion, RepositorySelection,
};
use gitvault_api_apps::{AppDetails, AppsBackend, AppsConfig, AppsDirectory};
use gitvault_auth::{TokenAuthenticator, TokenInfo};
use gitvault_authz::effective_permission;
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::{RepoId, StorageError};
use gitvault_orgs::{MemberRole, OrgId, OrgStore, UserId};
use gitvault_repos::model::{AccountKind as CoreKind, Repository, Visibility};
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::accounts::Details;
use super::users::{now_ready, CoreUsers};
use crate::state::{Core, Full};

pub type Service = AppService<AppRegistry, CoreRepos, MemInstallationTokens>;

pub struct Stores {
    pub service: Service,
    pub directory: AppsPeople,
    pub config: AppsConfig,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores) -> Self {
        let registry = AppRegistry::default();
        Self {
            directory: AppsPeople {
                core: core.clone(),
                users: accounts.users.store.clone(),
                details: accounts.details.clone(),
                abilities: RepoAbilities { repos: core.repos.clone(), abilities: core.abilities.clone() },
                urls: accounts.config.urls.clone(),
                registry: registry.handle(),
            },
            service: AppService::new(registry, CoreRepos(core.clone()), MemInstallationTokens::new()),
            config: AppsConfig {
                api: ApiConfig { api_base: core.config.api_base.clone(), docs_base: core.config.docs_base.clone() },
                web_base: core.config.web_base.clone(),
            },
        }
    }
}

/// Facts about apps the domain store does not keep. Shared by the
/// registry (the service's store) and the directory.
#[derive(Default)]
struct RegistryFacts {
    details: HashMap<IntegrationId, AppDetails>,
    /// Live installations with `(created_at, updated_at)`.
    installations: HashMap<InstallationId, (i64, i64)>,
}

/// The domain's `MemAppStore`, plus what its port lacks: listing apps and
/// installations, deleting installations, timestamps.
#[derive(Default)]
pub struct AppRegistry {
    inner: Arc<MemAppStore>,
    facts: Arc<Mutex<RegistryFacts>>,
}

impl AppRegistry {
    fn handle(&self) -> AppRegistry {
        AppRegistry { inner: self.inner.clone(), facts: self.facts.clone() }
    }

    /// Registers an app with its public key and latest version.
    pub fn put_app(&self, app: Integration, details: AppDetails, public_key_pem: &str, version: IntegrationVersion) {
        self.inner.add_public_key(app.id, public_key_pem);
        self.inner.put_version(version);
        self.facts.lock().unwrap().details.insert(app.id, details);
        self.inner.put_integration(app);
    }

    /// Stores an installation created at `created_at`.
    pub fn put_installation(&self, i: &Installation, created_at: i64) -> Result<(), StorageError> {
        now_ready(self.inner.save_installation(i)).unwrap_or(Err(StorageError::Unavailable))?;
        self.facts.lock().unwrap().installations.insert(i.id, (created_at, created_at));
        Ok(())
    }

    /// Every live installation.
    pub fn all_installations(&self) -> Vec<Installation> {
        let ids: BTreeSet<InstallationId> = self.facts.lock().unwrap().installations.keys().copied().collect();
        ids.into_iter().filter_map(|id| now_ready(self.inner.get_installation(id))?.ok()?).collect()
    }
}

impl AppStore for AppRegistry {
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
        let live = self.facts.lock().unwrap().installations.contains_key(&id);
        let found = if live { now_ready(self.inner.get_installation(id)).unwrap_or(Err(StorageError::Unavailable)) } else { Ok(None) };
        ready(found)
    }

    fn save_installation<'a>(&'a self, installation: &'a Installation) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let r = now_ready(self.inner.save_installation(installation)).unwrap_or(Err(StorageError::Unavailable));
        if r.is_ok() {
            self.facts.lock().unwrap().installations.entry(installation.id).or_insert((0, 0));
        }
        ready(r)
    }
}

fn apps_account(kind: CoreKind, id: u64) -> Account {
    match kind {
        CoreKind::User => Account::user(id),
        CoreKind::Organization => Account::org(id),
    }
}

fn repo_info(r: &Repository) -> RepoInfo {
    RepoInfo {
        id: r.id,
        owner: apps_account(r.owner_kind, r.owner_id),
        name: r.name.clone(),
        public: r.visibility == Visibility::Public,
    }
}

/// The service's repository port over the core repository store.
pub struct CoreRepos(Arc<Core>);

impl RepositoryDirectory for CoreRepos {
    async fn get_repo(&self, id: RepoId) -> Result<Option<RepoInfo>, StorageError> {
        let r = self.0.repos.get(id).await.map_err(|e| StorageError::Other(format!("{e:?}")))?;
        Ok(r.filter(|r| r.active).as_ref().map(repo_info))
    }

    async fn find_by_names<'a>(&'a self, owner: Account, names: &'a [String]) -> Result<Vec<RepoInfo>, StorageError> {
        if owner.kind == AccountKind::Business {
            return Ok(Vec::new());
        }
        let all = self.0.repos.list_by_owner(owner.id).await.map_err(|e| StorageError::Other(format!("{e:?}")))?;
        Ok(all.iter().filter(|r| names.iter().any(|n| n.eq_ignore_ascii_case(&r.name))).map(repo_info).collect())
    }
}

/// The directory: apps from the registry, people and repositories from
/// the core stores.
pub struct AppsPeople {
    core: Arc<Core>,
    users: CoreUsers,
    details: Details,
    abilities: RepoAbilities<AnyRepos>,
    urls: ReposConfig,
    registry: AppRegistry,
}

impl AppsPeople {
    /// The app registry (apps and installations).
    pub fn registry(&self) -> &AppRegistry {
        &self.registry
    }

    fn core_account(&self, a: Account) -> Option<gitvault_repos::model::Account> {
        let row = self.core.accounts.by_id(a.id)?;
        let matches = match a.kind {
            AccountKind::User => row.kind == CoreKind::User,
            AccountKind::Organization => row.kind == CoreKind::Organization,
            AccountKind::Business => false,
        };
        matches.then_some(row)
    }

    fn is_owner(&self, user: u64, org: u64) -> bool {
        now_ready(self.core.orgs.get_org(OrgId(org)))
            .and_then(Result::ok)
            .is_some_and(|o| o.member_role(UserId(user)) == Some(MemberRole::Owner))
    }

    fn readable(&self, user: u64, repo: RepoId) -> bool {
        self.core.authz.decide(&Principal::actor(user), Action::ReadMetadata, repo) == Decision::Allow
    }

    fn installation_repo_ids(&self, i: &Installation) -> Result<Vec<RepoId>, StorageError> {
        match &i.repository_selection {
            RepositorySelection::All => self.target_repository_ids(i.target),
            RepositorySelection::Selected(ids) => Ok(ids.iter().copied().collect()),
        }
    }
}

fn storage(e: impl std::fmt::Debug) -> StorageError {
    StorageError::Other(format!("{e:?}"))
}

impl AppsDirectory for AppsPeople {
    fn app_by_slug(&self, slug: &str) -> Result<Option<Integration>, StorageError> {
        let ids: Vec<IntegrationId> = self.registry.facts.lock().unwrap().details.keys().copied().collect();
        for id in ids {
            if let Some(app) = now_ready(self.registry.inner.get_integration(id)).unwrap_or(Err(StorageError::Unavailable))? {
                if app.slug.eq_ignore_ascii_case(slug) {
                    return Ok(Some(app));
                }
            }
        }
        Ok(None)
    }

    fn app_details(&self, app: IntegrationId) -> Result<Option<AppDetails>, StorageError> {
        Ok(self.registry.facts.lock().unwrap().details.get(&app).cloned())
    }

    fn installations_of(&self, app: IntegrationId) -> Result<Vec<Installation>, StorageError> {
        Ok(self.registry.all_installations().into_iter().filter(|i| i.integration_id == app).collect())
    }

    fn installation_times(&self, id: InstallationId) -> Result<(i64, i64), StorageError> {
        Ok(self.registry.facts.lock().unwrap().installations.get(&id).copied().unwrap_or((0, 0)))
    }

    fn delete_installation(&self, id: InstallationId) -> Result<(), StorageError> {
        self.registry.facts.lock().unwrap().installations.remove(&id);
        Ok(())
    }

    fn target_repository_ids(&self, target: Account) -> Result<Vec<RepoId>, StorageError> {
        if self.core_account(target).is_none() {
            return Ok(Vec::new());
        }
        let repos = now_ready(self.core.repos.list_by_owner(target.id)).ok_or(StorageError::Unavailable)?.map_err(storage)?;
        let mut ids: Vec<RepoId> = repos.iter().filter(|r| r.active).map(|r| r.id).collect();
        ids.sort();
        Ok(ids)
    }

    fn account_by_id(&self, id: u64) -> Result<Option<Account>, StorageError> {
        Ok(self.core.accounts.by_id(id).map(|a| apps_account(a.kind, a.id)))
    }

    fn account_by_login(&self, login: &str) -> Result<Option<Account>, StorageError> {
        Ok(self.core.accounts.by_login(login).map(|a| apps_account(a.kind, a.id)))
    }

    fn account_login(&self, account: Account) -> Result<Option<String>, StorageError> {
        Ok(self.core_account(account).map(|a| a.login))
    }

    fn repo_by_name(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, StorageError> {
        let Some(owner) = self.core.accounts.by_login(owner) else { return Ok(None) };
        let r = now_ready(self.core.repos.find_by_name(owner.id, name)).ok_or(StorageError::Unavailable)?.map_err(storage)?;
        Ok(r.as_ref().map(repo_info))
    }

    fn user_installations(&self, user: u64, app: IntegrationId) -> Result<Vec<Installation>, StorageError> {
        let mut out = Vec::new();
        for i in self.installations_of(app)? {
            if self.can_access_installation(user, &i)? {
                out.push(i);
            }
        }
        Ok(out)
    }

    fn can_access_installation(&self, user: u64, i: &Installation) -> Result<bool, StorageError> {
        Ok(match i.target.kind {
            AccountKind::User => i.target.id == user,
            AccountKind::Organization => self.is_owner(user, i.target.id),
            AccountKind::Business => false,
        })
    }

    fn user_installation_repository_ids(&self, user: u64, i: &Installation) -> Result<Vec<RepoId>, StorageError> {
        Ok(self.installation_repo_ids(i)?.into_iter().filter(|r| self.readable(user, *r)).collect())
    }

    fn is_org_member(&self, user: u64, org: u64) -> Result<bool, StorageError> {
        Ok(now_ready(self.core.orgs.get_org(OrgId(org)))
            .and_then(Result::ok)
            .is_some_and(|o| o.member_role(UserId(user)).is_some()))
    }

    fn account_json(&self, account: Account) -> Result<Option<String>, StorageError> {
        let Some(row) = self.core_account(account) else { return Ok(None) };
        let Some(u) = self.users.user_now(row.id) else { return Ok(None) };
        let profile = self.details.profile(row.id);
        let opts = UserOpts { view: UserView::Full, plan: false, exclude_email: false, check_email_claimed: false };
        Ok(Some(user_hash(&self.urls, &u, profile.as_ref(), opts).to_json()))
    }

    fn owner_json(&self, owner: Account) -> Result<Option<String>, StorageError> {
        let Some(row) = self.core_account(owner) else { return Ok(None) };
        Ok(self.users.user_now(row.id).map(|u| simple_user(&self.urls, &u).to_json()))
    }

    /// The app's bot account is not modelled.
    fn bot_json(&self, _app: IntegrationId) -> Result<Option<String>, StorageError> {
        Ok(None)
    }

    fn repository_json(&self, repo: RepoId, viewer: Option<u64>, custom_properties: bool) -> Result<Option<String>, StorageError> {
        let Some(r) = now_ready(self.core.repos.get(repo)).ok_or(StorageError::Unavailable)?.map_err(storage)? else {
            return Ok(None);
        };
        let permissions = viewer.map(|v| effective_permission(&self.abilities, v, repo).ok().and_then(|e| e.role));
        let opts = HashOptions { permissions, show_merge_settings: false };
        let body = if custom_properties {
            repository_with_custom_properties_hash(&self.urls, &r, opts)
        } else {
            repository_hash(&self.urls, &r, opts)
        };
        serde_json::to_string(&body).map(Some).map_err(storage)
    }
}

impl AppsBackend for Full {
    type Apps = AppRegistry;
    type Repos = CoreRepos;
    type Tokens = MemInstallationTokens;
    type Directory = AppsPeople;
    type Authn = TokenAuthenticator<AnyTokens>;

    fn service(&self) -> &Service {
        &self.people.apps.service
    }
    fn directory(&self) -> &AppsPeople {
        &self.people.apps.directory
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn config(&self) -> &AppsConfig {
        &self.people.apps.config
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn user_token_app(&self, _token: &TokenInfo) -> Option<IntegrationId> {
        None
    }
    fn installation_grant(&self, _principal: &Principal) -> Option<AccessGrant> {
        None
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_apps::routes::<Full>()
}
