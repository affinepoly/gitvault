//! Actions REST API over `gitvault-actions`, served under the legacy internal
//! paths `/repositories/{id}/...`.
//!
//! Ported from `app/api/{workflows,workflow_runs,jobs,artifacts,actions_secrets,
//! environment_secrets,actions_variables,environment_actions_variables,
//! repository_runners,repository_actions_permissions,actions_cache}.rb` and the
//! serializers in `app/api/serializer/{workflows,jobs,artifacts,actions_secrets,
//! actions_variables,actions_runners,actions_permissions,actions_cache}_dependency.rb`.
//!
//! Rules (run state machine, rerun/approve/cancel, secret and variable
//! validation, retention, runner labels) live in the domain crate; this crate
//! does request parsing, access control, ports for the Rails rows the domain
//! does not model ([`ActionsStore`]) and the external dispatch call
//! ([`WorkflowDispatcher`]), and the legacy JSON.
//!
//! Mount with `.merge(gitvault_api_actions::routes::<B>().with_state(backend))`,
//! or [`store_routes`] where Launch, the runner token signer or the results
//! service are not wired (see there).

mod access;
mod body;
pub mod memory;
pub mod ports;
mod runners;
mod runs;
mod secrets;
mod settings;
mod workflows;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post, put};
use axum::Router;
use serde_json::Value;

use gitvault_actions::ports::{CredentialStore, RunService, RunStore, RunnerService, SecretKeys, TokenSigner};
use gitvault_actions::run::RunFlags;
use gitvault_api::ApiConfig;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoDirectory;
use gitvault_core::StorageError;

pub use memory::{MemActionsBackend, MemActionsStore, MemDispatcher};
pub use ports::{ActionsStore, WorkflowDispatcher};

/// Everything the Actions endpoints need.
pub trait ActionsBackend: Send + Sync + 'static {
    type Authn: Authenticator;
    type Authz: Authorizer;
    type Dir: RepoDirectory + Send + Sync;
    type Store: ActionsStore;
    type Runs: RunStore + Send + Sync;
    type RunSvc: RunService + Send + Sync;
    type Runners: RunnerService + Send + Sync;
    type Signer: TokenSigner + Send + Sync;
    type Keys: SecretKeys + Send + Sync;
    type Creds: CredentialStore + Send + Sync;
    type Dispatch: WorkflowDispatcher;

    fn authn(&self) -> &Self::Authn;
    fn authz(&self) -> &Self::Authz;
    fn directory(&self) -> &Self::Dir;
    fn store(&self) -> &Self::Store;
    fn runs(&self) -> &Self::Runs;
    fn run_service(&self) -> &Self::RunSvc;
    fn runners(&self) -> &Self::Runners;
    fn signer(&self) -> &Self::Signer;
    fn keys(&self) -> &Self::Keys;
    fn credentials(&self) -> &Self::Creds;
    fn dispatcher(&self) -> &Self::Dispatch;
    fn config(&self) -> &ApiConfig;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// `repo.public?`, used by `forbid: repo.public?`. `RepoInfo` has no
    /// visibility yet, so the default is private.
    fn repo_public(&self, _repo: RepoId) -> bool {
        false
    }
    /// Legacy feature flags that change run rules.
    fn run_flags(&self, _repo: RepoId) -> RunFlags {
        RunFlags::default()
    }
    /// `repo_self_hosted_runners_disabled_by_owner?`.
    fn repo_runners_disabled_by_owner(&self, _repo: RepoId) -> bool {
        false
    }
    /// `simple_user_hash(user)`. Users are not modelled here; `null`.
    fn user_json(&self, _user_id: u64) -> Value {
        Value::Null
    }
    /// `simple_repository_hash(repo)`; `null` by default.
    fn repository_json(&self, _repo: RepoId) -> Value {
        Value::Null
    }

    /// The environment id for a name (`Environment.find_by(repository:,
    /// name:)`), for environment secrets and variables.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `name`: the environment name from the path.
    ///
    /// # Returns
    /// The id, `None` when the repository has no such environment. By
    /// default the Actions store answers ([`ActionsStore::environment_id`]).
    ///
    /// # Errors
    /// The store failed.
    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        self.store().environment_id(repo, name)
    }
}

/// Every route, without state. Legacy operation ids in comments.
pub fn routes<B: ActionsBackend>() -> Router<Arc<B>> {
    build::<B>(true)
}

/// The routes answered from the stores and the secret keys alone; the
/// others need a service a deployment may not have yet:
///
/// - workflow dispatch, and approve / rerun / retry / rerun-failed-jobs /
///   cancel / force-cancel: Launch ([`WorkflowDispatcher`], `RunService`);
/// - runner registration and removal tokens: the token signer
///   (`TokenSigner`);
/// - run log downloads: the results service, and `:read_actions_downloads`
///   (never public, `actions_access.rb:17-22`), which the core does not
///   model.
///
/// Environment secrets and variables are store routes: they need the
/// granular `environments` permission (`ReadEnvironments` /
/// `WriteEnvironments`), and the environment comes from
/// [`ActionsBackend::environment_id`].
pub fn store_routes<B: ActionsBackend>() -> Router<Arc<B>> {
    build::<B>(false)
}

fn build<B: ActionsBackend>(all: bool) -> Router<Arc<B>> {
    let r = "/repositories/{id}";
    let mut router = Router::new()
        // workflows.rb
        .route(&format!("{r}/actions/workflows"), get(workflows::list::<B>))
        .route(&format!("{r}/actions/workflows/{{workflow_id}}"), get(workflows::get_one::<B>))
        .route(&format!("{r}/actions/workflows/{{workflow_id}}/enable"), put(workflows::enable::<B>))
        .route(&format!("{r}/actions/workflows/{{workflow_id}}/disable"), put(workflows::disable::<B>))
        // workflow_runs.rb
        .route(&format!("{r}/actions/workflows/{{workflow_id}}/runs"), get(runs::list_for_workflow::<B>))
        .route(&format!("{r}/actions/runs"), get(runs::list::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}"), get(runs::get_one::<B>).delete(runs::delete::<B>))
        // jobs.rb
        .route(&format!("{r}/actions/runs/{{run_id}}/jobs"), get(runs::list_jobs::<B>))
        .route(&format!("{r}/actions/jobs/{{job_id}}"), get(runs::get_job::<B>))
        // artifacts.rb
        .route(&format!("{r}/actions/artifacts"), get(runs::list_artifacts::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/artifacts"), get(runs::list_run_artifacts::<B>))
        .route(
            &format!("{r}/actions/artifacts/{{artifact_id}}"),
            get(runs::get_artifact::<B>).delete(runs::delete_artifact::<B>),
        )
        // actions_secrets.rb
        .route(&format!("{r}/actions/secrets/public-key"), get(secrets::public_key::<B>))
        .route(&format!("{r}/actions/secrets"), get(secrets::list_secrets::<B>))
        .route(
            &format!("{r}/actions/secrets/{{name}}"),
            get(secrets::get_secret::<B>).put(secrets::put_secret::<B>).delete(secrets::delete_secret::<B>),
        )
        // actions_variables.rb
        .route(
            &format!("{r}/actions/variables"),
            get(secrets::list_variables::<B>).post(secrets::create_variable::<B>),
        )
        .route(
            &format!("{r}/actions/variables/{{name}}"),
            get(secrets::get_variable::<B>).patch(secrets::update_variable::<B>).delete(secrets::delete_variable::<B>),
        )
        // repository_runners.rb
        .route(&format!("{r}/actions/runners"), get(runners::list::<B>))
        .route(
            &format!("{r}/actions/runners/{{runner_id}}"),
            get(runners::get_one::<B>).delete(runners::delete::<B>),
        )
        .route(
            &format!("{r}/actions/runners/{{runner_id}}/labels"),
            get(runners::list_labels::<B>)
                .post(runners::add_labels::<B>)
                .put(runners::set_labels::<B>)
                .delete(runners::remove_all_labels::<B>),
        )
        .route(&format!("{r}/actions/runners/{{runner_id}}/labels/{{name}}"), axum::routing::delete(runners::remove_label::<B>))
        // repository_actions_permissions.rb, actions_cache.rb
        .route(&format!("{r}/actions/permissions"), get(settings::get_permissions::<B>))
        .route(
            &format!("{r}/actions/permissions/artifact-and-log-retention"),
            get(settings::get_retention::<B>).put(settings::put_retention::<B>),
        )
        .route(&format!("{r}/actions/cache/usage"), get(settings::cache_usage::<B>))
        // environment_secrets.rb
        .route(&format!("{r}/environments/{{environment}}/secrets/public-key"), get(secrets::public_key::<B>))
        .route(&format!("{r}/environments/{{environment}}/secrets"), get(secrets::list_secrets::<B>))
        .route(
            &format!("{r}/environments/{{environment}}/secrets/{{name}}"),
            get(secrets::get_secret::<B>).put(secrets::put_secret::<B>).delete(secrets::delete_secret::<B>),
        )
        // environment_actions_variables.rb
        .route(
            &format!("{r}/environments/{{environment}}/variables"),
            get(secrets::list_variables::<B>).post(secrets::create_variable::<B>),
        )
        .route(
            &format!("{r}/environments/{{environment}}/variables/{{name}}"),
            get(secrets::get_variable::<B>).patch(secrets::update_variable::<B>).delete(secrets::delete_variable::<B>),
        );
    if !all {
        return router.route(&format!("{r}/actions/runs/{{run_id}}/logs"), axum::routing::delete(runs::delete_logs::<B>));
    }
    router = router
        .route(&format!("{r}/actions/workflows/{{workflow_id}}/dispatches"), post(workflows::dispatch::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/logs"), get(runs::logs::<B>).delete(runs::delete_logs::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/attempts/{{attempt}}/logs"), get(runs::attempt_logs::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/approve"), post(runs::approve::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/rerun"), post(runs::rerun::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/retry"), post(runs::retry::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/rerun-failed-jobs"), post(runs::rerun_failed::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/cancel"), post(runs::cancel::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/force-cancel"), post(runs::force_cancel::<B>))
        .route(&format!("{r}/actions/runners/registration-token"), post(runners::registration_token::<B>))
        .route(&format!("{r}/actions/runners/remove-token"), post(runners::remove_token::<B>));
    router
}
