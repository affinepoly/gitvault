//! GitVault Pages endpoints.
//!
//! Ported from `app/api/repository_pages.rb`; JSON from
//! `app/api/serializer/repositories_dependency.rb` (`page_hash`,
//! `page_build_hash`, `pages_health_check_hash`) and
//! `app/api/serializer/pages_dependency.rb`. The model and rules are
//! `gitvault_pages`.
//!
//! Paths are the legacy internal ones (`/repositories/{id}/pages...`).
//! Mount with `.merge(gitvault_api_pages::routes::<B>().with_state(backend))`.

mod body;
mod handlers;
pub mod memory;
mod serial;

use std::sync::Arc;

use axum::routing::{get, post, put};
use axum::Router;
use serde_json::Value;

use gitvault_pages::domain_name::DomainNames;
use gitvault_api::Backend as _;
use gitvault_core::auth::{Decision, Principal};
use gitvault_core::ids::RepoId;
use gitvault_pages::ports::{
    decide_with_core, ActionsBridge, CertificateStore, CnameCommitter, HealthChecker, PagesAbility, PagesBuilder,
    PagesDeployer, PagesFiles, PagesRepoFacts, PagesStore, ProtectedDomainStore,
};
use gitvault_pages::settings::PagesSettings;

/// What the Pages handlers need: the API backend (repositories,
/// authentication, the core authorizer, config) and the Pages ports.
pub trait PagesBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Facts: PagesRepoFacts;
    type Store: PagesStore;
    type Certs: CertificateStore;
    type Domains: ProtectedDomainStore;
    type Names: DomainNames;
    type Files: PagesFiles;
    type Cname: CnameCommitter;
    type Builder: PagesBuilder;
    type Health: HealthChecker;
    type Deployer: PagesDeployer;
    type Actions: ActionsBridge;

    fn api(&self) -> &Self::Api;
    fn facts(&self) -> &Self::Facts;
    fn store(&self) -> &Self::Store;
    fn certificates(&self) -> &Self::Certs;
    fn domains(&self) -> &Self::Domains;
    fn names(&self) -> &Self::Names;
    fn files(&self) -> &Self::Files;
    fn cname_committer(&self) -> &Self::Cname;
    fn builder(&self) -> &Self::Builder;
    fn health(&self) -> &Self::Health;
    fn deployer(&self) -> &Self::Deployer;
    fn actions(&self) -> &Self::Actions;
    fn settings(&self) -> &PagesSettings;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// `control_access` with the Pages roles: the API backend's core
    /// authorizer on `ReadPages` / `WritePages` / `AdminPages`
    /// ([`decide_with_core`]).
    fn pages_decision(&self, p: &Principal, ability: PagesAbility, repo: RepoId) -> Decision {
        decide_with_core(self.api().authz(), p, ability, repo)
    }

    /// `user_hash(build.pusher)`. Users are not modelled here, so the
    /// default is `null`.
    fn user_json(&self, _user_id: u64) -> Value {
        Value::Null
    }
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: PagesBackend>() -> Router<Arc<B>> {
    site_routes::<B>().merge(health_routes::<B>()).merge(deployment_routes::<B>())
}

/// The site and build routes: site CRUD, the builds list, the latest
/// build, one build and build requests.
pub fn site_routes<B: PagesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // repos/get-pages, repos/create-pages-site, repos/update-information-about-pages-site,
        // repos/delete-pages-site
        .route(
            "/repositories/{id}/pages",
            get(get_site::<B>).post(create_site::<B>).put(update_site::<B>).delete(delete_site::<B>),
        )
        // repos/list-pages-builds, repos/request-pages-build
        .route("/repositories/{id}/pages/builds", get(list_builds::<B>).post(request_build::<B>))
        // repos/get-latest-pages-build
        .route("/repositories/{id}/pages/builds/latest", get(latest_build::<B>))
        // repos/get-pages-build
        .route("/repositories/{id}/pages/builds/{build_id}", get(get_build::<B>))
}

/// The DNS health check (the [`HealthChecker`] port).
pub fn health_routes<B: PagesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    // repos/get-pages-health-check
    Router::new().route("/repositories/{id}/pages/health", get(health::<B>))
}

/// The deployment routes (the [`PagesDeployer`] and [`ActionsBridge`] ports).
pub fn deployment_routes<B: PagesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // unreleased legacy route, repos/create-pages-deployment
        .route("/repositories/{id}/pages/deployment", post(create_deployment::<B>))
        .route("/repositories/{id}/pages/deployments", post(create_deployment::<B>))
        .merge(deployment_status_routes::<B>())
}

/// The deployment status and cancel routes: they read and write deployment
/// statuses through the [`PagesDeployer`] port and need no Actions token.
pub fn deployment_status_routes<B: PagesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // unreleased legacy route, repos/get-pages-deployment
        .route("/repositories/{id}/pages/deployment/status/{deployment_id}", get(get_deployment::<B>))
        .route("/repositories/{id}/pages/deployments/{deployment_id}", get(get_deployment::<B>))
        // unreleased legacy route, repos/cancel-pages-deployment
        .route("/repositories/{id}/pages/deployment/cancel/{deployment_id}", put(cancel_deployment::<B>))
        .route("/repositories/{id}/pages/deployments/{deployment_id}/cancel", post(cancel_deployment::<B>))
}
