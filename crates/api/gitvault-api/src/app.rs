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
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::Response;
use axum::Router;

use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_authz::{AbilityAuthorizer, AbilityStore, CustomRole, MemAbilityStore, OrgRole, RepoFacts, RepoRole, RoleRef, StoreError};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemHooks, MemProtections, MemReconcile, MemRulesets};
use gitvault_core::ports::{PreReceiveHooks, RefReader, RefStore, RepoDirectory, RepoInfo};
use gitvault_git::compare::CompareReader;
use gitvault_git::objects::ObjectReader;
use gitvault_repos::store::RepoStore;
use gitvault_repos::{MemAccounts, MemRepoStore};

use crate::auth::{self, AuthBackend};
use crate::branches::{self, BranchesBackend};
use crate::git_objects::{self, ObjectsBackend};
use crate::platform::{self, ApiVersions, InMemoryRateLimiter, Platform};
use crate::releases::{self, MemReleases, ReleasesBackend};
use crate::repos::{self, ReposBackend, ReposConfig};
use crate::response::ApiError;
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
fn ready_now<F: Future>(f: F) -> Option<F::Output> {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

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
    pub abilities: Arc<MemAbilityStore>,
}

impl<S: RepoStore> AbilityStore for RepoAbilities<S> {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        match ready_now(self.repos.get(repo)) {
            Some(Ok(Some(r))) if r.active => Ok(Some(r.authz_facts())),
            Some(Ok(_)) => Ok(None),
            Some(Err(e)) => Err(StoreError(format!("{e:?}"))),
            None => Err(StoreError("repository store did not answer synchronously".into())),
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
}

/// Every backend trait over one set of adapters. `G` is the git adapter
/// (refs, objects, compare); `H` runs pre-receive hooks.
pub struct AppState<G, H = MemHooks> {
    pub git: G,
    pub hooks: H,
    pub tx: MemDb,
    pub reconcile: MemReconcile,
    pub protections: MemProtections,
    pub rulesets: MemRulesets,
    pub releases: MemReleases,
    pub repos: Arc<MemRepoStore>,
    /// Grants, teams and org roles (repository facts come from `repos`).
    pub abilities: Arc<MemAbilityStore>,
    pub accounts: MemAccounts,
    pub authz: AbilityAuthorizer<RepoAbilities<MemRepoStore>>,
    pub directory: StoreDirectory<MemRepoStore>,
    pub tokens: TokenAuthenticator<MemTokenStore>,
    pub clock: platform::SystemClock,
    pub config: AppConfig,
    api: ApiConfig,
    repos_config: ReposConfig,
    pub platform: Arc<Platform>,
}

impl<G, H> AppState<G, H> {
    /// Empty in-memory stores around `git` and `hooks`, with the legacy
    /// platform defaults (API versions, 60/5000 per hour in one process).
    pub fn new(git: G, hooks: H, config: AppConfig) -> Self {
        let repos = Arc::new(MemRepoStore::new());
        let abilities = Arc::new(MemAbilityStore::new());
        let api = config.api();
        let platform = Arc::new(Platform::new(
            api.clone(),
            ApiVersions::default(),
            Arc::new(InMemoryRateLimiter::new()),
        ));
        Self {
            git,
            hooks,
            tx: MemDb::default(),
            reconcile: MemReconcile::default(),
            protections: MemProtections::default(),
            rulesets: MemRulesets::default(),
            releases: MemReleases::default(),
            authz: AbilityAuthorizer::new(RepoAbilities { repos: repos.clone(), abilities: abilities.clone() }),
            directory: StoreDirectory(repos.clone()),
            repos,
            abilities,
            accounts: MemAccounts::default(),
            tokens: TokenAuthenticator::new(MemTokenStore::new()),
            clock: platform::SystemClock,
            repos_config: ReposConfig {
                api_base: config.api_base.clone(),
                docs_base: config.docs_base.clone(),
                web_base: config.web_base.clone(),
                avatars_base: config.avatars_base.clone(),
            },
            api,
            config,
            platform,
        }
    }

    /// Replaces the platform settings (rate limits, versions, clock).
    pub fn with_platform(mut self, platform: Platform) -> Self {
        self.platform = Arc::new(platform);
        self
    }
}

/// What the git adapter must provide.
pub trait GitAdapter: RefStore + RefReader + ObjectReader + CompareReader + Send + Sync + 'static {}
impl<T: RefStore + RefReader + ObjectReader + CompareReader + Send + Sync + 'static> GitAdapter for T {}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> Backend for AppState<G, H> {
    type Refs = G;
    type Tx = MemDb;
    type Reconcile = MemReconcile;
    type Authz = AbilityAuthorizer<RepoAbilities<MemRepoStore>>;
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Dir = StoreDirectory<MemRepoStore>;
    type Protections = MemProtections;
    type Hooks = H;
    type Rulesets = MemRulesets;

    fn refs(&self) -> &G {
        &self.git
    }
    fn tx(&self) -> &MemDb {
        &self.tx
    }
    fn reconcile(&self) -> &MemReconcile {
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
    type Releases = MemReleases;
    type Clock = platform::SystemClock;
    fn releases(&self) -> &MemReleases {
        &self.releases
    }
    fn clock(&self) -> &platform::SystemClock {
        &self.clock
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> ReposBackend for AppState<G, H> {
    type Store = MemRepoStore;
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Abilities = MemAbilityStore;
    type Accounts = MemAccounts;

    fn repos(&self) -> &MemRepoStore {
        &self.repos
    }
    fn authn(&self) -> &Self::Authn {
        &self.tokens
    }
    fn abilities(&self) -> &MemAbilityStore {
        &self.abilities
    }
    fn accounts(&self) -> &MemAccounts {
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
    async fn branch_exists(&self, repo: RepoId, name: &str) -> bool {
        let qualified = format!("refs/heads/{name}");
        self.git
            .list_refs(repo, &qualified)
            .await
            .is_ok_and(|refs| refs.iter().any(|r| r.name.as_str() == qualified))
    }
}

impl<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static> AuthBackend for AppState<G, H> {
    type Tokens = MemTokenStore;
    type Clock = gitvault_auth::SystemClock;
    fn authenticator(&self) -> &TokenAuthenticator<MemTokenStore> {
        &self.tokens
    }
    fn config(&self) -> &ApiConfig {
        &self.api
    }
}

/// Every module's routes behind the middleware stack described in the
/// module docs. Unknown paths are the legacy JSON 404.
pub fn app<G: GitAdapter, H: PreReceiveHooks + Send + Sync + 'static>(state: Arc<AppState<G, H>>) -> Router {
    type S<G, H> = AppState<G, H>;
    let api = state.api.clone();
    let routes = Router::new()
        .merge(crate::router(state.clone()))
        .merge(auth::routes(state.clone()))
        .merge(repos::routes::<S<G, H>>().with_state(state.clone()))
        .merge(git_objects::routes::<S<G, H>>().with_state(state.clone()))
        .merge(branches::routes::<S<G, H>>().with_state(state.clone()))
        .merge(releases::routes::<S<G, H>>().with_state(state.clone()))
        .fallback(move || {
            let api = api.clone();
            async move { not_found(&api) }
        });
    platform::apply_after_request_id(routes, state.platform.clone())
        .layer(from_fn_with_state(state.clone(), auth::middleware::<S<G, H>>))
        .layer(from_fn(platform::request_id::request_id))
}

fn not_found(cfg: &ApiConfig) -> Response {
    ApiError::not_found().render(cfg)
}
