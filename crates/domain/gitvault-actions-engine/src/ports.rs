//! What the engine needs from the rest of the application: repository
//! facts, Actions settings, secrets and variables, the job token (an API
//! credential), environments, and log storage.

use std::collections::BTreeMap;
use std::future::Future;

use gitvault_actions::Timestamp;
use gitvault_environments::{Environment, Reviewer};

use crate::error::EngineError;
use crate::model::LogKey;

/// The repository facts jobs and tokens need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFacts {
    pub id: u64,
    pub name: String,
    pub owner_login: String,
    pub owner_id: u64,
    /// The owner is an organization.
    pub owner_is_org: bool,
    /// `public`, `private` or `internal`.
    pub visibility: String,
    pub default_branch: String,
}

impl RepoFacts {
    /// `owner/name`.
    ///
    /// # Returns
    /// The full name.
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner_login, self.name)
    }

    /// Whether the repository is public.
    ///
    /// # Returns
    /// `true` for public repositories.
    pub fn public(&self) -> bool {
        self.visibility == "public"
    }
}

/// The repository's effective Actions settings (repository over
/// organization, see `gitvault_actions::config`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionsSettings {
    /// Actions are enabled for the repository.
    pub enabled: bool,
    /// The default job token permissions are `write` (else `read`).
    pub default_write: bool,
    /// Pull requests from forks run workflows at all.
    pub fork_runs: bool,
    /// Private repositories: fork pull request runs get write tokens.
    pub fork_write_tokens: bool,
    /// Private repositories: fork pull request runs get secrets.
    pub fork_secrets: bool,
    /// Fork pull request runs from outside collaborators wait for an
    /// approval.
    pub fork_approval_required: bool,
    /// The OIDC subject claim keys (the effective template).
    pub oidc_claim_keys: Vec<String>,
    /// Repository-level runners are disabled by the organization.
    pub repo_runners_disabled: bool,
}

impl Default for ActionsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            default_write: false,
            fork_runs: true,
            fork_write_tokens: false,
            fork_secrets: false,
            fork_approval_required: true,
            oidc_claim_keys: vec!["repo".into(), "context".into()],
            repo_runners_disabled: false,
        }
    }
}

/// What a job token is issued for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobTokenRequest {
    pub repository_id: u64,
    pub owner_id: u64,
    pub owner_is_org: bool,
    /// The user the run acts for.
    pub actor_id: u64,
    /// Scope → `read` or `write` (only scopes the API knows).
    pub permissions: BTreeMap<String, String>,
    pub expires_at: Timestamp,
}

/// An issued job token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedJobToken {
    /// The raw token, sent once in the job message.
    pub token: String,
    /// What [`EngineHost::revoke_job_token`] takes.
    pub handle: u64,
}

/// The application side of the engine.
pub trait EngineHost: Send + Sync {
    /// A repository's facts.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    ///
    /// # Returns
    /// The facts, or `None` when the repository is gone.
    fn repo_facts(&self, repo: u64) -> impl Future<Output = Option<RepoFacts>> + Send + '_;

    /// A user's login.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The login, when known.
    fn user_login(&self, user: u64) -> Option<String>;

    /// Whether a user may write to the repository (collaborators do not
    /// need fork approvals).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `user`: the user.
    ///
    /// # Returns
    /// `true` for users with write access.
    fn user_can_write(&self, repo: &RepoFacts, user: u64) -> impl Future<Output = bool> + Send + '_;

    /// The repository's effective Actions settings.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The settings.
    fn settings(&self, repo: &RepoFacts) -> impl Future<Output = ActionsSettings> + Send + '_;

    /// The secrets a job may read: repository, organization (visible to
    /// the repository), then environment; later names win.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `environment_id`: the job's environment, if any.
    ///
    /// # Returns
    /// Name → plaintext value.
    ///
    /// # Errors
    /// When a stored secret cannot be opened (the job fails).
    fn job_secrets(
        &self,
        repo: &RepoFacts,
        environment_id: Option<u64>,
    ) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_;

    /// The configuration variables a job may read, in the same order.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `environment_id`: the job's environment, if any.
    ///
    /// # Returns
    /// Name → value.
    ///
    /// # Errors
    /// The store's failure.
    fn job_variables(
        &self,
        repo: &RepoFacts,
        environment_id: Option<u64>,
    ) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_;

    /// Issues the job token (`GITHUB_TOKEN`): an API and git credential
    /// limited to the repository and the job's permissions.
    ///
    /// # Parameters:
    /// - `request`: what the token is for.
    ///
    /// # Returns
    /// The token and its handle.
    ///
    /// # Errors
    /// When the token store fails.
    fn issue_job_token(&self, request: JobTokenRequest) -> impl Future<Output = Result<IssuedJobToken, EngineError>> + Send + '_;

    /// Revokes a job token at the end of its job.
    ///
    /// # Parameters:
    /// - `handle`: from [`IssuedJobToken::handle`].
    fn revoke_job_token(&self, handle: u64) -> impl Future<Output = ()> + Send + '_;

    /// An environment of the repository, created when missing (as legacy
    /// creates it on the first deployment).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `name`: the environment name.
    ///
    /// # Returns
    /// The environment.
    ///
    /// # Errors
    /// When the name is invalid or the store fails.
    fn environment(&self, repo: u64, name: String) -> impl Future<Output = Result<Environment, EngineError>> + Send + '_;

    /// Whether a branch is protected (for `protected_branches` policies).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `branch`: the branch name.
    ///
    /// # Returns
    /// `true` when a protection or ruleset covers it.
    fn branch_protected(&self, repo: u64, branch: String) -> impl Future<Output = bool> + Send + '_;

    /// Whether a user is (or is in) a required reviewer.
    ///
    /// # Parameters:
    /// - `user`: the user.
    /// - `reviewer`: a user or a team.
    ///
    /// # Returns
    /// `true` when the user is the reviewer or a member of the team.
    fn is_reviewer(&self, user: u64, reviewer: Reviewer) -> impl Future<Output = bool> + Send + '_;
}

/// Where logs are kept.
pub trait LogStore: Send + Sync {
    /// Writes a log blob: replaces it, or appends to it.
    ///
    /// # Parameters:
    /// - `key`: which log.
    /// - `data`: the bytes.
    /// - `append`: append instead of replacing.
    ///
    /// # Returns
    /// The blob's size afterwards.
    ///
    /// # Errors
    /// When the blob cannot be written.
    fn write(&self, key: &LogKey, data: Vec<u8>, append: bool) -> impl Future<Output = Result<u64, EngineError>> + Send + '_;

    /// The size of a log blob.
    ///
    /// # Parameters:
    /// - `key`: which log.
    ///
    /// # Returns
    /// The size, or `None` when it does not exist.
    ///
    /// # Errors
    /// When the store fails.
    fn size(&self, key: &LogKey) -> impl Future<Output = Result<Option<u64>, EngineError>> + Send + '_;

    /// Reads a log blob.
    ///
    /// # Parameters:
    /// - `key`: which log.
    ///
    /// # Returns
    /// The bytes, or `None`.
    ///
    /// # Errors
    /// When the store fails.
    fn read(&self, key: &LogKey) -> impl Future<Output = Result<Option<Vec<u8>>, EngineError>> + Send + '_;

    /// Deletes every log of a job.
    ///
    /// # Parameters:
    /// - `job_id`: the job.
    ///
    /// # Errors
    /// When the store fails.
    fn delete_job(&self, job_id: u64) -> impl Future<Output = Result<(), EngineError>> + Send + '_;
}
