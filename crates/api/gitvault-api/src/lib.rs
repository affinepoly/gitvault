//! HTTP API for the GitVault rewrite.
//!
//! Starts with the REST ref endpoints from `app/api/git_refs.rb`, served under
//! the legacy internal paths `/repositories/{id}/git/...`. Public URLs
//! (`/repos/{owner}/{repo}/...` and the other natural keys) are rewritten to
//! the internal paths before routing by [`rewrite`], as the legacy router
//! does (`lib/github/routers/api.rb`).

pub mod app;
pub mod auth;
pub mod branches;
pub mod encode;
pub mod git_objects;
pub mod releases;
pub mod repos;
mod extract_ref;
pub mod platform;
mod refs;
pub mod response;
pub mod rewrite;
pub mod shared;
pub mod stores;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RepoDirectory,
    RulesetStore, Transactional,
};

/// Deployment settings that appear in responses.
#[derive(Clone, Debug)]
pub struct ApiConfig {
    /// Base of `url` fields, such as `https://api.gitvault.com`.
    pub api_base: String,
    /// Base of `documentation_url`, such as `https://docs.gitvault.com`.
    pub docs_base: String,
}

/// Everything a request handler needs. Implemented by `Deps`.
pub trait Backend: Send + Sync + 'static {
    type Refs: RefStore + RefReader + Send + Sync;
    type Tx: Transactional + Send + Sync;
    type Reconcile: ReconcileQueue + Send + Sync;
    type Authz: Authorizer;
    type Authn: Authenticator;
    type Dir: RepoDirectory + Send + Sync;
    type Protections: ProtectionStore + Send + Sync;
    type Hooks: PreReceiveHooks + Send + Sync;
    type Rulesets: RulesetStore + Send + Sync;

    fn refs(&self) -> &Self::Refs;
    fn tx(&self) -> &Self::Tx;
    fn reconcile(&self) -> &Self::Reconcile;
    fn authz(&self) -> &Self::Authz;
    fn authn(&self) -> &Self::Authn;
    fn directory(&self) -> &Self::Dir;
    fn protections(&self) -> &Self::Protections;
    fn hooks(&self) -> &Self::Hooks;
    fn rulesets(&self) -> &Self::Rulesets;
    fn config(&self) -> &ApiConfig;

    /// `User.find_by_email(email)` rendered as `simple_user_hash`: the
    /// account a commit's author or committer email belongs to
    /// (`user_hash_by_email`, git_data_dependency.rb:199-209). The default
    /// knows no users.
    fn user_by_email(&self, _email: &str) -> Option<serde_json::Value> {
        None
    }
}

/// A `Backend` assembled from concrete adapters.
///
/// `S` (the ruleset store) defaults to the in-memory adapter so that code
/// naming `Deps` with eight parameters keeps compiling; a production
/// assembly must name a real store, since an empty one enforces no rulesets.
pub struct Deps<R, T, Q, Z, N, D, P, H, S = gitvault_core::memory::MemRulesets> {
    pub refs: R,
    pub tx: T,
    pub reconcile: Q,
    pub authz: Z,
    pub authn: N,
    pub directory: D,
    pub protections: P,
    pub hooks: H,
    pub rulesets: S,
    pub config: ApiConfig,
}

impl<R, T, Q, Z, N, D, P, H, S> Backend for Deps<R, T, Q, Z, N, D, P, H, S>
where
    R: RefStore + RefReader + Send + Sync + 'static,
    T: Transactional + Send + Sync + 'static,
    Q: ReconcileQueue + Send + Sync + 'static,
    Z: Authorizer + 'static,
    N: Authenticator + 'static,
    D: RepoDirectory + Send + Sync + 'static,
    P: ProtectionStore + Send + Sync + 'static,
    H: PreReceiveHooks + Send + Sync + 'static,
    S: RulesetStore + Send + Sync + 'static,
{
    type Refs = R;
    type Tx = T;
    type Reconcile = Q;
    type Authz = Z;
    type Authn = N;
    type Dir = D;
    type Protections = P;
    type Hooks = H;
    type Rulesets = S;

    fn refs(&self) -> &R {
        &self.refs
    }
    fn tx(&self) -> &T {
        &self.tx
    }
    fn reconcile(&self) -> &Q {
        &self.reconcile
    }
    fn authz(&self) -> &Z {
        &self.authz
    }
    fn authn(&self) -> &N {
        &self.authn
    }
    fn directory(&self) -> &D {
        &self.directory
    }
    fn protections(&self) -> &P {
        &self.protections
    }
    fn hooks(&self) -> &H {
        &self.hooks
    }
    fn rulesets(&self) -> &S {
        &self.rulesets
    }
    fn config(&self) -> &ApiConfig {
        &self.config
    }
}

/// The ref endpoints. Legacy operation ids in comments.
pub fn router<B: Backend>(backend: Arc<B>) -> Router {
    Router::new()
        // git/create-ref (POST), deprecated list (GET)
        .route(
            "/repositories/{id}/git/refs",
            get(refs::list_all::<B>).post(refs::create::<B>),
        )
        // git/get-all-refs (GET), git/update-ref (PATCH, POST, PUT), git/delete-ref (DELETE)
        .route(
            "/repositories/{id}/git/refs/{*name}",
            get(refs::get_all::<B>)
                .patch(refs::update::<B>)
                .post(refs::update::<B>)
                .put(refs::update::<B>)
                .delete(refs::delete::<B>),
        )
        // git/get-ref
        .route(
            "/repositories/{id}/git/ref/{*name}",
            get(refs::get_one::<B>),
        )
        // git/list-matching-refs. The legacy splat also matches an empty name.
        .route(
            "/repositories/{id}/git/matching-refs/{*name}",
            get(refs::matching::<B>),
        )
        .route(
            "/repositories/{id}/git/matching-refs/",
            get(refs::matching_all::<B>),
        )
        // internal extract-ref
        .route(
            "/repositories/{id}/git/extract-ref/{*rest}",
            get(extract_ref::extract_ref::<B>),
        )
        .with_state(backend)
        .layer(axum::middleware::map_response(accepted_repo_scope))
}

/// `@accepted_scopes = [:repo]` (`git_refs.rb:7`), for every ref endpoint.
async fn accepted_repo_scope(mut res: axum::response::Response) -> axum::response::Response {
    res.extensions_mut().insert(auth::AcceptedScopes(vec!["repo"]));
    res
}
