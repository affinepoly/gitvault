//! Ports for what the API reads that the domain crate does not model: the
//! display columns of workflow, run, job and artifact rows, environments,
//! organization repositories and log locations; and the Launch
//! `run_workflow` call behind workflow dispatch.

use std::future::Future;

use serde_json::Value;

use gitvault_actions::ports::Upstream;
use gitvault_actions::ActionsError;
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
    /// The job's steps as the runner reported them.
    pub steps: Vec<JobStep>,
}

/// One step of a job (`steps[]` of `job_hash`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobStep {
    /// The step's name.
    pub name: String,
    /// Its status.
    pub status: Status,
    /// Its conclusion, once completed.
    pub conclusion: Option<Conclusion>,
    /// Its 1-based number.
    pub number: u32,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it completed.
    pub completed_at: Option<Timestamp>,
}

/// A repository of an organization, as the organization endpoints list it
/// (`org.repositories`).
#[derive(Clone, Debug, PartialEq)]
pub struct OrgRepo {
    /// The repository id.
    pub id: u64,
    /// `owner/name`, the sort key of `sorted_by(:full_name, "asc")`.
    pub full_name: String,
    /// `repo.public?`.
    pub public: bool,
    /// `simple_repository_hash(repo)`.
    pub json: Value,
}

/// An environment as `simple_environment_hash` renders it
/// (environments_dependency.rb:54-68).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentRef {
    pub id: u64,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub can_admins_bypass: bool,
}

/// A required reviewer of a pending deployment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewerRef {
    /// A user, by id.
    User(u64),
    /// A team, by id.
    Team(u64),
}

/// A deployment of a run waiting on an environment's protection rules
/// (`graphql_deployment_request_hash`, deployment_requests_dependency.rb:26-37).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeployment {
    pub environment: EnvironmentRef,
    /// The wait timer, in minutes (0 without one).
    pub wait_timer: u32,
    pub wait_timer_started_at: Option<Timestamp>,
    /// The caller may approve or reject it.
    pub current_user_can_approve: bool,
    pub reviewers: Vec<ReviewerRef>,
}

/// A review of a run's pending deployments (`gate_approval_log_hash`,
/// workflows_dependency.rb:74-83).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentReview {
    pub user_id: u64,
    /// `approved` or `rejected`.
    pub state: String,
    pub comment: String,
    pub environments: Vec<EnvironmentRef>,
}

/// What `POST .../pending_deployments` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRequest {
    pub environment_ids: Vec<u64>,
    /// `state: approved` (else `rejected`).
    pub approve: bool,
    pub comment: String,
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
    /// A short-lived URL for the logs archive of a run attempt (`None` for the
    /// latest attempt), from the results service. `None` when no logs exist.
    fn logs_url(&self, repo: u64, run_id: u64, attempt: Option<u32>)
        -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
    /// Deletes a run's logs. `true` when something was deleted.
    fn delete_logs(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// The ZIP archive of a run attempt's logs, when the store serves it
    /// itself rather than through [`ActionsStore::logs_url`].
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `run_id`: the run.
    /// - `attempt`: the attempt; `None` for the latest.
    ///
    /// # Returns
    /// The archive bytes, or `None` (the default) to fall back to
    /// [`ActionsStore::logs_url`].
    ///
    /// # Errors
    /// The store failed.
    fn logs_archive(&self, repo: u64, run_id: u64, attempt: Option<u32>)
        -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + '_ {
        let _ = (repo, run_id, attempt);
        std::future::ready(Ok(None))
    }

    /// A job's log as plain text.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `job_id`: the job.
    ///
    /// # Returns
    /// The log, or `None` when the job or its log does not exist (the
    /// default).
    ///
    /// # Errors
    /// The store failed.
    fn job_log(&self, repo: u64, job_id: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + '_ {
        let _ = (repo, job_id);
        std::future::ready(Ok(None))
    }

    /// The deployments of a run waiting for a review.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `run_id`: the run.
    /// - `user`: the caller, for `current_user_can_approve`.
    ///
    /// # Returns
    /// The pending deployments (none by default).
    ///
    /// # Errors
    /// The store failed.
    fn pending_deployments(&self, repo: u64, run_id: u64, user: Option<u64>)
        -> impl Future<Output = Result<Vec<PendingDeployment>, StorageError>> + Send + '_ {
        let _ = (repo, run_id, user);
        std::future::ready(Ok(Vec::new()))
    }

    /// Approves or rejects pending deployments of a run.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `run_id`: the run.
    /// - `user`: the reviewer.
    /// - `review`: the decision.
    ///
    /// # Returns
    /// The environments reviewed.
    ///
    /// # Errors
    /// [`ActionsError::Invalid`] when an environment does not wait for the
    /// user's review; [`ActionsError::NotFound`] by default.
    fn review_deployments(&self, repo: u64, run_id: u64, user: u64, review: ReviewRequest)
        -> impl Future<Output = Result<Vec<EnvironmentRef>, ActionsError>> + Send + '_ {
        let _ = (repo, run_id, user, review);
        std::future::ready(Err(ActionsError::NotFound))
    }

    /// The reviews of a run's deployments, newest first.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The reviews (none by default).
    ///
    /// # Errors
    /// The store failed.
    fn deployment_reviews(&self, repo: u64, run_id: u64)
        -> impl Future<Output = Result<Vec<DeploymentReview>, StorageError>> + Send + '_ {
        let _ = (repo, run_id);
        std::future::ready(Ok(Vec::new()))
    }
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
