//! [`Full`]: the one state every router of the application shares.
//!
//! It wraps `gitvault_api`'s [`AppState`] (git, repositories, accounts,
//! abilities, tokens, releases, the authorizer) and adds the stores of every
//! mounted endpoint crate, one field per crate (`mount::<crate>::Stores`).
//! Every backend trait is implemented for `Full` itself, so a crate's
//! `type Api: Backend` is `Full` and cross-crate stores are plain fields.
//!
//! The git adapter and the hooks are concrete ([`Git`], [`AnyHooks`]), so
//! `Full` has no type parameters.
//!
//! Ref writes from every crate go through `gitvault_core::UpdateRefService`
//! with `Full`'s [`Backend`] impl, whose protection and ruleset stores are
//! the protection API's (`mount::protection`): what the API configures is
//! what pushes, contents writes and merges enforce.

use gitvault_api::stores::{AnyAbilities, AnyAccounts, AnyReconcile, AnyRepos, AnyTokens};
use std::sync::Arc;

use gitvault_api::app::{AppAuthz, AppState, StoreDirectory};
use gitvault_api::auth::AuthBackend;
use gitvault_api::branches::BranchesBackend;
use gitvault_api::git_objects::ObjectsBackend;
use gitvault_api::releases::{Release, ReleasesBackend};
use gitvault_api::repos::{ReposBackend, ReposConfig};
use gitvault_api::{ApiConfig, Backend};
use gitvault_auth::TokenAuthenticator;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_api::app::PushDb;
use gitvault_git::{FlatLocator, GitCli};

use crate::hooks::AnyHooks;
use crate::mount;

/// The git adapter: the git CLI over `<root>/<repo_id>.git`.
pub type Git = GitCli<FlatLocator>;
/// `gitvault_api`'s state with the concrete adapters.
pub type Core = AppState<Git, AnyHooks>;

/// The application state. See the module docs.
pub struct Full {
    pub core: Arc<Core>,
    pub protection: mount::protection::Stores,
    pub collab: mount::collab::Stores,
    pub repo: mount::repo::Stores,
    pub people: mount::people::Stores,
    /// Git over HTTP and SSH, and LFS (`mount::git`).
    pub git: mount::git::Stores,
    /// Web sign-in (`mount::signin`).
    pub signin: Arc<mount::signin::SignInMount>,
    /// SSO sign-in (`mount::sso_web`).
    pub web_sso: Arc<mount::sso_web::WebSsoMount>,
}

impl Full {
    /// Empty in-memory stores for every crate around `core`.
    pub fn new(core: Core) -> Self {
        Self::with_persistence(core, &crate::persistence::Persistence::memory())
    }

    /// The mounted crates' stores around `core`, on MySQL where an adapter
    /// is wired and the selection has a pool, in memory otherwise.
    ///
    /// # Parameters:
    /// - `core`: the core state (build it with
    ///   `Persistence::core_stores` for the core domains).
    /// - `persistence`: the store selection.
    ///
    /// # Returns
    /// The application state.
    pub fn with_persistence(core: Core, persistence: &crate::persistence::Persistence) -> Self {
        let core = Arc::new(core);
        let mut people = mount::people::Stores::new(&core);
        if let Some(pool) = persistence.pool() {
            people.sso.sso = crate::stores::AnySso::Mysql(gitvault_store_mysql::sso::MysqlSsoStore::new(pool.clone()));
        }
        let mut protection = mount::protection::Stores::new(&core);
        if let Some(pool) = persistence.pool() {
            protection.protections = crate::stores::AnyProtections::Mysql(
                gitvault_store_mysql::protection_rows::MysqlProtectionRows::new(pool.clone()),
            );
            protection.rulesets.inner =
                crate::stores::AnyRulesets::Mysql(gitvault_store_mysql::repos::MysqlRulesetRows::new(pool.clone()));
            protection.roles = mount::protection::RoleSource::mysql(pool.clone());
            protection.rulesets.roles = protection.roles.clone();
        }
        let settings = mount::signin::SignInSettings::for_web_base(&core.config.web_base);
        let store = match persistence.pool() {
            Some(pool) => crate::stores::AnySignInStore::Mysql(gitvault_store_mysql::signin::MysqlSignInStore::new(pool.clone())),
            None => crate::stores::AnySignInStore::Memory(Default::default()),
        };
        let signin =
            mount::signin::SignInMount::with_store(people.accounts.users.store.clone(), &core.config.web_base, settings, store)
                .expect("in-memory mail needs no directory");
        let web_sso = mount::sso_web::WebSsoMount::new(
            &core.config.web_base,
            &mount::sso_web::WebSsoSettings::default(),
            persistence.pool().cloned(),
        )
            .expect("no extra roots");
        Self {
            signin: Arc::new(signin),
            web_sso: Arc::new(web_sso),
            protection,
            collab: mount::collab::Stores::with_mysql(&core, &people, persistence.collab().as_ref()),
            repo: {
                let mut repo = mount::repo::Stores::new(&core);
                if let Some(pool) = persistence.pool() {
                    repo.repo_admin = mount::repo::repo_admin::Stores::mysql(&core, pool);
                    repo.pages = mount::repo::pages::Stores::mysql(&core, pool);
                    repo.webhooks = mount::repo::webhooks::Stores::mysql(pool, persistence.codec());
                    repo.checks = mount::repo::checks::Stores::mysql(pool);
                    repo.release_assets.assets = mount::repo::release_assets::AppAssets::Mysql(
                        gitvault_store_mysql::releases::MysqlAssetStore::new(pool.clone()),
                    );
                }
                repo
            },
            git: {
                let mut git = mount::git::Stores::new(&core, mount::git::GitConfig::default());
                if let Some(pool) = persistence.pool() {
                    git.lfs.objects = crate::stores::AnyLfsObjects::Mysql(gitvault_store_mysql::lfs::MysqlLfs::new(pool.clone()));
                    git.lfs.locks = crate::stores::AnyLfsLocks::Mysql(gitvault_store_mysql::lfs::MysqlLfs::new(pool.clone()));
                }
                git
            },
            people,
            core,
        }
    }

    /// `self` with the git host configured by `cfg`.
    ///
    /// # Parameters:
    /// - `cfg`: transport limits and LFS storage; its LFS root also holds
    ///   release asset content.
    pub fn with_git(mut self, cfg: mount::git::GitConfig) -> Self {
        // Release asset content lives beside LFS objects (its own namespace).
        if let Some(root) = &cfg.lfs_root {
            self.repo.release_assets.blobs =
                mount::repo::release_assets::AppBlobs::Local(gitvault_blobs::LocalFsBlobStore::new(root));
        }
        // The LFS metadata stores (in memory or MySQL) are kept.
        let objects = std::mem::take(&mut self.git.lfs.objects);
        let locks = std::mem::take(&mut self.git.lfs.locks);
        self.git = mount::git::Stores::new(&self.core, cfg);
        self.git.lfs.objects = objects;
        self.git.lfs.locks = locks;
        self
    }

    /// Replaces the web sign-in settings (cookies, mail, pepper, clock).
    /// Call before building the router. In memory, sessions and passwords
    /// set before are dropped; on MySQL the same database is kept.
    ///
    /// # Parameters:
    /// - `settings`: the settings.
    ///
    /// # Returns
    /// The application.
    ///
    /// # Errors
    /// When the development mail directory cannot be created.
    pub fn with_signin(mut self, settings: mount::signin::SignInSettings) -> std::io::Result<Self> {
        let web_base = self.core.config.web_base.clone();
        let store = match &self.signin.service.ports.store {
            crate::stores::AnySignInStore::Mysql(s) => crate::stores::AnySignInStore::Mysql(s.clone()),
            crate::stores::AnySignInStore::Memory(_) => crate::stores::AnySignInStore::Memory(Default::default()),
        };
        self.signin = Arc::new(mount::signin::SignInMount::with_store(
            self.people.accounts.users.store.clone(),
            &web_base,
            settings,
            store,
        )?);
        Ok(self)
    }

    /// Replaces the SSO sign-in settings. Call before building the router;
    /// pending sign-ins, OIDC providers and recovery codes set before are
    /// dropped.
    ///
    /// # Parameters:
    /// - `settings`: the settings.
    ///
    /// # Returns
    /// The application.
    ///
    /// # Errors
    /// When the extra roots are not PEM.
    pub fn with_sso(mut self, settings: &mount::sso_web::WebSsoSettings) -> std::io::Result<Self> {
        self.web_sso = Arc::new(mount::sso_web::WebSsoMount::new(&self.core.config.web_base, settings, self.web_sso.pool.clone())?);
        Ok(self)
    }

    pub fn api_config(&self) -> &ApiConfig {
        <Core as Backend>::config(&self.core)
    }

    /// Unix seconds.
    pub fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }
}

// ------------------------------------------------- gitvault-api backends

impl Backend for Full {
    type Refs = Git;
    type Tx = PushDb;
    type Reconcile = AnyReconcile;
    type Authz = AppAuthz;
    type Authn = TokenAuthenticator<AnyTokens>;
    type Dir = StoreDirectory<AnyRepos>;
    type Protections = crate::stores::AnyProtections;
    type Hooks = AnyHooks;
    type Rulesets = mount::protection::LinkedRulesets;

    fn refs(&self) -> &Git {
        &self.core.git
    }
    fn tx(&self) -> &PushDb {
        &self.core.tx
    }
    fn reconcile(&self) -> &AnyReconcile {
        &self.core.reconcile
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn directory(&self) -> &Self::Dir {
        &self.core.directory
    }
    fn protections(&self) -> &Self::Protections {
        &self.protection.protections
    }
    fn hooks(&self) -> &AnyHooks {
        &self.core.hooks
    }
    fn rulesets(&self) -> &Self::Rulesets {
        &self.protection.rulesets
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    /// `User.find_by_email` ([`crate::identity`]) as `simple_user_hash`.
    fn user_by_email(&self, email: &str) -> Option<serde_json::Value> {
        let id = crate::identity::Identities::of(self).user_for_email(email)?;
        Some(mount::people::simple_user_json(self, id)).filter(|v| !v.is_null())
    }
}

impl ObjectsBackend for Full {
    type Objects = Git;
    fn objects(&self) -> &Git {
        &self.core.git
    }
    fn web_base(&self) -> String {
        self.core.config.web_base.clone()
    }
}

impl BranchesBackend for Full {
    type Compare = Git;
    fn compare(&self) -> &Git {
        &self.core.git
    }
}

impl ReleasesBackend for Full {
    type Releases = gitvault_api::stores::AnyReleases;
    type Clock = gitvault_api::platform::SystemClock;
    fn releases(&self) -> &gitvault_api::stores::AnyReleases {
        &self.core.releases
    }
    fn clock(&self) -> &Self::Clock {
        &self.core.clock
    }
    fn author_json(&self, author_id: u64) -> serde_json::Value {
        mount::people::simple_user_json(self, author_id)
    }
    async fn assets_json(&self, repo: &RepoInfo, release: &Release) -> Vec<serde_json::Value> {
        mount::repo::release_assets_json(self, repo, release).await
    }
    async fn release_deleting(&self, repo: &RepoInfo, release: &Release) -> Result<(), String> {
        mount::repo::release_deleting(self, repo, release).await
    }
}

impl ReposBackend for Full {
    /// Core's store, recording `repository.changed` with updates.
    type Store = mount::collab::repos::OutboxRepos;
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = AppAuthz;
    type Abilities = AnyAbilities;
    type Accounts = AnyAccounts;

    fn repos(&self) -> &Self::Store {
        &self.collab.repo_writes
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn abilities(&self) -> &AnyAbilities {
        &self.core.abilities
    }
    fn accounts(&self) -> &AnyAccounts {
        &self.core.accounts
    }
    fn repos_config(&self) -> &ReposConfig {
        <Core as ReposBackend>::repos_config(&self.core)
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    async fn repo_is_empty(&self, repo: RepoId) -> bool {
        <Core as ReposBackend>::repo_is_empty(&self.core, repo).await
    }
    async fn init_repository(&self, repo: RepoId, default_branch: &str) -> Result<(), String> {
        <Core as ReposBackend>::init_repository(&self.core, repo, default_branch).await
    }
    async fn branch_exists(&self, repo: RepoId, name: &str) -> bool {
        <Core as ReposBackend>::branch_exists(&self.core, repo, name).await
    }
    async fn repo_settings(&self, repo: RepoId) -> gitvault_repos::RepoSettings {
        self.core.repo_settings.get(repo).await.unwrap_or_default()
    }
    async fn open_issues_count(&self, repo: RepoId) -> Option<u64> {
        use gitvault_issues::IssueStore as _;
        self.collab.issues.open_issue_count(repo).await.ok()
    }
    /// Turning discussions on seeds the initial categories
    /// (`discussions_were_enabled`); see `mount::collab::discussions`.
    async fn save_repo_settings(
        &self,
        repo: RepoId,
        before: &gitvault_repos::RepoSettings,
        after: &gitvault_repos::RepoSettings,
    ) -> Result<(), String> {
        if after.has_discussions && !before.has_discussions {
            self.collab.discussions.enable(repo, Full::now(self)).await.map_err(|e| format!("{e:?}"))?;
        }
        self.core.repo_settings.put(repo, before, after).await.map_err(|e| format!("{e:?}"))
    }
    async fn linear_history_required(&self, repo: RepoId) -> bool {
        use gitvault_core::ports::ProtectionStore;
        self.protection.protections.protections(repo).await.is_ok_and(|ps| ps.iter().any(|p| p.required_linear_history.is_some()))
    }
}

impl AuthBackend for Full {
    type Tokens = AnyTokens;
    type Clock = gitvault_auth::SystemClock;
    fn authenticator(&self) -> &TokenAuthenticator<AnyTokens> {
        &self.core.tokens
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn sessions(&self) -> Option<&dyn gitvault_api::auth::SessionAuthenticator> {
        <Core as AuthBackend>::sessions(&self.core)
    }
}
