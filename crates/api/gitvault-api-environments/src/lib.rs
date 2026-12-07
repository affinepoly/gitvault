//! Deployment environments REST API over `gitvault-environments`, served
//! under the legacy internal paths `/repositories/{id}/environments/...`.
//!
//! Ported from `app/api/{environments,deployment_branch_policies,
//! deployment_protection_rules}.rb` and
//! `app/api/serializer/environments_dependency.rb`. Environment secrets and
//! variables are served by `gitvault-api-actions` (they are Actions
//! credentials owned by the environment).
//!
//! | Verb | Path (after `/repositories/{id}/environments`) | Legacy |
//! |---|---|---|
//! | GET | `` | `environments.rb:8` |
//! | GET, PUT, DELETE | `/{environment}` | `environments.rb:25-63` |
//! | GET, POST | `/{environment}/deployment-branch-policies` | `deployment_branch_policies.rb:6-26` |
//! | GET, PUT, DELETE | `/{environment}/deployment-branch-policies/{branch_policy_id}` | `deployment_branch_policies.rb:55-101` |
//! | GET, POST | `/{environment}/deployment_protection_rules` | `deployment_protection_rules.rb:8, 85` |
//! | GET | `/{environment}/deployment_protection_rules/apps` | `deployment_protection_rules.rb:33` |
//! | GET, DELETE | `/{environment}/deployment_protection_rules/{protection_rule_id}` | `deployment_protection_rules.rb:58, 152` |
//!
//! Access (`control_access ..., forbid: repo.public?`): reads are
//! `:read_actions` (`ReadActions`, open on a public repository); the
//! environment itself, branch policies and custom rules are written with
//! `repo_administration_writer` / `repo_envionment_writer` (`EditRepo`);
//! the app list needs `:read_admin_actions` (`ReadAdministration`). A
//! caller who cannot see the repository gets 404; a denied caller gets
//! 403 on a public repository and 404 on a private one.
//!
//! Mount with `.merge(gitvault_api_environments::EnvironmentsApi::routes::<B>().with_state(backend))`.

mod body;
mod handlers;
mod request;
mod serial;

use std::future::{ready, Future};
use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_environments::{EnvironmentStore, Reviewer};

/// A GitVault App that can serve as a custom deployment protection rule
/// (`custom_deployment_rule_integration_hash`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleApp {
    pub id: u64,
    pub node_id: String,
    pub slug: String,
}

/// An app's installation on the repository's owner, as
/// `create-deployment-protection-rule` checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleAppInstallation {
    pub app: RuleApp,
    /// `installation.repository_ids(repository_ids: [repo.id]).any?`.
    pub on_repository: bool,
}

/// Everything the environment endpoints need from the application.
pub trait EnvironmentsBackend: Send + Sync + 'static {
    type Authn: Authenticator;
    type Authz: Authorizer;
    type Dir: RepoDirectory + Send + Sync;
    type Store: EnvironmentStore;

    /// The request authenticator.
    ///
    /// # Returns
    /// The authenticator.
    fn authn(&self) -> &Self::Authn;

    /// The repository authorizer (user ability intersected with the
    /// credential).
    ///
    /// # Returns
    /// The authorizer.
    fn authz(&self) -> &Self::Authz;

    /// The repository directory (`find_repo!`).
    ///
    /// # Returns
    /// The directory.
    fn directory(&self) -> &Self::Dir;

    /// The environment store.
    ///
    /// # Returns
    /// The store.
    fn store(&self) -> &Self::Store;

    /// URLs and documentation links.
    ///
    /// # Returns
    /// The API configuration.
    fn config(&self) -> &ApiConfig;

    /// The current time.
    ///
    /// # Returns
    /// Unix seconds.
    fn now(&self) -> i64;

    /// `repo.public?`.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Whether the repository is public; private by default.
    fn repo_public(&self, _repo: RepoId) -> bool {
        false
    }

    /// Resolves a requested reviewer (`Environment.resolve_reviewers`) and
    /// checks it may approve (`GateApprover#can_approve?`: a user with
    /// read access to the repository, or a closed team of the repository's
    /// organization with access to it, nested teams included).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `reviewer`: the requested user or team.
    ///
    /// # Returns
    /// `None` when no such user or team exists, else whether it may
    /// approve. Nobody exists by default.
    fn reviewer(&self, _repo: &RepoInfo, _reviewer: Reviewer) -> Option<bool> {
        None
    }

    /// `simple_user_hash` or `team_hash` of a reviewer, as JSON text with
    /// the legacy key order.
    ///
    /// # Parameters:
    /// - `reviewer`: the user or team.
    ///
    /// # Returns
    /// The JSON, or `None` (rendered `null`) when it no longer exists.
    fn reviewer_json(&self, _reviewer: Reviewer) -> Option<String> {
        None
    }

    /// The apps installed on the repository that subscribe to
    /// `deployment_protection_rule` and are not suspended
    /// (`custom_app_integrations`).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The apps; none by default.
    fn rule_apps(&self, _repo: &RepoInfo) -> Vec<RuleApp> {
        Vec::new()
    }

    /// An app by id, for rendering an enabled rule (`gate.integration`).
    ///
    /// # Parameters:
    /// - `integration_id`: the app.
    ///
    /// # Returns
    /// The app, or `None` when it was deleted.
    fn rule_app(&self, _integration_id: u64) -> Option<RuleApp> {
        None
    }

    /// The app's installation on the repository's owner
    /// (`IntegrationInstallation.find_by(integration_id:, target: owner)`).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `integration_id`: the app.
    ///
    /// # Returns
    /// The installation, or `None` when the app is not installed there.
    fn rule_app_installation(&self, _repo: &RepoInfo, _integration_id: u64) -> Option<RuleAppInstallation> {
        None
    }

    /// Called after an environment is deleted: its secrets and variables
    /// go with it (legacy's `environment.deleted` event).
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `environment_id`: the deleted environment.
    ///
    /// # Returns
    /// A future that completes when the credentials are gone.
    fn environment_deleted(&self, _repository_id: u64, _environment_id: u64) -> impl Future<Output = ()> + Send + '_ {
        ready(())
    }
}

/// The environment endpoints.
pub struct EnvironmentsApi;

impl EnvironmentsApi {
    /// Every route, without state. Legacy operation ids in comments.
    ///
    /// # Returns
    /// The router.
    pub fn routes<B: EnvironmentsBackend>() -> Router<Arc<B>> {
        use handlers::{Environments as E, Policies as P, ProtectionRules as R};
        let r = "/repositories/{id}/environments";
        Router::new()
            // repos/get-all-environments
            .route(r, get(E::list::<B>))
            // repos/get-environment, repos/create-or-update-environment,
            // repos/delete-an-environment
            .route(&format!("{r}/{{environment}}"), get(E::get_one::<B>).put(E::put::<B>).delete(E::delete::<B>))
            // repos/list-deployment-branch-policies,
            // repos/create-deployment-branch-policy
            .route(&format!("{r}/{{environment}}/deployment-branch-policies"), get(P::list::<B>).post(P::create::<B>))
            // repos/get-, repos/update-, repos/delete-deployment-branch-policy
            .route(
                &format!("{r}/{{environment}}/deployment-branch-policies/{{branch_policy_id}}"),
                get(P::get_one::<B>).put(P::update::<B>).delete(P::delete::<B>),
            )
            // repos/get-all-deployment-protection-rules,
            // repos/create-deployment-protection-rule
            .route(&format!("{r}/{{environment}}/deployment_protection_rules"), get(R::list::<B>).post(R::create::<B>))
            // repos/list-custom-deployment-rule-integrations
            .route(&format!("{r}/{{environment}}/deployment_protection_rules/apps"), get(R::apps::<B>))
            // repos/get-custom-deployment-protection-rule,
            // repos/disable-deployment-protection-rule
            .route(
                &format!("{r}/{{environment}}/deployment_protection_rules/{{protection_rule_id}}"),
                get(R::get_one::<B>).delete(R::delete::<B>),
            )
    }
}
