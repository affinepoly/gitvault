//! REST endpoints over `gitvault-checks`: commit statuses
//! (`app/api/statuses.rb`), check runs (`app/api/check_runs.rb`), check suites
//! (`app/api/check_suites.rb`), deployments (`app/api/deployments.rb`) and
//! deployment statuses (`app/api/deployment_statuses.rb`).
//!
//! Paths are the legacy internal `/repositories/{id}/...` ones. Mount with
//! `.merge(gitvault_api_checks::routes::<B>().with_state(backend))`.
//!
//! `commits/*/check-runs` and `commits/*/check-suites` share their path with
//! get-commit (`/repositories/{id}/commits/{*ref}`), which axum cannot route
//! twice. [`commit_suffix`] is the handler for those two suffixes; the app
//! router must call it for a splat ending in one of [`COMMIT_SUFFIXES`] and
//! get-commit otherwise. [`commit_routes`] mounts it alone, for a router that
//! has no get-commit (tests, or this crate on its own).

mod checks;
mod common;
mod deployments;
pub mod memory;
mod serial;
mod statuses;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;
use serde_json::Value;

use gitvault_api::Backend;
use gitvault_checks::check::CheckRun;
use gitvault_checks::deployment::Deployment;
use gitvault_checks::ports::{CheckStore, DeploymentStore, StatusStore};
use gitvault_checks::status::CommitStatus;
use gitvault_core::ports::RepoInfo;
use gitvault_core::{Oid, RepoId, StorageError};
use gitvault_git::compare::CompareReader;

pub use checks::commit_suffix;
/// The domain crate, for embedders that name its store types.
pub use gitvault_checks;

/// The get-commit splat suffixes this crate owns (`check_runs.rb:46`,
/// `check_suites.rb:79`).
pub const COMMIT_SUFFIXES: &[&str] = &["/check-runs", "/check-suites"];

/// What the checks endpoints need beyond `Backend`.
///
/// The query methods below `commits` cover reads the `gitvault-checks` ports
/// do not offer yet (listing every status of a sha, a check run by id,
/// listing and deleting deployments); they belong on those ports.
pub trait ChecksBackend: Backend {
    type Statuses: StatusStore + Send + Sync;
    type Checks: CheckStore + Send + Sync;
    type Deployments: DeploymentStore + Send + Sync;
    /// `repo.ref_to_sha` / `find_commit!`, and commit summaries for
    /// `head_commit`.
    type Commits: CompareReader;

    fn statuses(&self) -> &Self::Statuses;
    fn checks(&self) -> &Self::Checks;
    fn deployments(&self) -> &Self::Deployments;
    fn commits(&self) -> &Self::Commits;
    /// Seconds since the epoch.
    fn now(&self) -> u64;

    /// Every status of a sha, newest first (`Statuses.domain.list_for_sha`).
    fn statuses_for_sha<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a;

    /// `Checks.domain.check_runs.for_id(id, repository_id:)`.
    fn check_run(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<CheckRun>, StorageError>> + Send + '_;

    /// `repo.deployments`, newest first.
    fn list_deployments(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Deployment>, StorageError>> + Send + '_;

    /// `deployment.destroy!` (with its statuses).
    fn delete_deployment(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// The GitVault App behind an installation (`current_integration.id`).
    fn installation_app_id(&self, installation_id: u64) -> Option<u64>;

    /// `repo.public?`. Decides 403 versus 404 on the check endpoints
    /// (`forbid: repo.public?`). Defaults to private.
    fn is_public(&self, _repo: RepoId) -> bool {
        false
    }

    /// `user_hash(user)`. Users are not modelled here; defaults to `null`.
    fn user_json(&self, _user_id: u64) -> Value {
        Value::Null
    }

    /// `integration_hash(app)`; defaults to `null`.
    fn app_json(&self, _app_id: u64) -> Value {
        Value::Null
    }

    /// `simple_repository_hash(repo)`; defaults to `null`.
    fn repository_json(&self, _repo: &RepoInfo) -> Value {
        Value::Null
    }

    /// `status_avatar_url`: the OAuth app's avatar, else the creator's.
    fn avatar_url(&self, _creator_id: u64, _integration_id: Option<u64>) -> Option<String> {
        None
    }

    /// `GitVault.url`.
    fn web_base(&self) -> String {
        gitvault_api::shared::web_base_from_api(&self.config().api_base)
    }
}

/// The routes, without state. See the module docs for `commits/*/...`.
pub fn routes<B: ChecksBackend>() -> Router<Arc<B>> {
    Router::new()
        // repos/list-commit-statuses-for-ref (GET), repos/create-commit-status (POST)
        .route("/repositories/{id}/statuses/{*rest}", get(statuses::list::<B>).post(statuses::create::<B>))
        // repos/get-combined-status-for-ref
        .route("/repositories/{id}/status/{*rest}", get(statuses::combined::<B>))
        // checks/create
        .route("/repositories/{id}/check-runs", post(checks::create_run::<B>))
        // checks/get, checks/update
        .route("/repositories/{id}/check-runs/{run_id}", get(checks::get_run::<B>).patch(checks::update_run::<B>))
        // checks/create-suite
        .route("/repositories/{id}/check-suites", post(checks::create_suite::<B>))
        // checks/get-suite
        .route("/repositories/{id}/check-suites/{suite_id}", get(checks::get_suite::<B>))
        // checks/list-for-suite
        .route("/repositories/{id}/check-suites/{suite_id}/check-runs", get(checks::list_for_suite::<B>))
        // repos/list-deployments, repos/create-deployment
        .route("/repositories/{id}/deployments", get(deployments::list::<B>).post(deployments::create::<B>))
        // repos/get-deployment, repos/delete-deployment
        .route(
            "/repositories/{id}/deployments/{deployment_id}",
            get(deployments::get_one::<B>).delete(deployments::delete::<B>),
        )
        // repos/list-deployment-statuses, repos/create-deployment-status
        .route(
            "/repositories/{id}/deployments/{deployment_id}/statuses",
            get(deployments::list_statuses::<B>).post(deployments::create_status::<B>),
        )
        // repos/get-deployment-status
        .route(
            "/repositories/{id}/deployments/{deployment_id}/statuses/{status_id}",
            get(deployments::get_status::<B>),
        )
}

/// `commits/*/check-runs` and `commits/*/check-suites` alone, for a router
/// without get-commit.
pub fn commit_routes<B: ChecksBackend>() -> Router<Arc<B>> {
    Router::new().route("/repositories/{id}/commits/{*rest}", get(commit_suffix::<B>))
}
