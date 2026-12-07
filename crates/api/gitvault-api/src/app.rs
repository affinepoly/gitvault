//! The application: one state that implements every backend trait, and one
//! router with the middleware stack.
//!
//! Middleware, outermost first:
//!
//! 1. request id (`platform::request_id`)
//! 2. authentication (`auth::middleware`): parses credentials once, rejects
//!    bad ones (401 "Bad credentials", 400 for query-parameter tokens), puts
//!    `AuthOutcome` and, for a signed-in user, `platform::Actor` in the
//!    request extensions, and adds the `X-OAuth-*` headers to the response
//! 3. the rest of `platform::apply`: content-type normalisation, CORS,
//!    conditional-header guard, Accept negotiation, primary rate limit,
//!    API version, ETag/304
//! 4. handlers, which read the principal through `shared::request::Authed`
//!
//! [`AppState`] wires the git adapter (the git CLI in production) to
//! in-memory stores for everything that has no persistent adapter yet.
//! Repository metadata lives in one `RepoStore`; the ref, object, branch and
//! release endpoints see it through [`StoreDirectory`], and authorization
//! reads repository facts from it through [`RepoAbilities`], so a repository
//! created through `POST /user/repos` is visible to every endpoint.

use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::{from_fn, from_fn_with_state, Next};
use axum::response::Response;
use axum::Router;

use gitvault_auth::TokenAuthenticator;
use gitvault_authz::{AbilityAuthorizer, AbilityStore, CustomRole, OrgRole, RepoFacts, RepoRole, RoleRef, StoreError};
use gitvault_core::auth::{Authorizer, CredentialAuthorizer};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemHooks, MemProtections, MemRulesets};
use gitvault_core::ports::{PreReceiveHooks, RefReader, RefStore, RepoDirectory, RepoInfo};
use gitvault_git::compare::CompareReader;
use gitvault_git::objects::ObjectReader;
use gitvault_orgs::store::OrgStore;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::{AccountLookup, RepoStore};

use crate::auth::{self, AuthBackend};
use crate::branches::{self, BranchesBackend};
use crate::git_objects::{self, ObjectsBackend};
use crate::platform::{self, ApiVersions, InMemoryRateLimiter, Platform};
use crate::releases::{self, ReleasesBackend};
use crate::repos::{self, ReposBackend, ReposConfig};
use crate::response::ApiError;
use crate::rewrite::{self, KeyAccount, KeyTeam, NaturalKeys, RewriteInfo};
use crate::stores::{wait_now, AnyAbilities, AnyAccounts, AnyOrgs, AnyReconcile, AnyReleases, AnyRepos, AnyTokens, AnyTx};
use crate::{ApiConfig, Backend};

/// Deployment settings for the whole application.
#[derive(Clone, Debug)]
pub struct AppConfig {
    /// `https://api.gitvault.com`
    pub api_base: String,
    /// `https://docs.gitvault.com`
    pub docs_base: String,
    /// `https://gitvault.com` (`GitVault.url`).
    pub web_base: String,
    /// `https://avatars.gitvault.com`
    pub avatars_base: String,
}

impl AppConfig {
    fn api(&self) -> ApiConfig {
        ApiConfig { api_base: self.api_base.clone(), docs_base: self.docs_base.clone() }
    }
}

/// Polls a future once. The in-memory stores answer without waiting; a store
/// that would wait gives `None`.
/// `RepoDirectory` over the repository store: active rows only.
pub struct StoreDirectory<S>(pub Arc<S>);

impl<S: RepoStore> RepoDirectory for StoreDirectory<S> {
    async fn get(&self, repo: RepoId) -> Option<RepoInfo> {
        match self.0.get(repo).await {
            Ok(Some(r)) if r.active => Some(r.repo_info()),
            _ => None,
        }
    }
}

/// An `AbilityStore` whose repository facts come from the repository store
/// and everything else (grants, teams, org roles) from the ability store.
///
/// `AbilityStore` is synchronous and `RepoStore` is not, so the repository
/// lookup must complete on its first poll, as the in-memory store does. A
/// store that would wait reads as unavailable, which denies (fundamental 07).
pub struct RepoAbilities<S> {
    pub repos: Arc<S>,
    pub abilities: Arc<AnyAbilities>,
}

impl<S: RepoStore> AbilityStore for RepoAbilities<S> {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        match wait_now(self.repos.get(repo)) {
            Some(Ok(Some(r))) if r.active => Ok(Some(r.authz_facts())),
            Some(Ok(_)) => Ok(None),
            Some(Err(e)) => Err(StoreError(format!("{e:?}"))),
            None => Err(StoreError("repository store did not answer (no multi-threaded runtime)".into())),
        }
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        self.abilities.user_grant(user, repo)
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        self.abilities.team_grant(team, repo)
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        self.abilities.teams_of(user)
    }
    fn parent_team(&self, team: u64) -> Result<Option<u64>, StoreError> {
        self.abilities.parent_team(team)
    }
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StoreError> {
        self.abilities.org_role(user, org)
    }
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, StoreError> {
        self.abilities.org_base_permission(org)
    }
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, StoreError> {
        self.abilities.custom_role(id)
    }
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, StoreError> {
        self.abilities.user_grant_repos(user)
    }
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        self.abilities.orgs_of(user)
    }
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, StoreError> {
        self.abilities.repo_grant_users(repo)
    }
}

/// The application's authorizer: `gitvault_core::auth::CredentialAuthorizer`
/// over the ability store, so a token is decided by its user's abilities
/// AND its grant (scopes, fine-grained permissions), an installation by its
/// grant, and a user session by the abilities alone (fundamental 07). The
/// bare `AbilityAuthorizer` only answers for the user layer and denies every
/// token principal anything but public reads.
pub type AppAuthz = CredentialAuthorizer<
    AbilityAuthorizer<RepoAbilities<AnyRepos>>,
    AbilityAuthorizer<RepoAbilities<AnyRepos>>,
>;

/// The ref update transaction: the selected store's ref history and outbox
/// (`AnyTx`), and in the same call the repository's `pushed_at`
/// (legacy sets it for every ref update of a push,
/// `HydroRepositoriesOnPushJob#update_repo_timestamps` and
/// `Repository#update_pushed_at`, never moving it back). Derefs to the
/// `AnyTx`.
pub struct PushDb {
    pub db: AnyTx,
    repos: Arc<AnyRepos>,
}

impl std::ops::Deref for PushDb {
    type Target = AnyTx;
    fn deref(&self) -> &AnyTx {
        &self.db
    }
}

impl gitvault_core::ports::Transactional for PushDb {
    async fn commit_ref_update(
        &self,
        record: &gitvault_core::ports::PushRecord,
        outbox: &[gitvault_core::outbox::OutboxEnvelope],
    ) -> Result<(), gitvault_core::StorageError> {
        self.db.commit_ref_update(record, outbox).await?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        // The ref moved in git and its history is committed: a repository
        // row that cannot be read or written is not a reason to fail it.
        let _ = gitvault_repos::service::update_stored(&*self.repos, record.repo, |r| r.record_push(now)).await;
        Ok(())
    }
}

/// Every backend trait over one set of adapters. `G` is the git adapter
/// (refs, objects, compare); `H` runs pre-receive hooks.
/// The selectable stores of [`AppState`]. `Default` is every store in memory.
#[derive(Default)]
pub struct Stores {
    pub tx: AnyTx,
    pub reconcile: AnyReconcile,
    pub repos: AnyRepos,
    pub abilities: AnyAbilities,
    pub accounts: AnyAccounts,
    pub orgs: AnyOrgs,
    pub tokens: AnyTokens,
    /// The MySQL users store (`users`, `user_emails`, `email_roles`,
    /// `reserved_logins`). `None` in memory, where the application keeps
    /// users over `accounts` (`gitvault_app`'s `CoreUsers`).
    pub users: Option<Arc<gitvault_store_mysql::accounts::MysqlUserStore>>,
    /// Releases and the explicit latest release.
    pub releases: AnyReleases,
    /// Discussions and merge settings (configuration entries in legacy).
    pub repo_settings: crate::stores::AnyRepoSettings,
}

pub struct AppState<G, H = MemHooks> {
    pub git: G,
    pub hooks: H,
    pub tx: PushDb,
    /// Discussions and merge settings (configuration entries in legacy).
    pub repo_settings: crate::stores::AnyRepoSettings,
    pub reconcile: AnyReconcile,
    pub protections: MemProtections,
    pub rulesets: MemRulesets,
    pub releases: AnyReleases,
    pub repos: Arc<AnyRepos>,
    /// Grants, teams and org roles (repository facts come from `repos`).
    pub abilities: Arc<AnyAbilities>,
    pub accounts: AnyAccounts,
    /// Organizations' teams (organization rows themselves are `accounts`).
    pub orgs: Arc<AnyOrgs>,
    /// See [`Stores::users`].
    pub users: Option<Arc<gitvault_store_mysql::accounts::MysqlUserStore>>,
    /// User abilities intersected with the credential's grant.
    pub authz: AppAuthz,
    pub directory: StoreDirectory<AnyRepos>,
    pub tokens: TokenAuthenticator<AnyTokens>,
    pub clock: platform::SystemClock,
    pub config: AppConfig,
    api: ApiConfig,
    repos_config: ReposConfig,
    pub platform: Arc<Platform>,
    /// Whether mutating requests reach handlers whose stores are in memory
    /// only (everything but git today). Off by default: see
    /// [`write_guard`]. `gitvault-server` sets it from
    /// `GITVAULT_ALLOW_EPHEMERAL_WRITES`.
    pub allow_ephemeral_writes: bool,
    /// The browser-session authenticator for API requests without a token
    /// (installed once by the assembly that serves web sign-in; unset means
    /// such requests are anonymous).
    pub sessions: std::sync::OnceLock<Arc<dyn auth::SessionAuthenticator>>,
}

impl<G, H> AppState<G, H> {
    /// Empty in-memory stores around `git` and `hooks`, with the legacy
    /// platform defaults (API versions, 60/5000 per hour in one process).
    pub fn new(git: G, hooks: H, config: AppConfig) -> Self {
        Self::with_stores(git, hooks, config, Stores::default())
    }

    /// Like [`AppState::new`], over the given stores (in memory or MySQL,
    /// see [`crate::stores`]).
    pub fn with_stores(git: G, hooks: H, config: AppConfig, stores: Stores) -> Self {
        let repos = Arc::new(stores.repos);
        let abilities = Arc::new(stores.abilities);
        let api = config.api();
        crate::shared::WebBase::register(&config.api_base, &config.web_base);
        let platform = Arc::new(Platform::new(
            api.clone(),
            ApiVersions::default(),
            Arc::new(InMemoryRateLimiter::new()),
        ));
        Self {
            git,
            hooks,
            tx: PushDb { db: stores.tx, repos: repos.clone() },
            repo_settings: stores.repo_settings,
            reconcile: stores.reconcile,
            protections: MemProtections::default(),
            rulesets: MemRulesets::default(),
            releases: stores.releases,
            authz: CredentialAuthorizer::new(
                AbilityAuthorizer::new(RepoAbilities { repos: repos.clone(), abilities: abilities.clone() }),
                AbilityAuthorizer::new(RepoAbilities { repos: repos.clone(), abilities: abilities.clone() }),
            ),
            directory: StoreDirectory(repos.clone()),
            repos,
            abilities,
            accounts: stores.accounts,
            orgs: Arc::new(stores.orgs),
            users: stores.users,
            tokens: TokenAuthenticator::new(stores.tokens),
            clock: platform::SystemClock,
            repos_config: ReposConfig {
                api_base: config.api_base.clone(),
                docs_base: config.docs_base.clone(),
                web_base: config.web_base.clone(),
                avatars_base: config.avatars_base.clone(),
                ssh_base: None,
            },
            api,
            config,
            platform,
            allow_ephemeral_writes: false,
            sessions: std::sync::OnceLock::new(),
        }
    }

    /// Lets mutating requests through to the in-memory stores (tests,
    /// development). Their effects are lost when the process exits.
    pub fn with_ephemeral_writes(mut self, on: bool) -> Self {
        self.allow_ephemeral_writes = on;
        self
    }

    /// Sets the prefix of `ssh_url` in repository JSON.
    ///
    /// # Parameters:
    /// - `ssh_base`: `git@host:` or `ssh://git@host:port/`; `None` keeps
    ///   `git@{web host}:`.
    pub fn with_ssh_base(mut self, ssh_base: Option<String>) -> Self {
        self.repos_config.ssh_base = ssh_base;
        self
    }

    /// Replaces the platform settings (rate limits, versions, clock).
    pub fn with_platform(mut self, platform: Platform) -> Self {
        self.platform = Arc::new(platform);
        self
    }
}

/// Creating a repository's bare git directory. Implemented by the git CLI
/// adapter; it moves no refs.
pub trait RepoInit: Send + Sync {
    fn init_bare<'a>(
        &'a self,
        repo: RepoId,
        default_branch: &'a str,
    ) -> impl Future<Output = Result<(), gitvault_core::error::GitError>> + Send + 'a;
}

impl<L: gitvault_git::RepoLocator + 'static> RepoInit for gitvault_git::GitCli<L> {
    fn init_bare<'a>(
        &'a self,
        repo: RepoId,
        default_branch: &'a str,
    ) -> impl Future<Output = Result<(), gitvault_core::error::GitError>> + Send + 'a {
        gitvault_git::GitCli::init_bare(self, repo, default_branch)
    }
}

/// What the git adapter must provide.
pub trait GitAdapter: RefStore + RefReader + ObjectReader + CompareReader + RepoInit + Send + Sync + 'static {}
impl<T: RefStore + RefReader + ObjectReader + CompareReader + RepoInit + Send + Sync + 'static> GitAdapter for T {}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> Backend for AppState<G, H> {
    type Refs = G;
    type Tx = PushDb;
    type Reconcile = AnyReconcile;
    type Authz = AppAuthz;
    type Authn = TokenAuthenticator<AnyTokens>;
    type Dir = StoreDirectory<AnyRepos>;
    type Protections = MemProtections;
    type Hooks = H;
    type Rulesets = MemRulesets;

    fn refs(&self) -> &G {
        &self.git
    }
    fn tx(&self) -> &PushDb {
        &self.tx
    }
    fn reconcile(&self) -> &AnyReconcile {
        &self.reconcile
    }
    fn authz(&self) -> &Self::Authz {
        &self.authz
    }
    fn authn(&self) -> &Self::Authn {
        &self.tokens
    }
    fn directory(&self) -> &Self::Dir {
        &self.directory
    }
    fn protections(&self) -> &MemProtections {
        &self.protections
    }
    fn hooks(&self) -> &H {
        &self.hooks
    }
    fn rulesets(&self) -> &MemRulesets {
        &self.rulesets
    }
    fn config(&self) -> &ApiConfig {
        &self.api
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> ObjectsBackend for AppState<G, H> {
    type Objects = G;
    fn objects(&self) -> &G {
        &self.git
    }
    fn web_base(&self) -> String {
        self.config.web_base.clone()
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> BranchesBackend for AppState<G, H> {
    type Compare = G;
    fn compare(&self) -> &G {
        &self.git
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> ReleasesBackend for AppState<G, H> {
    type Releases = AnyReleases;
    type Clock = platform::SystemClock;
    fn releases(&self) -> &AnyReleases {
        &self.releases
    }
    fn clock(&self) -> &platform::SystemClock {
        &self.clock
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> ReposBackend for AppState<G, H> {
    type Store = AnyRepos;
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = AppAuthz;
    type Abilities = AnyAbilities;
    type Accounts = AnyAccounts;

    fn repos(&self) -> &AnyRepos {
        &self.repos
    }
    fn authz(&self) -> &AppAuthz {
        &self.authz
    }
    fn authn(&self) -> &Self::Authn {
        &self.tokens
    }
    fn abilities(&self) -> &AnyAbilities {
        &self.abilities
    }
    fn accounts(&self) -> &AnyAccounts {
        &self.accounts
    }
    fn repos_config(&self) -> &ReposConfig {
        &self.repos_config
    }
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
    async fn repo_is_empty(&self, repo: RepoId) -> bool {
        self.git.list_refs(repo, "").await.map_or(true, |r| r.is_empty())
    }
    async fn init_repository(&self, repo: RepoId, default_branch: &str) -> Result<(), String> {
        self.git.init_bare(repo, default_branch).await.map_err(|e| format!("{e:?}"))
    }
    async fn branch_exists(&self, repo: RepoId, name: &str) -> bool {
        let qualified = format!("refs/heads/{name}");
        self.git
            .list_refs(repo, &qualified)
            .await
            .is_ok_and(|refs| refs.iter().any(|r| r.name.as_str() == qualified))
    }
    async fn repo_settings(&self, repo: RepoId) -> gitvault_repos::RepoSettings {
        self.repo_settings.get(repo).await.unwrap_or_else(|_| gitvault_repos::RepoSettings::defaults())
    }
    async fn save_repo_settings(
        &self,
        repo: RepoId,
        before: &gitvault_repos::RepoSettings,
        after: &gitvault_repos::RepoSettings,
    ) -> Result<(), String> {
        self.repo_settings.put(repo, before, after).await.map_err(|e| format!("{e:?}"))
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> AuthBackend for AppState<G, H> {
    type Tokens = AnyTokens;
    type Clock = gitvault_auth::SystemClock;
    fn authenticator(&self) -> &TokenAuthenticator<AnyTokens> {
        &self.tokens
    }
    fn config(&self) -> &ApiConfig {
        &self.api
    }
    fn sessions(&self) -> Option<&dyn auth::SessionAuthenticator> {
        self.sessions.get().map(|s| &**s)
    }
}

/// [`NaturalKeys`] over the application state: accounts for logins, the
/// repository store for names, teams from the organization store and
/// branches from the git adapter.
pub struct StateKeys<G, H>(pub Arc<AppState<G, H>>);

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> NaturalKeys for StateKeys<G, H> {
    async fn account(&self, login: &str) -> Option<KeyAccount> {
        self.0.key_account(login)
    }

    async fn organization(&self, login: &str) -> Option<u64> {
        self.0.key_organization(login)
    }

    async fn repository(&self, owner: &str, name: &str) -> Option<RepoId> {
        self.0.key_repository(owner, name).await
    }

    async fn repository_exists(&self, id: RepoId) -> bool {
        matches!(self.0.repos.get(id).await, Ok(Some(_)))
    }

    async fn branch_sha(&self, repo: RepoId, name: &str) -> Option<String> {
        self.0.key_branch_sha(repo, name).await
    }

    async fn team_by_slug(&self, org: u64, slug: &str) -> Option<u64> {
        self.0.key_team_by_slug(org, slug).await
    }

    async fn team(&self, id: u64) -> Option<KeyTeam> {
        self.0.key_team(id).await
    }
}

impl<G: GitAdapter, H> AppState<G, H> {
    /// `User.find_by_login`, case-insensitive.
    pub fn key_account(&self, login: &str) -> Option<KeyAccount> {
        let a = self.accounts.by_login(login)?;
        Some(KeyAccount { id: a.id, is_user: a.kind == AccountKind::User })
    }

    /// `Organization.find_by_login`, case-insensitive.
    pub fn key_organization(&self, login: &str) -> Option<u64> {
        self.accounts.by_login(login).filter(|a| a.kind == AccountKind::Organization).map(|a| a.id)
    }

    /// An active repository by owner login and name, case-insensitive.
    pub async fn key_repository(&self, owner: &str, name: &str) -> Option<RepoId> {
        let owner = self.accounts.by_login(owner)?;
        match self.repos.find_by_name(owner.id, name).await {
            Ok(Some(r)) if r.active => Some(r.id),
            _ => None,
        }
    }

    /// `repo.heads[name].sha`.
    pub async fn key_branch_sha(&self, repo: RepoId, name: &str) -> Option<String> {
        let qualified = format!("refs/heads/{name}");
        let refs = self.git.list_refs(repo, &qualified).await.ok()?;
        refs.into_iter().find(|r| r.name.as_str() == qualified).map(|r| r.oid.as_str().to_owned())
    }

    /// `Team.find_by(organization_id:, slug:)`, case-insensitive.
    pub async fn key_team_by_slug(&self, org: u64, slug: &str) -> Option<u64> {
        let teams = self.orgs.list_teams(gitvault_orgs::OrgId(org)).await.ok()?;
        teams.into_iter().find(|t| t.slug.eq_ignore_ascii_case(slug)).map(|t| t.id.0)
    }

    /// `Team.find_by(id:)`.
    pub async fn key_team(&self, id: u64) -> Option<KeyTeam> {
        let t = self.orgs.get_team(gitvault_orgs::TeamId(id)).await.ok()?;
        Some(KeyTeam { id: t.id.0, org: t.org.0 })
    }
}

/// Settings for [`app_with`] that differ between assemblies.
pub struct AppOptions<K> {
    /// The natural-key lookups behind the URL rewrite.
    pub keys: Arc<K>,
    /// Paths the authentication middleware leaves to the handler (the app
    /// JWT routes authenticate themselves).
    pub skip_auth: fn(&str) -> bool,
    /// `extra` serves `GET /repositories/{id}/commits/{*rest}` (a dispatcher
    /// in front of [`git_objects::get_commit`]), so it is left out here.
    pub extra_serves_get_commit: bool,
    /// Mutating-verb paths that change no state (such as `POST /markdown`),
    /// which [`write_guard`] lets through even when ephemeral writes are off.
    pub write_exempt: fn(&Method, &str) -> bool,
    /// `extra` already serves this module's core routes (refs, repos,
    /// objects, branches, releases, credentials) over a wider state, so they
    /// are not merged here.
    pub extra_serves_core: bool,
}

/// Refuses a mutating request when the state's stores are in memory only and
/// `allow_ephemeral_writes` is off: 503 with a fixed message (legacy answers
/// 503 when a write path is unavailable, e.g. pulls.rb:737). Safe methods
/// (GET, HEAD, OPTIONS) and `exempt` paths pass.
pub async fn write_guard(allow: bool, exempt: fn(&Method, &str) -> bool, cfg: &ApiConfig, req: Request, next: Next) -> Response {
    let m = req.method();
    if allow || *m == Method::GET || *m == Method::HEAD || *m == Method::OPTIONS || exempt(m, req.uri().path()) {
        return next.run(req).await;
    }
    ApiError::new(503, EPHEMERAL_WRITES_REFUSED).render(cfg)
}

/// The body message of [`write_guard`]'s 503.
pub const EPHEMERAL_WRITES_REFUSED: &str =
    "Writes are disabled: this server keeps its data in memory only. Set GITVAULT_ALLOW_EPHEMERAL_WRITES=true to accept writes that are lost on restart.";

/// Every module's routes behind the middleware stack described in the
/// module docs, with the URL rewrite in front. Unknown paths are the legacy
/// JSON 404.
pub fn app<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static>(state: Arc<AppState<G, H>>) -> Router {
    let keys = Arc::new(StateKeys(state.clone()));
    app_with(
        state,
        Router::new(),
        AppOptions {
            keys,
            skip_auth: |_| false,
            extra_serves_get_commit: false,
            write_exempt: |_, _| false,
            extra_serves_core: false,
        },
    )
}

/// [`app`] with more routes (other endpoint crates, already given their
/// state) merged in before the fallback.
pub fn app_with<G, H, K>(state: Arc<AppState<G, H>>, extra: Router, opts: AppOptions<K>) -> Router
where
    G: GitAdapter,
    H: PreReceiveHooks + Send + Sync + 'static,
    K: NaturalKeys,
{
    type S<G, H> = AppState<G, H>;
    let api = state.api.clone();
    let core = if opts.extra_serves_core {
        Router::new()
    } else {
        core_routes(state.clone(), opts.extra_serves_get_commit, false)
    };
    let (allow, exempt, guard_cfg) = (state.allow_ephemeral_writes, opts.write_exempt, state.api.clone());
    let routes = core
        .merge(extra)
        .fallback(move || {
            let api = api.clone();
            async move { not_found(&api) }
        })
        .layer(from_fn(move |req: Request, next: Next| {
            let cfg = guard_cfg.clone();
            async move { write_guard(allow, exempt, &cfg, req, next).await }
        }))
        .layer(from_fn_with_state(state.clone(), relocated_repo::<G, H>));
    let skip_auth = opts.skip_auth;
    let auth_state = state.clone();
    let stack = platform::apply_after_request_id(routes, state.platform.clone())
        .layer(from_fn(move |req: Request, next: Next| {
            let st = auth_state.clone();
            async move {
                if skip_auth(req.uri().path()) {
                    next.run(req).await
                } else {
                    auth::middleware::<S<G, H>>(State(st), req, next).await
                }
            }
        }))
        .layer(from_fn(platform::request_id::request_id));
    rewrite::wrap(stack, opts.keys, state.api.clone())
}

/// This crate's endpoint routes (refs, credentials, repositories, git
/// objects, branches, releases) over any state that implements their
/// backends, so an assembly with a wider state can serve them itself.
/// `without_get_commit` leaves `GET /repositories/{id}/commits/{*rest}` to a
/// dispatcher of the caller's; `without_get_branch` does the same for
/// `/repositories/{id}/branches/{*name}`.
pub fn core_routes<B>(state: Arc<B>, without_get_commit: bool, without_get_branch: bool) -> Router
where
    B: AuthBackend + ReposBackend + ObjectsBackend + ReleasesBackend,
{
    Router::new()
        .merge(crate::router(state.clone()))
        .merge(auth::routes(state.clone()))
        .merge(repos::routes::<B>().with_state(state.clone()))
        .merge(if without_get_commit {
            git_objects::routes_without_get_commit::<B>().with_state(state.clone())
        } else {
            git_objects::routes::<B>().with_state(state.clone())
        })
        .merge(if without_get_branch {
            branches::routes_without_get_branch::<B>().with_state(state.clone())
        } else {
            branches::routes::<B>().with_state(state.clone())
        })
        .merge(releases::routes::<B>().with_state(state))
}

/// The `before "/repositories/:repository_id/?*"` filter's redirect
/// (app/api/app.rb:257-265, :1500-1567): a `/repos/:owner/:repo` path whose
/// repository was not found, but which a rename or transfer left a redirect
/// for, answers 301 (GET, HEAD) or 307 to the same path under the new id
/// when the caller may read the repository (`follow_repo_redirect`), else
/// 404.
async fn relocated_repo<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static>(
    State(state): State<Arc<AppState<G, H>>>,
    req: Request,
    next: Next,
) -> Response {
    let nwo = {
        let Some(info) = req.extensions().get::<RewriteInfo>() else {
            return next.run(req).await;
        };
        let rw = &info.rewrite;
        let path = req.uri().path();
        match &rw.nwo {
            Some(nwo) if !rw.repo_found && path.starts_with("/repositories/") => nwo.clone(),
            _ => return next.run(req).await,
        }
    };
    let Ok(Some(target)) = state.repos.resolve_redirect(&nwo).await else {
        return next.run(req).await;
    };
    let target = match state.repos.get(target).await {
        Ok(Some(r)) if r.active => r,
        _ => return next.run(req).await,
    };
    let principal = req
        .extensions()
        .get::<auth::AuthOutcome>()
        .map_or(gitvault_core::auth::Principal::Anonymous, |o| o.principal.clone());
    let allowed = state.authz.decide(&principal, gitvault_core::auth::Action::ReadRefs, target.id)
        == gitvault_core::auth::Decision::Allow;
    if !allowed {
        return ApiError::not_found().render(&state.api);
    }
    let path = req.uri().path();
    let rest = path.strip_prefix("/repositories/").map_or("", |r| r.find('/').map_or("", |i| &r[i..]));
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let url = format!("{}/repositories/{}{rest}{query}", state.api.api_base, target.id.get());
    let status = if req.method() == axum::http::Method::GET || req.method() == axum::http::Method::HEAD { 301 } else { 307 };
    crate::response::moved_permanently(&state.api, &url, status)
}

fn not_found(cfg: &ApiConfig) -> Response {
    ApiError::not_found().render(cfg)
}
