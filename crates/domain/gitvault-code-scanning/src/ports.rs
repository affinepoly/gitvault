//! Ports of the code scanning engine: persistence ([`CodeScanningStore`],
//! [`SarifJobQueue`]), the repository's git and pull requests
//! ([`RepoGit`]), check runs ([`CheckRunPublisher`]) and the environment
//! that bundles them with the blob store ([`CodeScanningEnv`]).

use std::future::Future;
use std::time::Duration;

use gitvault_blobs::BlobStore;
use gitvault_core::outbox::UnixMillis;
use gitvault_core::{RepoId, StorageError};

use crate::limits::SarifLimits;
use crate::model::{Alert, AlertKey, Analysis, DismissalRequest, Upload};

/// Uploads, analyses, alerts and dismissal requests.
///
/// # Note
/// A MySQL adapter needs tables for each record kind (see the crate docs);
/// alert numbers are per repository and `(repo, tool, rule_id,
/// fingerprint)` is unique.
pub trait CodeScanningStore: Send + Sync {
    /// Records an accepted upload.
    ///
    /// # Parameters:
    /// - `upload`: the upload (status pending).
    ///
    /// # Errors
    /// On storage failure.
    fn insert_upload<'a>(&'a self, upload: &'a Upload) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// An upload by id.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sarif_id`: the upload id.
    ///
    /// # Returns
    /// The upload, if the repository has one with that id.
    ///
    /// # Errors
    /// On storage failure.
    fn upload<'a>(&'a self, repo: RepoId, sarif_id: &'a str) -> impl Future<Output = Result<Option<Upload>, StorageError>> + Send + 'a;

    /// Replaces an upload (status, errors, analyses).
    ///
    /// # Parameters:
    /// - `upload`: the new state.
    ///
    /// # Errors
    /// On storage failure.
    fn update_upload<'a>(&'a self, upload: &'a Upload) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Records an analysis and assigns its id.
    ///
    /// # Parameters:
    /// - `analysis`: the analysis (its `id` is ignored).
    ///
    /// # Returns
    /// The stored analysis.
    ///
    /// # Errors
    /// On storage failure.
    fn insert_analysis(&self, analysis: Analysis) -> impl Future<Output = Result<Analysis, StorageError>> + Send + '_;

    /// Every analysis of a repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The analyses, in id order.
    ///
    /// # Errors
    /// On storage failure.
    fn analyses(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Analysis>, StorageError>> + Send + '_;

    /// Deletes an analysis.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the analysis.
    ///
    /// # Returns
    /// Whether it existed.
    ///
    /// # Errors
    /// On storage failure.
    fn delete_analysis(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Every alert of a repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The alerts, in number order.
    ///
    /// # Errors
    /// On storage failure.
    fn alerts(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Alert>, StorageError>> + Send + '_;

    /// One alert.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `number`: the alert number.
    ///
    /// # Returns
    /// The alert, if any.
    ///
    /// # Errors
    /// On storage failure.
    fn alert(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<Alert>, StorageError>> + Send + '_;

    /// The alert with an identity.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `key`: tool, rule and fingerprint.
    ///
    /// # Returns
    /// The alert, if any.
    ///
    /// # Errors
    /// On storage failure.
    fn alert_by_key<'a>(&'a self, repo: RepoId, key: &'a AlertKey) -> impl Future<Output = Result<Option<Alert>, StorageError>> + Send + 'a;

    /// Creates an alert with the next number, unless one with its key
    /// exists.
    ///
    /// # Parameters:
    /// - `alert`: the alert (its `number` is ignored).
    ///
    /// # Returns
    /// The new alert, or the existing one with that key.
    ///
    /// # Errors
    /// On storage failure.
    fn create_alert(&self, alert: Alert) -> impl Future<Output = Result<Alert, StorageError>> + Send + '_;

    /// Replaces an alert.
    ///
    /// # Parameters:
    /// - `alert`: the new state.
    ///
    /// # Errors
    /// On storage failure.
    fn save_alert<'a>(&'a self, alert: &'a Alert) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Deletes an alert (its last analysis was deleted).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `number`: the alert.
    ///
    /// # Errors
    /// On storage failure.
    fn delete_alert(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// `AlertDismissalService.has_pending_request?`.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `number`: the alert.
    ///
    /// # Returns
    /// Whether a dismissal request is pending.
    ///
    /// # Errors
    /// On storage failure.
    fn pending_request(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// `AlertDismissalService.request_dismissal`.
    ///
    /// # Parameters:
    /// - `request`: the request.
    ///
    /// # Returns
    /// `false` when a request is already pending (nothing is recorded).
    ///
    /// # Errors
    /// On storage failure.
    fn request_dismissal(&self, request: DismissalRequest) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// A queued processing job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarifJob {
    /// The queue id.
    pub id: u64,
    /// The repository.
    pub repo: RepoId,
    /// The upload.
    pub sarif_id: String,
    /// Failed attempts so far.
    pub failures: u32,
}

/// The processing queue, with leases.
///
/// # Note
/// A claim hands out at most one job per repository at a time (the oldest
/// due one), so two workers never process uploads of one repository at
/// once and uploads are applied in order.
pub trait SarifJobQueue: Send + Sync {
    /// Queues an upload, due now.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sarif_id`: the upload.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The queue id.
    ///
    /// # Errors
    /// On storage failure.
    fn enqueue<'a>(&'a self, repo: RepoId, sarif_id: &'a str, now: UnixMillis) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a;

    /// Claims due jobs no live lease holds.
    ///
    /// # Parameters:
    /// - `owner`: the worker id.
    /// - `now`: the current time.
    /// - `lease`: how long the claim lasts.
    /// - `limit`: at most this many jobs.
    ///
    /// # Returns
    /// The claimed jobs.
    ///
    /// # Errors
    /// On storage failure.
    fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize)
        -> impl Future<Output = Result<Vec<SarifJob>, StorageError>> + Send + 'a;

    /// Finishes a job the owner holds.
    ///
    /// # Parameters:
    /// - `id`: the job.
    /// - `owner`: the worker id.
    ///
    /// # Returns
    /// `false` when the lease was lost.
    ///
    /// # Errors
    /// On storage failure.
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Releases a job for a later attempt.
    ///
    /// # Parameters:
    /// - `id`: the job.
    /// - `owner`: the worker id.
    /// - `failures`: the failure count to record.
    /// - `due`: when to try again.
    ///
    /// # Returns
    /// `false` when the lease was lost.
    ///
    /// # Errors
    /// On storage failure.
    fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

/// A commit, as the upload checks need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitFacts {
    /// The full id.
    pub oid: String,
    /// Its parents.
    pub parents: Vec<String>,
}

/// A pull request, as the upload checks need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullFacts {
    /// Its number.
    pub number: u64,
    /// The repository its head branch lives in.
    pub head_repo: Option<RepoId>,
    /// The head branch name.
    pub head_ref: String,
    /// The head commit.
    pub head_sha: String,
    /// The base branch name.
    pub base_ref: String,
    /// The base commit.
    pub base_sha: String,
    /// Whether it is open.
    pub open: bool,
}

/// The repository's git data and pull requests.
pub trait RepoGit: Send + Sync {
    /// A commit by full id.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `oid`: the full commit id.
    ///
    /// # Returns
    /// The commit, or `None` when the repository has no such commit.
    ///
    /// # Errors
    /// On storage failure.
    fn commit<'a>(&'a self, repo: RepoId, oid: &'a str) -> impl Future<Output = Result<Option<CommitFacts>, StorageError>> + Send + 'a;

    /// `repo.refs.find(name)&.qualified_name`: a branch or tag, short or
    /// qualified.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `name`: the ref as sent.
    ///
    /// # Returns
    /// The qualified name, or `None` when the ref does not exist.
    ///
    /// # Errors
    /// On storage failure.
    fn qualify_ref<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;

    /// A pull request by number.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `number`: the number.
    ///
    /// # Returns
    /// The pull request, if any.
    ///
    /// # Errors
    /// On storage failure.
    fn pull_request(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<PullFacts>, StorageError>> + Send + '_;

    /// An open pull request of this repository whose head is the branch.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `ref_name`: the qualified branch ref.
    ///
    /// # Returns
    /// The pull request, if any.
    ///
    /// # Errors
    /// On storage failure.
    fn open_pull_for_head<'a>(&'a self, repo: RepoId, ref_name: &'a str) -> impl Future<Output = Result<Option<PullFacts>, StorageError>> + Send + 'a;

    /// The default branch, qualified.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// `refs/heads/<default>`, or `None` for an unknown repository.
    ///
    /// # Errors
    /// On storage failure.
    fn default_ref(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
}

/// A check run's conclusion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckConclusion {
    /// No new alerts that fail the check.
    Success,
    /// New alerts of error severity or high security severity.
    Failure,
}

/// An annotation's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationLevel {
    /// `notice`.
    Notice,
    /// `warning`.
    Warning,
    /// `failure`.
    Failure,
}

impl AnnotationLevel {
    /// The checks API spelling.
    ///
    /// # Returns
    /// `notice`, `warning` or `failure`.
    pub fn as_str(self) -> &'static str {
        match self {
            AnnotationLevel::Notice => "notice",
            AnnotationLevel::Warning => "warning",
            AnnotationLevel::Failure => "failure",
        }
    }
}

/// An annotation on the analyzed code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckAnnotation {
    /// The path.
    pub path: String,
    /// First line.
    pub start_line: u64,
    /// Last line.
    pub end_line: u64,
    /// The level.
    pub level: AnnotationLevel,
    /// The message (untrusted text).
    pub message: String,
    /// The rule.
    pub title: String,
}

/// A completed code scanning check run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckOutcome {
    /// The conclusion.
    pub conclusion: CheckConclusion,
    /// `output.title`.
    pub title: String,
    /// `output.summary`.
    pub summary: String,
    /// `output.text`: the new alerts as a list.
    pub text: String,
    /// The annotations.
    pub annotations: Vec<CheckAnnotation>,
}

/// Check runs of the code scanning app.
pub trait CheckRunPublisher: Send + Sync {
    /// Finds or creates the code scanning check suite on a commit and one
    /// in-progress check run per name
    /// (`CheckRun.create_code_scanning_check_suite` and
    /// `create_code_scanning_check_runs`).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `head_sha`: the annotated commit.
    /// - `names`: canonical tool names.
    ///
    /// # Returns
    /// The check run ids, one per name in order.
    ///
    /// # Errors
    /// On storage failure.
    fn start<'a>(&'a self, repo: RepoId, head_sha: &'a str, names: &'a [String]) -> impl Future<Output = Result<Vec<u64>, StorageError>> + Send + 'a;

    /// Completes a check run.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `run_id`: the check run.
    /// - `outcome`: conclusion, output and annotations.
    ///
    /// # Errors
    /// On storage failure.
    fn complete<'a>(&'a self, repo: RepoId, run_id: u64, outcome: &'a CheckOutcome) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Everything the engine needs.
pub trait CodeScanningEnv: Send + Sync + 'static {
    /// The store.
    type Store: CodeScanningStore;
    /// The queue.
    type Queue: SarifJobQueue;
    /// The raw SARIF blob store.
    type Blobs: BlobStore;
    /// Git and pull requests.
    type Git: RepoGit;
    /// Check runs.
    type Checks: CheckRunPublisher;

    /// The store.
    ///
    /// # Returns
    /// The store.
    fn store(&self) -> &Self::Store;
    /// The queue.
    ///
    /// # Returns
    /// The queue.
    fn queue(&self) -> &Self::Queue;
    /// The blob store (namespace `code-scanning`).
    ///
    /// # Returns
    /// The blob store.
    fn blobs(&self) -> &Self::Blobs;
    /// Git and pull requests.
    ///
    /// # Returns
    /// The adapter.
    fn git(&self) -> &Self::Git;
    /// Check runs.
    ///
    /// # Returns
    /// The publisher.
    fn checks(&self) -> &Self::Checks;
    /// The limits.
    ///
    /// # Returns
    /// The limits in force.
    fn limits(&self) -> &SarifLimits;
}
