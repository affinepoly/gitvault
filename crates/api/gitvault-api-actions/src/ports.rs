//! Ports for what the API reads that the domain crate does not model: the
//! display columns of workflow, run, job and artifact rows, environments,
//! repository Actions settings, cache usage and log locations; and the Launch
//! `run_workflow` call behind workflow dispatch.

use std::future::Future;

use serde_json::Value;

use gitvault_actions::policy::AllowedActions;
use gitvault_actions::ports::Upstream;
use gitvault_actions::run::{Conclusion, Status};
use gitvault_actions::storage::Artifact;
use gitvault_actions::workflow::Workflow;
use gitvault_actions::Timestamp;
use gitvault_core::StorageError;

/// An `actions_workflows` row with its timestamps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowRow {
    pub workflow: Workflow,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The display columns of a workflow run (`simple_workflow_run_hash`,
/// workflows_dependency.rb:91-121). Status and attempts come from `RunStore`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunDetails {
    pub id: u64,
    pub workflow_id: u64,
    pub name: String,
    pub head_branch: Option<String>,
    pub head_sha: String,
    pub event: String,
    pub display_title: String,
    pub check_suite_id: u64,
    pub actor_id: Option<u64>,
    pub triggering_actor_id: Option<u64>,
}

/// A job (check run + workflow job run) as `job_hash` renders it
/// (jobs_dependency.rb:11-77).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobDetails {
    pub id: u64,
    pub run_id: u64,
    pub run_attempt: u32,
    pub name: String,
    pub head_sha: String,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub labels: Vec<String>,
    pub runner_id: Option<u64>,
    pub runner_name: Option<String>,
    pub runner_group_id: Option<u64>,
    pub runner_group_name: Option<String>,
}

/// Repository-level Actions configuration (`Configurable::ActionsPolicy`,
/// `Configurable::ActionsRetentionLimit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoActionsSettings {
    pub enabled: bool,
    pub allowed_actions: AllowedActions,
    pub sha_pinning_required: bool,
    /// The repository's own retention setting, if any.
    pub retention_days: Option<u32>,
    /// The owner's (org/enterprise) effective limit, if it sets one.
    pub owner_retention_limit: Option<u32>,
    /// `repo.organization.present?`.
    pub in_organization: bool,
}

impl Default for RepoActionsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            allowed_actions: AllowedActions::All,
            sha_pinning_required: false,
            retention_days: None,
            owner_retention_limit: None,
            in_organization: false,
        }
    }
}

/// `ActionsCacheUsage.get_repo_cache_usage` (actions_cache.rb:93).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheUsage {
    pub active_caches_size_in_bytes: u64,
    pub active_caches_count: u64,
}

/// Rails-owned rows and settings read by the endpoints.
pub trait ActionsStore: Send + Sync {
    /// Non-deleted workflows of a repository, by id.
    fn workflows(&self, repo: u64) -> impl Future<Output = Result<Vec<WorkflowRow>, StorageError>> + Send + '_;
    fn save_workflow(&self, row: WorkflowRow) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// Runs of a repository, newest first.
    fn runs(&self, repo: u64) -> impl Future<Output = Result<Vec<RunDetails>, StorageError>> + Send + '_;
    /// `hard_delete` (workflow_run.rb:503). `true` when a row went away.
    fn delete_run(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// Jobs of a run (all attempts), in id order.
    fn jobs(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<Vec<JobDetails>, StorageError>> + Send + '_;
    fn job(&self, repo: u64, job_id: u64) -> impl Future<Output = Result<Option<JobDetails>, StorageError>> + Send + '_;
    /// Artifacts of a repository, newest first.
    fn artifacts(&self, repo: u64) -> impl Future<Output = Result<Vec<Artifact>, StorageError>> + Send + '_;
    fn delete_artifact(&self, repo: u64, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// The environment id for a name (`find_environment!`), if it exists.
    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_;
    fn settings(&self, repo: u64) -> impl Future<Output = Result<RepoActionsSettings, StorageError>> + Send + '_;
    fn save_settings(&self, repo: u64, s: RepoActionsSettings) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    fn cache_usage(&self, repo: u64) -> impl Future<Output = Result<CacheUsage, StorageError>> + Send + '_;
    /// A short-lived URL for the logs archive of a run attempt (`None` for the
    /// latest attempt), from the results service. `None` when no logs exist.
    fn logs_url(&self, repo: u64, run_id: u64, attempt: Option<u32>)
        -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
    /// Deletes a run's logs. `true` when something was deleted.
    fn delete_logs(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Git ref resolution, workflow file parsing and Launch's `run_workflow`
/// (`repo.dispatch_workflow_event`, workflows.rb:56-116).
pub trait WorkflowDispatcher: Send + Sync {
    /// `repo.refs.find(ref)`: the qualified name, or `None`.
    fn resolve_ref(&self, repo: u64, r#ref: String) -> impl Future<Output = Option<String>> + Send + '_;
    /// `ParsedWorkflow#has_workflow_dispatch_trigger?` for the file at the ref.
    fn has_dispatch_trigger(&self, repo: u64, path: String, qualified_ref: String) -> impl Future<Output = bool> + Send + '_;
    /// Starts the run. Returns the workflow run id.
    fn dispatch(&self, repo: u64, actor_id: u64, path: String, qualified_ref: String, inputs: Value)
        -> impl Future<Output = Result<u64, Upstream>> + Send + '_;
}
