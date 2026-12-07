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
mod caches;
pub mod memory;
mod oidc;
mod org_permissions;
mod org_runners;
mod org_secrets;
pub mod ports;
mod reply;
mod required_workflows;
mod run_reviews;
mod runners;
mod runs;
mod scope;
mod secrets;
mod settings;
mod workflows;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post, put};
use axum::Router;
use serde_json::Value;

use gitvault_actions::ports::{
    ActionsConfigStore, CacheStore, CredentialStore, RunService, RunStore, RunnerService, SecretKeys, TokenSigner,
};
use gitvault_actions::run::RunFlags;
use gitvault_api::ApiConfig;
use gitvault_audit::AuditRecorder;
use gitvault_orgs::OrgStore;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoDirectory;
use gitvault_core::StorageError;

pub use memory::{MemActionsBackend, MemActionsStore, MemDispatcher};
pub use ports::{
    ActionsStore, DeploymentReview, EnvironmentRef, JobStep, OrgRepo, PendingDeployment, ReviewRequest, ReviewerRef, WorkflowDispatcher,
};

use caches::CachesApi;
use oidc::OidcApi;
use org_permissions::OrgPermissionsApi as P;
use org_runners::OrgRunnersApi as N;
use org_secrets::OrgSecretsApi;
use required_workflows::RequiredWorkflowsApi as W;
use run_reviews::RunReviewsApi as V;
use settings::RepoSettingsApi as S;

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
    /// Organization and repository Actions configuration.
    type Settings: ActionsConfigStore;
    /// The cache service.
    type Caches: CacheStore;
    /// Organizations (`find_org!`, owners).
    type Orgs: OrgStore + Send + Sync;
    /// Where settings changes are audited.
    type Audit: AuditRecorder;

    /// The Actions configuration store.
    ///
    /// # Returns
    /// The store.
    fn settings(&self) -> &Self::Settings;
    /// The cache service.
    ///
    /// # Returns
    /// The service.
    fn caches(&self) -> &Self::Caches;
    /// The organizations.
    ///
    /// # Returns
    /// The store.
    fn orgs(&self) -> &Self::Orgs;
    /// The audit log.
    ///
    /// # Returns
    /// The recorder.
    fn audit(&self) -> &Self::Audit;
    /// The organization that owns a repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The organization id; `None` for a user-owned repository.
    fn repo_org(&self, _repo: RepoId) -> Option<u64> {
        None
    }
    /// An organization's active repositories (`org.repositories`).
    ///
    /// # Parameters:
    /// - `org`: the organization id.
    ///
    /// # Returns
    /// The repositories, in any order.
    fn org_repositories(&self, _org: u64) -> Vec<OrgRepo> {
        Vec::new()
    }
    /// A user's login, for audit entries.
    ///
    /// # Parameters:
    /// - `user_id`: the user.
    ///
    /// # Returns
    /// The login, when known.
    fn user_login(&self, _user_id: u64) -> Option<String> {
        None
    }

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
    /// `simple_user_hash(user)`. Users are not modelled here; `null`.
    fn user_json(&self, _user_id: u64) -> Value {
        Value::Null
    }
    /// `simple_repository_hash(repo)`; `null` by default.
    fn repository_json(&self, _repo: RepoId) -> Value {
        Value::Null
    }
    /// `team_hash(team)`, for deployment reviewers.
    ///
    /// # Parameters:
    /// - `team`: the team id.
    ///
    /// # Returns
    /// The JSON; `null` by default.
    fn team_json(&self, team: u64) -> Value {
        let _ = team;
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
/// - runner registration and removal tokens (repository and
///   organization): the token signer (`TokenSigner`);
/// - run and job log downloads: the results service, and
///   `:read_actions_downloads` (never public, `actions_access.rb:17-22`),
///   which the core does not model;
/// - pending deployment reviews and the run's reviews: the run engine.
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
        // repository_actions_permissions.rb
        .route(&format!("{r}/actions/permissions"), get(S::get_permissions::<B>).put(S::put_permissions::<B>))
        .route(&format!("{r}/actions/permissions/selected-actions"), get(S::get_selected::<B>).put(S::put_selected::<B>))
        .route(&format!("{r}/actions/permissions/access"), get(S::get_access::<B>).put(S::put_access::<B>))
        .route(&format!("{r}/actions/permissions/workflow"), get(S::get_workflow::<B>).put(S::put_workflow::<B>))
        .route(
            &format!("{r}/actions/permissions/fork-pr-contributor-approval"),
            get(S::get_fork_approval::<B>).put(S::put_fork_approval::<B>),
        )
        .route(
            &format!("{r}/actions/permissions/fork-pr-workflows-private-repos"),
            get(S::get_fork_workflows::<B>).put(S::put_fork_workflows::<B>),
        )
        .route(
            &format!("{r}/actions/permissions/artifact-and-log-retention"),
            get(S::get_retention::<B>).put(S::put_retention::<B>),
        )
        // actions_cache.rb
        .route(&format!("{r}/actions/cache/usage"), get(CachesApi::usage::<B>))
        .route(&format!("{r}/actions/caches"), get(CachesApi::list::<B>).delete(CachesApi::delete_by_key::<B>))
        .route(&format!("{r}/actions/caches/{{cache_id}}"), axum::routing::delete(CachesApi::delete_by_id::<B>))
        // repository_oidc_custom_sub_claim_template.rb
        .route(&format!("{r}/actions/oidc/customization/sub"), get(OidcApi::get_repo::<B>).put(OidcApi::put_repo::<B>))
        // actions_secrets.rb, actions_variables.rb: organization credentials
        .route(&format!("{r}/actions/organization-secrets"), get(OrgSecretsApi::repo_secrets::<B>))
        .route(&format!("{r}/actions/organization-variables"), get(OrgSecretsApi::repo_variables::<B>))
        // required_workflows.rb
        .route(&format!("{r}/actions/required_workflows"), get(W::repo_read::<B>))
        .route(&format!("{r}/actions/required_workflows/{{required_workflow_id}}"), get(W::repo_read::<B>))
        .route(&format!("{r}/actions/required_workflows/{{required_workflow_id}}/timing"), get(W::repo_read::<B>))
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
        )
        .merge(OrgRoutes::build::<B>());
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
        .route(&format!("{r}/actions/runners/remove-token"), post(runners::remove_token::<B>))
        // jobs.rb, deployment_requests.rb, workflow_runs.rb (reviews)
        .route(&format!("{r}/actions/jobs/{{job_id}}/logs"), get(V::job_logs::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/pending_deployments"), get(V::pending::<B>).post(V::review::<B>))
        .route(&format!("{r}/actions/runs/{{run_id}}/approvals"), get(V::approvals::<B>))
        // organization_runners.rb
        .route("/organizations/{org}/actions/runners/registration-token", post(N::registration_token::<B>))
        .route("/organizations/{org}/actions/runners/remove-token", post(N::remove_token::<B>));
    router
}

/// The organization Actions routes, under `/organizations/{org}`.
pub struct OrgRoutes;

impl OrgRoutes {
    /// Every organization route this crate serves.
    ///
    /// # Returns
    /// The router, without state.
    pub fn build<B: ActionsBackend>() -> Router<Arc<B>> {
        let o = "/organizations/{org}/actions";
        Router::new()
            // organization_actions_secrets.rb
            .route(&format!("{o}/secrets/public-key"), get(OrgSecretsApi::public_key::<B>))
            .route(&format!("{o}/secrets"), get(OrgSecretsApi::list_secrets::<B>))
            .route(
                &format!("{o}/secrets/{{name}}"),
                get(OrgSecretsApi::get_secret::<B>).put(OrgSecretsApi::put_secret::<B>).delete(OrgSecretsApi::delete_secret::<B>),
            )
            .route(
                &format!("{o}/secrets/{{name}}/repositories"),
                get(OrgSecretsApi::list_secret_repositories::<B>).put(OrgSecretsApi::set_secret_repositories::<B>),
            )
            .route(
                &format!("{o}/secrets/{{name}}/repositories/{{repository_id}}"),
                put(OrgSecretsApi::add_secret_repository::<B>).delete(OrgSecretsApi::remove_secret_repository::<B>),
            )
            // organization_actions_variables.rb
            .route(&format!("{o}/variables"), get(OrgSecretsApi::list_variables::<B>).post(OrgSecretsApi::create_variable::<B>))
            .route(
                &format!("{o}/variables/{{name}}"),
                get(OrgSecretsApi::get_variable::<B>)
                    .patch(OrgSecretsApi::update_variable::<B>)
                    .delete(OrgSecretsApi::delete_variable::<B>),
            )
            .route(
                &format!("{o}/variables/{{name}}/repositories"),
                get(OrgSecretsApi::list_variable_repositories::<B>).put(OrgSecretsApi::set_variable_repositories::<B>),
            )
            .route(
                &format!("{o}/variables/{{name}}/repositories/{{repository_id}}"),
                put(OrgSecretsApi::add_variable_repository::<B>).delete(OrgSecretsApi::remove_variable_repository::<B>),
            )
            // organization_oidc_custom_sub_claim_template_api.rb
            .route(&format!("{o}/oidc/customization/sub"), get(OidcApi::get_org::<B>).put(OidcApi::put_org::<B>))
            // organization_actions_cache.rb
            .route(&format!("{o}/cache/usage"), get(CachesApi::org_usage::<B>))
            .route(&format!("{o}/cache/usage-by-repository"), get(CachesApi::org_usage_by_repo::<B>))
            .merge(Self::permissions::<B>())
            .merge(Self::runners::<B>())
            // required_workflows.rb
            .route(&format!("{o}/required_workflows"), get(W::org_read::<B>).post(W::org_write::<B>))
            .route(
                &format!("{o}/required_workflows/{{required_workflow_id}}"),
                get(W::org_read::<B>).patch(W::org_write::<B>).delete(W::org_write::<B>),
            )
            .route(
                &format!("{o}/required_workflows/{{required_workflow_id}}/repositories"),
                get(W::org_read::<B>).put(W::org_write::<B>),
            )
            .route(
                &format!("{o}/required_workflows/{{required_workflow_id}}/repositories/{{repository_id}}"),
                put(W::org_write::<B>).delete(W::org_write::<B>),
            )
    }

    /// organization_actions_permissions.rb.
    fn permissions<B: ActionsBackend>() -> Router<Arc<B>> {
        let o = "/organizations/{org}/actions/permissions";
        Router::new()
            .route(o, get(P::get_permissions::<B>).put(P::put_permissions::<B>))
            .route(&format!("{o}/repositories"), get(P::list_repositories::<B>).put(P::set_repositories::<B>))
            .route(
                &format!("{o}/repositories/{{repository_id}}"),
                put(P::enable_repository::<B>).delete(P::disable_repository::<B>),
            )
            .route(&format!("{o}/selected-actions"), get(P::get_selected::<B>).put(P::put_selected::<B>))
            .route(&format!("{o}/workflow"), get(P::get_workflow::<B>).put(P::put_workflow::<B>))
            .route(&format!("{o}/fork-pr-contributor-approval"), get(P::get_fork_approval::<B>).put(P::put_fork_approval::<B>))
            .route(&format!("{o}/fork-pr-workflows-private-repos"), get(P::get_fork_workflows::<B>).put(P::put_fork_workflows::<B>))
            .route(&format!("{o}/artifact-and-log-retention"), get(P::get_retention::<B>).put(P::put_retention::<B>))
            .route(&format!("{o}/self-hosted-runners"), get(P::get_runners::<B>).put(P::put_runners::<B>))
            .route(
                &format!("{o}/self-hosted-runners/repositories"),
                get(P::list_runner_repositories::<B>).put(P::set_runner_repositories::<B>),
            )
            .route(
                &format!("{o}/self-hosted-runners/repositories/{{repository_id}}"),
                put(P::enable_runner_repository::<B>).delete(P::disable_runner_repository::<B>),
            )
    }

    /// organization_runner_groups.rb, organization_runners.rb.
    fn runners<B: ActionsBackend>() -> Router<Arc<B>> {
        let g = "/organizations/{org}/actions/runner-groups";
        let n = "/organizations/{org}/actions/runners";
        Router::new()
            .route(g, get(N::list_groups::<B>).post(N::create_group::<B>))
            .route(
                &format!("{g}/{{group_id}}"),
                get(N::get_group::<B>).patch(N::update_group::<B>).delete(N::delete_group::<B>),
            )
            .route(&format!("{g}/{{group_id}}/repositories"), get(N::list_group_repositories::<B>).put(N::set_group_repositories::<B>))
            .route(
                &format!("{g}/{{group_id}}/repositories/{{repository_id}}"),
                put(N::add_group_repository::<B>).delete(N::remove_group_repository::<B>),
            )
            .route(&format!("{g}/{{group_id}}/runners"), get(N::list_group_runners::<B>).put(N::set_group_runners::<B>))
            .route(
                &format!("{g}/{{group_id}}/runners/{{runner_id}}"),
                put(N::add_group_runner::<B>).delete(N::remove_group_runner::<B>),
            )
            .route(n, get(N::list_runners::<B>))
            .route(&format!("{n}/{{runner_id}}"), get(N::get_runner::<B>).delete(N::delete_runner::<B>))
            .route(
                &format!("{n}/{{runner_id}}/labels"),
                get(N::list_labels::<B>).post(N::add_labels::<B>).put(N::set_labels::<B>).delete(N::remove_all_labels::<B>),
            )
            .route(&format!("{n}/{{runner_id}}/labels/{{name}}"), axum::routing::delete(N::remove_label::<B>))
    }
}
