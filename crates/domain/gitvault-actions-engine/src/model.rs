//! The engine's rows: workflow runs, jobs and steps, runners and their
//! sessions, credentials, and pending environment approvals.
//!
//! Status and conclusion are the legacy check suite / check run values
//! ([`gitvault_actions::run::Status`], [`Conclusion`]): a run is `queued`
//! until a job starts, `in_progress` while any job runs, `completed` with a
//! conclusion at the end; a job waits in `waiting` on an environment gate
//! and in `pending` until its `needs` finish.
//!
//! Every mutable row carries a `version`; stores save with a
//! compare-and-swap on it (fundamental 05), so two runners or two API
//! calls never both win.

use std::collections::BTreeMap;

use gitvault_actions::run::{ActionRequiredReason, Conclusion, Status};
use gitvault_actions::runners::RunnerOwner;
use gitvault_actions::Timestamp;
use gitvault_environments::Reviewer;
use serde_json::Value;

use crate::crypto::Guid;

/// What a fork pull request run may receive (`fork_pr_workflows` and the
/// legacy fork rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunTrust {
    /// Repository, organization and environment secrets are sent.
    pub secrets: bool,
    /// The job token may have write permissions.
    pub write_token: bool,
}

impl RunTrust {
    /// A run from the repository itself.
    pub const FULL: Self = Self { secrets: true, write_token: true };
    /// A run from a fork: no secrets, read-only token.
    pub const FORK: Self = Self { secrets: false, write_token: false };
}

/// The pull request a run was triggered for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestFacts {
    /// The pull request number.
    pub number: u64,
    /// The head branch name.
    pub head_ref: String,
    /// The base branch name.
    pub base_ref: String,
    /// The head commit.
    pub head_sha: String,
    /// The head repository is another repository (a fork).
    pub from_fork: bool,
}

/// A workflow run (one row for every attempt; `attempt` is the latest).
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    pub id: u64,
    pub repository_id: u64,
    pub workflow_id: u64,
    /// `.github/workflows/<file>`.
    pub workflow_path: String,
    /// The workflow's `name`, or its path.
    pub name: String,
    pub run_number: u64,
    pub attempt: u32,
    /// `push`, `pull_request`, `pull_request_target`, `workflow_dispatch`.
    pub event: String,
    pub head_sha: String,
    pub head_branch: Option<String>,
    /// The full ref the run is for (`refs/heads/main`, `refs/pull/3/merge`).
    pub git_ref: String,
    pub display_title: String,
    pub actor_id: u64,
    pub triggering_actor_id: u64,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub run_started_at: Option<Timestamp>,
    pub cancelled_at: Option<Timestamp>,
    pub check_suite_id: u64,
    pub head_repository_id: u64,
    pub pull_request: Option<PullRequestFacts>,
    pub trust: RunTrust,
    /// Set while the run waits for an approval (fork pull requests).
    pub action_required_reason: Option<ActionRequiredReason>,
    /// The plan id of the latest attempt.
    pub plan_id: Guid,
    /// `github.event`.
    pub event_payload: Value,
    /// `inputs` (workflow_dispatch).
    pub inputs: Value,
    /// The commit the workflow file was read from.
    pub workflow_sha: String,
    /// Logs were deleted through the API.
    pub logs_deleted: bool,
    /// Why the run failed before any job ran (an invalid workflow file).
    pub failure: Option<String>,
    /// Compare-and-swap version.
    pub version: u64,
}

/// What a job runs, computed when the run is created.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobPlan {
    /// The job's `if:` as written; `None` means `success()`.
    pub condition: Option<String>,
    /// The steps, in the runner's step JSON.
    pub steps: Vec<Value>,
    /// Workflow-level then job-level `env`, as template tokens.
    pub environment_variables: Vec<Value>,
    /// Workflow-level then job-level `defaults`, as template tokens.
    pub defaults: Vec<Value>,
    /// `matrix` for this combination (an object), if any.
    pub matrix: Option<Value>,
    /// `strategy` context: `fail-fast`, `job-index`, `job-total`, `max-parallel`.
    pub strategy: Option<Value>,
    /// Permissions of the job token, resolved: scope → `read`/`write`.
    pub permissions: BTreeMap<String, String>,
    /// The deployment environment, if any.
    pub environment: Option<String>,
    /// `timeout-minutes` (the runner enforces it; the server bounds tokens).
    pub timeout_minutes: u32,
    /// `continue-on-error` at job level.
    pub continue_on_error: bool,
    /// `outputs`, as a template token mapping (evaluated by the runner).
    pub outputs: Option<Value>,
    /// Why the job cannot run on this server (a startup failure).
    pub unsupported: Option<String>,
}

/// The runner a job was given to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerRef {
    pub id: u64,
    pub name: String,
    pub group_id: u64,
    pub group_name: String,
}

/// A job offered to a runner that has not acquired it yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub runner_id: u64,
    /// The `runner_request_id` of the broker message.
    pub request_id: String,
    /// When the offer lapses if the runner does not acquire.
    pub reserved_until: Timestamp,
}

/// A step's state, as the runner reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRecord {
    pub number: u32,
    pub name: String,
    /// The runner's step id.
    pub external_id: String,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
}

/// An environment gate a job waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingGate {
    pub environment_id: u64,
    pub environment_name: String,
    /// The wait timer ends at this time.
    pub wait_until: Option<Timestamp>,
    /// When the wait timer started.
    pub wait_started_at: Option<Timestamp>,
    /// Required reviewers; empty when none are required.
    pub reviewers: Vec<Reviewer>,
    pub prevent_self_review: bool,
    /// A reviewer approved.
    pub approved: bool,
}

/// A job (one row per attempt; its id is the check run id).
#[derive(Clone, Debug, PartialEq)]
pub struct JobRecord {
    pub id: u64,
    pub run_id: u64,
    pub repository_id: u64,
    pub attempt: u32,
    /// The job id in the workflow file.
    pub key: String,
    /// The display name (matrix values appended).
    pub name: String,
    /// Keys of the jobs this one needs.
    pub needs: Vec<String>,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    /// `runs-on` labels.
    pub labels: Vec<String>,
    pub runner: Option<RunnerRef>,
    pub plan: JobPlan,
    /// The job id of the protocol (timeline record id).
    pub external_id: Guid,
    pub timeline_id: Guid,
    /// The numeric request id of the job message.
    pub request_id: u64,
    pub assignment: Option<Assignment>,
    /// The runner renews its lock on the job until this time.
    pub locked_until: Option<Timestamp>,
    pub steps: Vec<StepRecord>,
    /// Job outputs reported at completion.
    pub outputs: BTreeMap<String, String>,
    pub gate: Option<PendingGate>,
    /// Cancellation was requested; the runner is told on its next poll.
    pub cancel_requested: bool,
    /// The job token handle (to revoke it at the end).
    pub job_token: Option<u64>,
    /// Why the server failed the job (shown in its log).
    pub failure: Option<String>,
    /// The result was kept from an earlier attempt (a partial re-run).
    pub reused: bool,
    /// Compare-and-swap version.
    pub version: u64,
}

impl JobRecord {
    /// Whether the job finished.
    ///
    /// # Returns
    /// `true` when completed.
    pub fn completed(&self) -> bool {
        self.status == Status::Completed
    }

    /// The result `needs.<job>.result` shows.
    ///
    /// # Returns
    /// `success`, `failure`, `cancelled` or `skipped`.
    pub fn result(&self) -> &'static str {
        match self.conclusion {
            Some(Conclusion::Success) | Some(Conclusion::Neutral) => "success",
            Some(Conclusion::Cancelled) => "cancelled",
            Some(Conclusion::Skipped) => "skipped",
            _ => "failure",
        }
    }
}

/// A runner label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelRecord {
    pub id: u64,
    pub name: String,
    /// Set by the runner (`self-hosted`, OS, architecture): read-only.
    pub system: bool,
}

/// A self-hosted runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerRecord {
    pub id: u64,
    pub name: String,
    pub owner: RunnerOwner,
    pub group_id: u64,
    pub labels: Vec<LabelRecord>,
    pub os: String,
    pub arch: Option<String>,
    pub version: String,
    pub ephemeral: bool,
    pub disable_update: bool,
    /// The runner's RSA public key (`RSAKeyValue` XML).
    pub public_key: String,
    /// The OAuth client id the runner authenticates as.
    pub client_id: Guid,
    pub created_at: Timestamp,
    /// The last poll, acquire or renewal.
    pub last_seen: Option<Timestamp>,
    /// The job the runner is running.
    pub busy_job: Option<u64>,
    /// An ephemeral runner that took its one job.
    pub retired: bool,
    pub version_row: u64,
}

/// A broker session of a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: Guid,
    pub runner_id: u64,
    pub owner_name: String,
    pub created_at: Timestamp,
}

/// What a bearer credential is for. Each kind is accepted only where it
/// belongs, so one kind can never stand in for another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// A runner registration token for an owner.
    Registration { owner: RunnerOwner },
    /// A runner removal token for an owner.
    Removal { owner: RunnerOwner },
    /// A runner's OAuth access token.
    RunnerAccess { runner_id: u64 },
    /// A job's runtime token (run service, results, OIDC requests).
    JobRuntime { job_id: u64 },
}

/// A bearer credential. Only the SHA-256 digest of the token is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialRecord {
    pub digest: String,
    pub kind: CredentialKind,
    /// Who issued it (registration and removal tokens).
    pub user_id: u64,
    pub expires_at: Timestamp,
    pub revoked: bool,
}

impl CredentialRecord {
    /// Whether the credential may be used now.
    ///
    /// # Parameters:
    /// - `now`: the current time.
    ///
    /// # Returns
    /// `true` when it is neither revoked nor expired.
    pub fn usable(&self, now: Timestamp) -> bool {
        !self.revoked && now < self.expires_at
    }
}

/// A review of pending deployments (`GET .../approvals`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub run_id: u64,
    pub environment_ids: Vec<u64>,
    /// `approved` or `rejected`.
    pub state: String,
    pub user_id: u64,
    pub comment: String,
    pub created_at: Timestamp,
}

/// A workflow file of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowRecord {
    pub id: u64,
    pub repository_id: u64,
    pub path: String,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A log blob's place: a job's whole log, or one step's.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LogKey {
    /// The whole job log.
    Job { job_id: u64 },
    /// One step's log.
    Step { job_id: u64, step: String },
}

impl LogKey {
    /// The relative storage name: digits, hex and hyphens only, so it is
    /// safe as a file path.
    ///
    /// # Returns
    /// `jobs/<id>/job.log` or `jobs/<id>/steps/<step>.log`.
    pub fn path(&self) -> String {
        match self {
            LogKey::Job { job_id } => format!("jobs/{job_id}/job.log"),
            LogKey::Step { job_id, step } => {
                let clean: String = step.chars().filter(|c| c.is_ascii_hexdigit() || *c == '-').take(64).collect();
                format!("jobs/{job_id}/steps/{clean}.log")
            }
        }
    }

    /// The job the log belongs to.
    ///
    /// # Returns
    /// The job id.
    pub fn job_id(&self) -> u64 {
        match self {
            LogKey::Job { job_id } | LogKey::Step { job_id, .. } => *job_id,
        }
    }
}
