//! Uploads, analyses, alerts and their per-ref instances.
//!
//! - An [`Upload`] is one accepted SARIF file (the `sarif_id`); the worker
//!   turns it into one [`Analysis`] per tool and category in the file.
//! - An [`Alert`] is one finding, identified by tool, rule and fingerprint
//!   ([`AlertKey`]), numbered per repository. It has one [`Instance`] per
//!   configuration ([`InstanceSet`]: ref, tool, category, analysis key and
//!   environment) that ever reported it; the latest analysis of a set decides
//!   whether the instance is open, fixed or closed.
//! - A dismissal belongs to the alert, not to an analysis, so re-analysis
//!   never reopens a dismissed alert.

use gitvault_core::RepoId;
use gitvault_security::code_scanning::DismissedReason;
use gitvault_security::severity::{RuleSeverity, SecuritySeverity};

/// A tool, as an analysis names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolInfo {
    /// `tool.driver.name`.
    pub name: String,
    /// `tool.driver.guid`.
    pub guid: Option<String>,
    /// `tool.driver.semanticVersion`, else `version`.
    pub version: Option<String>,
}

/// A rule's metadata, from the latest analysis that reported the alert.
/// The text fields are untrusted (markdown or HTML from the tool) and are
/// stored as given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleInfo {
    /// The rule id.
    pub id: String,
    /// `name`.
    pub name: String,
    /// `shortDescription.text`.
    pub description: String,
    /// `fullDescription.text`.
    pub full_description: String,
    /// `help.markdown`, else `help.text`.
    pub help: String,
    /// `helpUri` (never fetched).
    pub help_uri: Option<String>,
    /// `properties.tags`, trimmed to the kept count.
    pub tags: Vec<String>,
    /// The severity of the reporting result; `None` is the `none` level.
    pub severity: Option<RuleSeverity>,
    /// From `properties.security-severity`.
    pub security_severity: Option<SecuritySeverity>,
}

/// Where a result points.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResultLocation {
    /// The repository-relative path (normalized text; never opened).
    pub path: String,
    /// First line.
    pub start_line: u64,
    /// Last line.
    pub end_line: u64,
    /// First column.
    pub start_column: u64,
    /// Column after the end.
    pub end_column: u64,
}

/// The configuration an analysis belongs to; analyses of one set replace
/// each other, and an analysis is deletable only while it is the latest of
/// its set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceSet {
    /// The fully qualified ref.
    pub ref_name: String,
    /// The tool name.
    pub tool: String,
    /// The category (`runAutomationDetails.id` up to its last `/`).
    pub category: String,
    /// The analysis key (`(default)` for API uploads).
    pub analysis_key: String,
    /// The environment (empty for API uploads).
    pub environment: String,
}

/// One result of an analysis, matched to its alert.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnalysisResult {
    /// The alert number.
    pub alert: u64,
    /// The message text (untrusted).
    pub message: String,
    /// The primary location.
    pub location: ResultLocation,
}

/// One analysis: the results of one tool and category in one upload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    /// Assigned by the store.
    pub id: u64,
    /// The repository.
    pub repo: Option<RepoId>,
    /// The upload.
    pub sarif_id: String,
    /// The configuration (ref, tool, category, key, environment).
    pub set: InstanceSet,
    /// The analyzed commit.
    pub commit_sha: String,
    /// The tool.
    pub tool: ToolInfo,
    /// When it was processed (Unix seconds).
    pub created_at: u64,
    /// Results kept.
    pub results_count: u64,
    /// Rules the tool declared.
    pub rules_count: u64,
    /// Processing error text (empty when none).
    pub error: String,
    /// Processing warning text (empty when none).
    pub warning: String,
    /// The rule ids the tool declared (an alert whose rule left this list
    /// is closed, not fixed).
    pub rule_ids: Vec<String>,
    /// The results.
    pub results: Vec<AnalysisResult>,
    /// The runs of the upload this analysis came from, for the SARIF
    /// download.
    pub run_indices: Vec<usize>,
}

impl Analysis {
    /// Orders analyses of one set: oldest first.
    ///
    /// # Returns
    /// The sort key.
    pub fn order_key(&self) -> (u64, u64) {
        (self.created_at, self.id)
    }
}

/// Identifies an alert across analyses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AlertKey {
    /// The tool name.
    pub tool: String,
    /// The rule id.
    pub rule_id: String,
    /// See [`crate::fingerprint::Fingerprint`].
    pub fingerprint: String,
}

/// An instance's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceState {
    /// The latest analysis of the set reports it.
    Open,
    /// The latest analysis no longer reports it.
    Fixed,
    /// The latest analysis no longer declares its rule.
    Closed,
}

impl InstanceState {
    /// The API spelling: closed instances are reported as fixed.
    ///
    /// # Returns
    /// `open` or `fixed`.
    pub fn api_str(self) -> &'static str {
        match self {
            InstanceState::Open => "open",
            InstanceState::Fixed | InstanceState::Closed => "fixed",
        }
    }
}

/// An alert in one configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// The configuration.
    pub set: InstanceSet,
    /// The state the latest analysis of the set gives it.
    pub state: InstanceState,
    /// The commit of the analysis that last reported or fixed it.
    pub commit_sha: String,
    /// The message (untrusted).
    pub message: String,
    /// The location.
    pub location: ResultLocation,
    /// `generated`, `test`, ... (not derived yet).
    pub classifications: Vec<String>,
    /// When it was first found fixed or closed.
    pub fixed_at: Option<u64>,
    /// The latest analysis that reported it.
    pub analysis_id: u64,
    /// When that analysis was processed.
    pub seen_at: u64,
}

/// A dismissal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dismissal {
    /// Why.
    pub reason: DismissedReason,
    /// The comment (normalized newlines).
    pub comment: Option<String>,
    /// Who.
    pub by: u64,
    /// When.
    pub at: u64,
    /// Who approved a dismissal request.
    pub approved_by: Option<u64>,
}

/// The API state of an alert (`code-scanning-alert-state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertState {
    /// Reported by the latest analysis of a configuration on the ref.
    Open,
    /// Dismissed by a user.
    Dismissed,
    /// No configuration on the ref reports it any more.
    Fixed,
}

impl AlertState {
    /// The API spelling.
    ///
    /// # Returns
    /// `open`, `dismissed` or `fixed`.
    pub fn as_str(self) -> &'static str {
        match self {
            AlertState::Open => "open",
            AlertState::Dismissed => "dismissed",
            AlertState::Fixed => "fixed",
        }
    }
}

/// A code scanning alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// The repository.
    pub repo: RepoId,
    /// Per-repository number, assigned by the store.
    pub number: u64,
    /// Its identity.
    pub key: AlertKey,
    /// The tool (latest analysis).
    pub tool: ToolInfo,
    /// The rule (latest analysis).
    pub rule: RuleInfo,
    /// Created (Unix seconds).
    pub created_at: u64,
    /// Last state or metadata change.
    pub updated_at: u64,
    /// The dismissal, while dismissed.
    pub dismissal: Option<Dismissal>,
    /// Instances, one per configuration.
    pub instances: Vec<Instance>,
    /// Assignees (user ids).
    pub assignees: Vec<u64>,
}

impl Alert {
    /// The instances on one ref.
    ///
    /// # Parameters:
    /// - `ref_name`: the fully qualified ref.
    ///
    /// # Returns
    /// The matching instances.
    pub fn instances_on<'a>(&'a self, ref_name: &'a str) -> impl Iterator<Item = &'a Instance> + 'a {
        self.instances.iter().filter(move |i| i.set.ref_name == ref_name)
    }

    /// The alert's state on a ref.
    ///
    /// # Parameters:
    /// - `ref_name`: the fully qualified ref.
    ///
    /// # Returns
    /// Dismissed while dismissed; open when a configuration on the ref
    /// reports it; fixed when configurations on the ref saw it and none
    /// reports it now; `None` when no configuration on the ref saw it.
    pub fn state_on(&self, ref_name: &str) -> Option<AlertState> {
        if self.dismissal.is_some() {
            return Some(AlertState::Dismissed);
        }
        let mut any = false;
        for i in self.instances_on(ref_name) {
            if i.state == InstanceState::Open {
                return Some(AlertState::Open);
            }
            any = true;
        }
        any.then_some(AlertState::Fixed)
    }

    /// When the alert was fixed on a ref.
    ///
    /// # Parameters:
    /// - `ref_name`: the fully qualified ref.
    ///
    /// # Returns
    /// The latest `fixed_at` of the ref's instances, when it is fixed there.
    pub fn fixed_at_on(&self, ref_name: &str) -> Option<u64> {
        if self.state_on(ref_name) != Some(AlertState::Fixed) {
            return None;
        }
        self.instances_on(ref_name).filter_map(|i| i.fixed_at).max()
    }

    /// The instance the API shows as `most_recent_instance`: the most
    /// recently analyzed one on the preferred ref, else on any ref.
    ///
    /// # Parameters:
    /// - `preferred_ref`: usually the default branch.
    ///
    /// # Returns
    /// The instance, if any.
    pub fn most_recent_instance(&self, preferred_ref: Option<&str>) -> Option<&Instance> {
        let key = |i: &&Instance| (i.seen_at, i.analysis_id);
        preferred_ref
            .and_then(|r| self.instances.iter().filter(|i| i.set.ref_name == r).max_by_key(key))
            .or_else(|| self.instances.iter().max_by_key(key))
    }
}

/// The processing status of an upload (`code-scanning-sarifs-status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadStatus {
    /// Queued or being processed.
    Pending,
    /// Every analysis was created.
    Complete,
    /// Processing failed; see the errors.
    Failed,
}

impl UploadStatus {
    /// The API spelling.
    ///
    /// # Returns
    /// `pending`, `complete` or `failed`.
    pub fn as_str(self) -> &'static str {
        match self {
            UploadStatus::Pending => "pending",
            UploadStatus::Complete => "complete",
            UploadStatus::Failed => "failed",
        }
    }
}

/// The pull request an upload belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullContext {
    /// The pull request number.
    pub number: u64,
    /// The base branch, fully qualified.
    pub base_ref: String,
    /// The base commit.
    pub base_sha: String,
    /// The commit check runs annotate (the head of the pull request).
    pub annotated_sha: String,
}

/// A check run started for an upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadCheckRun {
    /// The check run id.
    pub id: u64,
    /// Its name: the canonical tool name.
    pub name: String,
}

/// One accepted SARIF upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    /// The repository.
    pub repo: RepoId,
    /// The upload id (a UUID).
    pub sarif_id: String,
    /// The stored gzip (blob id).
    pub blob_oid: String,
    /// Who uploaded it.
    pub uploader: u64,
    /// The analyzed commit.
    pub commit_sha: String,
    /// The fully qualified ref.
    pub ref_name: String,
    /// `(default)` for API uploads.
    pub analysis_key: String,
    /// Empty for API uploads.
    pub environment: String,
    /// `checkout_uri`, to make absolute paths relative.
    pub checkout_uri: Option<String>,
    /// `started_at`, as sent.
    pub started_at: Option<String>,
    /// `tool_name`, as sent.
    pub tool_name: Option<String>,
    /// `validate`.
    pub validate: bool,
    /// When it was accepted (Unix seconds).
    pub created_at: u64,
    /// Processing status.
    pub status: UploadStatus,
    /// Processing errors (legacy `errors`).
    pub errors: Vec<String>,
    /// The analyses it produced.
    pub analysis_ids: Vec<u64>,
    /// The pull request, for uploads to a pull request ref (or a branch
    /// with an open pull request).
    pub pull: Option<PullContext>,
    /// The check runs to complete.
    pub check_runs: Vec<UploadCheckRun>,
}

/// A request to dismiss an alert (delegated dismissal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismissalRequest {
    /// The repository.
    pub repo: RepoId,
    /// The alert.
    pub number: u64,
    /// Who asked.
    pub requester: u64,
    /// The reason asked for.
    pub reason: DismissedReason,
    /// Why.
    pub comment: String,
}
