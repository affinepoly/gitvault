//! Check suites, check runs, and annotations.
//!
//! Legacy: `packages/checks/app/models/check_run.rb`, `check_suite.rb`,
//! `check_annotation.rb`, `check_run/truncator.rb`, and the rollup in
//! `app/helpers/checks_rollup_helper.rb`.

use std::collections::BTreeMap;

use gitvault_core::{Oid, RepoId};

use crate::error::{ChecksError, Invalid};
use crate::state::State;

/// `CheckRun::MAX_CHECK_RUNS_PER_NAME` (check_run.rb:31): above this, older runs
/// with the same name in a suite are deleted in the background.
pub const MAX_CHECK_RUNS_PER_NAME: u64 = 1_000;
/// `CheckRun::MAX_CHECK_RUNS_PER_SUITE` (check_run.rb:32): creation gate.
pub const MAX_CHECK_RUNS_PER_SUITE: u64 = 50_000;
/// `CheckRun::MAX_VARBINARY_FIELD_LENGTH` (check_run.rb:34): name, title, display_name.
pub const MAX_VARBINARY_FIELD_LENGTH: usize = 1024;
/// `TEXT_BYTESIZE_LIMIT` (check_run.rb:119): output text is truncated to this.
pub const TEXT_BYTESIZE_LIMIT: usize = 65_535;
/// `SUMMARY_BYTESIZE_LIMIT` (check_run.rb:122): output summary is refused above this.
pub const SUMMARY_BYTESIZE_LIMIT: usize = 65_535;
/// `IMAGES_BYTESIZE_LIMIT` (check_run.rb:118): JSON size of output images.
pub const IMAGES_BYTESIZE_LIMIT: usize = 65_535;
/// `MAX_ACTIONS_QUANTITY` (check_run.rb:120).
pub const MAX_ACTIONS_QUANTITY: usize = 3;
/// `CheckAnnotation::MAX_PER_REQUEST` (check_annotation.rb:40).
pub const MAX_ANNOTATIONS_PER_REQUEST: usize = 25;
/// `CheckAnnotation::MAX_READ_LIMIT` (check_annotation.rb:42).
pub const MAX_ANNOTATIONS_READ: usize = 1_000;
/// `CheckAnnotation::MAX_BLOB_OR_TEXT_FIELD_LENGTH` (check_annotation.rb:47).
pub const MAX_ANNOTATION_TEXT_BYTES: usize = 65_535;
/// `CheckSuite::MOST_RECENT_CHECK_SUITE_LIMIT` (check_suite.rb:44).
pub const MOST_RECENT_CHECK_SUITE_LIMIT: usize = 25;
/// `validates_length_of :external_id, maximum: 64` on suites (check_suite.rb:67).
pub const MAX_SUITE_EXTERNAL_ID_CHARS: usize = 64;

/// `CheckRun` status enum (check_run.rb:99-106). Integer values are the stored
/// column values. `completed` is the only terminal status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckStatus {
    /// Actions only.
    Requested,
    Queued,
    InProgress,
    Completed,
    /// Actions only: waiting on a gate.
    Waiting,
    /// Actions only: waiting on concurrency.
    Pending,
}

impl CheckStatus {
    pub fn db_value(self) -> i8 {
        match self {
            Self::Requested => -1,
            Self::Queued => 0,
            Self::InProgress => 1,
            Self::Completed => 2,
            Self::Waiting => 3,
            Self::Pending => 4,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Queued => "queued",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Waiting => "waiting",
            Self::Pending => "pending",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Requested, Self::Queued, Self::InProgress, Self::Completed, Self::Waiting, Self::Pending]
            .into_iter()
            .find(|s| s.as_str() == raw)
    }

    /// Statuses the public API accepts from integrators (check_run.rb:88).
    pub fn api_settable(self) -> bool {
        matches!(self, Self::Queued | Self::InProgress | Self::Completed)
    }

    /// `get_check_run_logical_status` (checks_rollup_helper.rb:43-54) scaled by
    /// 4 so it is an integer: waiting is -0.5 and pending -0.75, so both sort
    /// between requested (-1) and queued (0).
    fn logical_rank(self) -> i32 {
        match self {
            Self::Waiting => -2,
            Self::Pending => -3,
            other => i32::from(other.db_value()) * 4,
        }
    }

    pub fn state(self) -> State {
        match self {
            Self::Requested => State::Requested,
            Self::Queued => State::Queued,
            Self::InProgress => State::InProgress,
            Self::Completed => State::Completed,
            Self::Waiting => State::Waiting,
            Self::Pending => State::Pending,
        }
    }
}

/// `CheckRun` conclusion enum (check_run.rb:107-116), plus `startup_failure`,
/// which only suites can have (check_suite.rb:118).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Conclusion {
    Neutral,
    Success,
    Failure,
    Cancelled,
    ActionRequired,
    TimedOut,
    Skipped,
    Stale,
    StartupFailure,
}

impl Conclusion {
    pub fn db_value(self) -> u8 {
        match self {
            Self::Neutral => 0,
            Self::Success => 1,
            Self::Failure => 2,
            Self::Cancelled => 3,
            Self::ActionRequired => 4,
            Self::TimedOut => 5,
            Self::Skipped => 6,
            Self::Stale => 7,
            Self::StartupFailure => 8,
        }
    }

    pub fn as_str(self) -> &'static str {
        self.state().as_str()
    }

    /// Accepts a check run conclusion; `startup_failure` is suite-only and refused.
    pub fn parse_for_run(raw: &str) -> Option<Self> {
        Self::parse(raw).filter(|c| *c != Self::StartupFailure)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [
            Self::Neutral,
            Self::Success,
            Self::Failure,
            Self::Cancelled,
            Self::ActionRequired,
            Self::TimedOut,
            Self::Skipped,
            Self::Stale,
            Self::StartupFailure,
        ]
        .into_iter()
        .find(|c| c.as_str() == raw)
    }

    pub fn state(self) -> State {
        match self {
            Self::Neutral => State::Neutral,
            Self::Success => State::Success,
            Self::Failure => State::Failure,
            Self::Cancelled => State::Cancelled,
            Self::ActionRequired => State::ActionRequired,
            Self::TimedOut => State::TimedOut,
            Self::Skipped => State::Skipped,
            Self::Stale => State::Stale,
            Self::StartupFailure => State::StartupFailure,
        }
    }

    /// Index in `CONCLUSIONS_HIERARCHY` (checks_rollup_helper.rb:56), worst
    /// first. `startup_failure` is not listed. In the default (SQL, `CASE`)
    /// rollup an unlisted value sorts as NULL, which MySQL puts first, so it
    /// ranks worst of all (check_suite.rb:613-622).
    fn hierarchy_rank(self) -> i32 {
        match self {
            Self::StartupFailure => -1,
            Self::ActionRequired => 0,
            Self::Stale => 1,
            Self::TimedOut => 2,
            Self::Failure => 3,
            Self::Cancelled => 4,
            Self::Success => 5,
            Self::Neutral => 6,
            Self::Skipped => 7,
        }
    }
}

/// Integrator-supplied output (title, summary, text, images, actions).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CheckOutput {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub text: Option<String>,
    /// Byte length of the images array serialized as JSON.
    pub images_json_bytes: usize,
    /// Whether every image has an `image_url`.
    pub images_have_urls: bool,
    pub actions_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRun {
    pub id: u64,
    pub repo: RepoId,
    pub check_suite_id: u64,
    pub name: String,
    pub display_name: Option<String>,
    pub status: CheckStatus,
    pub conclusion: Option<Conclusion>,
    pub details_url: Option<String>,
    pub external_id: Option<String>,
    pub output: CheckOutput,
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub completed_at: Option<u64>,
}

impl CheckRun {
    /// `CheckRunAdapter#state`: conclusion, else status (check_run_adapter.rb:8-10).
    pub fn state(&self) -> State {
        self.conclusion.map_or(self.status.state(), Conclusion::state)
    }

    /// `visible_name` (check_run.rb:912-914): the context that required checks match.
    pub fn visible_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// `failed?` (check_run.rb:840-843).
    pub fn failed(&self) -> bool {
        self.status == CheckStatus::Completed && self.conclusion.is_some_and(|c| c.state().is_failure_or_incomplete())
    }

    /// `state_changed_at` (check_run_adapter.rb:12-14).
    pub fn state_changed_at(&self) -> u64 {
        self.completed_at.or(self.started_at).unwrap_or(self.created_at)
    }

    /// The `before_save` callbacks in order (check_run.rb:156-164): normalize
    /// the name, set `started_at`, mark concluded runs completed, stamp
    /// `completed_at`, clamp it to now, and truncate long fields.
    pub fn apply_save_callbacks(&mut self, now: u64, creating: bool) {
        if creating {
            self.name = self.name.trim().to_owned();
        }
        self.started_at.get_or_insert(now);
        if self.conclusion.is_some() && self.status != CheckStatus::Completed {
            self.status = CheckStatus::Completed;
        }
        if self.conclusion.is_some() && self.completed_at.is_none() {
            self.completed_at = Some(now);
        }
        if self.completed_at.is_some_and(|c| c > now) {
            self.completed_at = Some(now);
        }
        truncate_bytes(&mut self.name, MAX_VARBINARY_FIELD_LENGTH);
        if let Some(d) = &mut self.display_name {
            truncate_bytes(d, MAX_VARBINARY_FIELD_LENGTH);
        }
        if let Some(t) = &mut self.output.title {
            truncate_bytes(t, MAX_VARBINARY_FIELD_LENGTH);
        }
        if let Some(t) = &mut self.output.text {
            truncate_bytes(t, TEXT_BYTESIZE_LIMIT);
        }
        if let Some(e) = &mut self.external_id {
            if e.chars().count() > 255 {
                *e = e.chars().take(255).collect();
            }
        }
    }

    /// `CheckRun` validations (check_run.rb:140-150, 1336-1395). Rails runs
    /// these before the `before_save` callbacks; the outcome is the same
    /// whichever order this and `apply_save_callbacks` are called in.
    pub fn validate(&self) -> Result<(), Vec<Invalid>> {
        let mut errs = Vec::new();
        if (self.completed_at.is_some() || self.status == CheckStatus::Completed) && self.conclusion.is_none() {
            errs.push(Invalid::new("conclusion", "can't be blank"));
        }
        if self.output.images_json_bytes > 0 && !self.output.images_have_urls {
            errs.push(Invalid::new("images", "must all have image URLs provided"));
        }
        if self.output.images_json_bytes > IMAGES_BYTESIZE_LIMIT {
            errs.push(Invalid::new("images", format!("array was larger than {IMAGES_BYTESIZE_LIMIT} bytes")));
        }
        if self.output.summary.as_ref().is_some_and(|s| s.len() > SUMMARY_BYTESIZE_LIMIT) {
            errs.push(Invalid::new("summary", format!("exceeds a maximum bytesize of {SUMMARY_BYTESIZE_LIMIT}")));
        }
        if let Some(url) = &self.details_url {
            match url.split_once(':') {
                Some((scheme, _)) if scheme == "http" || scheme == "https" => {}
                Some((scheme, _)) if !scheme.is_empty() && !scheme.contains(char::is_whitespace) => {
                    errs.push(Invalid::new("details_url", "must use the http or https scheme"))
                }
                _ if url.contains(char::is_whitespace) => errs.push(Invalid::new("details_url", "is not a valid URL")),
                _ => errs.push(Invalid::new("details_url", "must use the http or https scheme")),
            }
        }
        if self.output.actions_count > MAX_ACTIONS_QUANTITY {
            errs.push(Invalid::new("actions", format!("exceeds a maximum quantity of {MAX_ACTIONS_QUANTITY}")));
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }
}

/// Truncates to at most `max` bytes on a char boundary.
fn truncate_bytes(s: &mut String, max: usize) {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckSuite {
    pub id: u64,
    pub repo: RepoId,
    pub head_sha: Oid,
    pub app_id: u64,
    pub status: CheckStatus,
    pub conclusion: Option<Conclusion>,
    /// Column default 1 (db/repositories-actions-checks-structure.sql:166).
    pub rerequestable: bool,
    /// Column default 1 (structure.sql:167).
    pub check_runs_rerunnable: bool,
    /// Column default 0 (structure.sql:172).
    pub explicit_completion: bool,
    /// Set for Actions suites; check runs older than the suite's (re)start are
    /// ignored for these (check_run.rb:252).
    pub workflow_file_path: Option<String>,
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub completed_at: Option<u64>,
}

impl CheckSuite {
    /// `completed?` is "has a conclusion" (check_suite.rb:534-536), not the status.
    pub fn completed(&self) -> bool {
        self.conclusion.is_some()
    }

    /// `failed?` (check_suite.rb:538-540).
    pub fn failed(&self) -> bool {
        self.conclusion.is_some_and(|c| c.state().is_failure_or_incomplete())
    }
}

/// The latest run per name within one suite: `MAX(id) GROUP BY name`
/// (`latest_ids_for_check_suite`, check_suite.rb:862-870). Returned in id order.
pub fn latest_runs_in_suite<'a>(runs: impl IntoIterator<Item = &'a CheckRun>) -> Vec<&'a CheckRun> {
    let mut by_name: BTreeMap<&str, &CheckRun> = BTreeMap::new();
    for r in runs {
        let e = by_name.entry(r.name.as_str()).or_insert(r);
        if r.id > e.id {
            *e = r;
        }
    }
    let mut v: Vec<_> = by_name.into_values().collect();
    v.sort_by_key(|r| r.id);
    v
}

/// The latest run per (suite, name) for suites on a sha:
/// `latest_ids_for_sha_and_repository` (check_run.rb:239-255). For workflow
/// suites, runs created before the suite (re)started are excluded.
pub fn latest_runs_for_sha<'a>(suites: &[CheckSuite], runs: impl IntoIterator<Item = &'a CheckRun>) -> Vec<&'a CheckRun> {
    let suites: BTreeMap<u64, &CheckSuite> = suites.iter().map(|s| (s.id, s)).collect();
    let mut latest: BTreeMap<(u64, &str), &CheckRun> = BTreeMap::new();
    for r in runs {
        let Some(suite) = suites.get(&r.check_suite_id) else { continue };
        if suite.workflow_file_path.is_some() && r.created_at < suite.started_at.unwrap_or(suite.created_at) {
            continue;
        }
        let e = latest.entry((r.check_suite_id, r.name.as_str())).or_insert(r);
        if r.id > e.id {
            *e = r;
        }
    }
    let mut v: Vec<_> = latest.into_values().collect();
    v.sort_by_key(|r| r.id);
    v
}

/// `calculate_rollup_status` (checks_rollup_helper.rb:15-20): the status of the
/// run with the lowest logical status, or `requested` when there are no runs.
/// Ties go to the first run in input order (Ruby `min_by`).
pub fn rollup_status<'a>(latest_runs: impl IntoIterator<Item = &'a CheckRun>) -> CheckStatus {
    let mut best: Option<CheckStatus> = None;
    for r in latest_runs {
        if best.is_none_or(|b| r.status.logical_rank() < b.logical_rank()) {
            best = Some(r.status);
        }
    }
    best.unwrap_or(CheckStatus::Requested)
}

/// `calculate_rollup_conclusion` (checks_rollup_helper.rb:32-38): the worst
/// conclusion in `CONCLUSIONS_HIERARCHY` among completed runs.
pub fn rollup_conclusion<'a>(latest_runs: impl IntoIterator<Item = &'a CheckRun>) -> Option<Conclusion> {
    latest_runs
        .into_iter()
        .filter(|r| r.status == CheckStatus::Completed)
        .filter_map(|r| r.conclusion)
        .min_by_key(|c| c.hierarchy_rank())
}

/// Inputs to the suite rollup that live outside the check tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SuiteContext {
    /// The suite's workflow run has a concurrency group (check_suite.rb:852-856).
    pub workflow_has_concurrency: bool,
}

/// `calculate_rollup_status_conclusion` (check_suite.rb:582-603): a suite with
/// no runs and a concurrency-limited workflow is `pending`; otherwise the run
/// rollup. The conclusion is set only when the status is `completed`.
pub fn suite_rollup(latest_runs: &[&CheckRun], ctx: SuiteContext) -> (CheckStatus, Option<Conclusion>) {
    if latest_runs.is_empty() && ctx.workflow_has_concurrency {
        return (CheckStatus::Pending, None);
    }
    let status = rollup_status(latest_runs.iter().copied());
    let conclusion = if status == CheckStatus::Completed { rollup_conclusion(latest_runs.iter().copied()) } else { None };
    (status, conclusion)
}

/// What a check run change does to its suite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteUpdate {
    pub status: CheckStatus,
    pub conclusion: Option<Conclusion>,
    pub completed_at: Option<u64>,
}

/// Recomputes a suite after one of its runs changed.
///
/// - Normal suites take the rollup; `completed_at` is set when the conclusion
///   goes from none to some, kept otherwise, cleared when it goes back to none
///   (`calculate_completed_at`, check_suite.rb:629-634).
/// - Suites with `explicit_completion` never complete from their runs: a
///   completed rollup becomes `in_progress` (or `requested` with no runs), and
///   a suite already `completed` is left alone
///   (`update_after_check_run_change_for_explicit`, check_suite.rb:636-680).
///
/// Returns `None` when nothing changes.
pub fn update_suite_after_run_change(
    suite: &CheckSuite,
    latest_runs: &[&CheckRun],
    ctx: SuiteContext,
    now: u64,
) -> Option<SuiteUpdate> {
    let (status, conclusion) = suite_rollup(latest_runs, ctx);
    if suite.explicit_completion {
        if suite.status == CheckStatus::Completed {
            return None;
        }
        let status = if status == CheckStatus::Completed {
            if latest_runs.is_empty() {
                CheckStatus::Requested
            } else {
                CheckStatus::InProgress
            }
        } else {
            status
        };
        if status == suite.status {
            return None;
        }
        return Some(SuiteUpdate { status, conclusion: suite.conclusion, completed_at: suite.completed_at });
    }
    let completed_at = match (conclusion, suite.conclusion) {
        (None, _) => None,
        (Some(_), None) => Some(now),
        (Some(_), Some(_)) => suite.completed_at,
    };
    let update = SuiteUpdate { status, conclusion, completed_at };
    if update.status == suite.status && update.conclusion == suite.conclusion && update.completed_at == suite.completed_at {
        None
    } else {
        Some(update)
    }
}

/// `set_complete_explicitly!` (check_suite.rb:686-700): only for suites with
/// `explicit_completion`; otherwise a no-op.
pub fn complete_explicitly(suite: &mut CheckSuite, conclusion: Conclusion, now: u64) -> bool {
    if !suite.explicit_completion {
        return false;
    }
    suite.conclusion = Some(conclusion);
    suite.status = CheckStatus::Completed;
    suite.completed_at = Some(now);
    true
}

/// Actions-only state consulted by `CheckSuite#rerequest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ActionsRerunContext {
    /// The suite belongs to the Actions app.
    pub actions_app: bool,
    /// The suite has a workflow run.
    pub has_workflow_run: bool,
    pub expired_workflow_run: bool,
    pub missing_workflow_run: bool,
    pub disabled_workflow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RerequestOptions {
    pub only_failed_check_runs: bool,
    pub only_failed_check_suites: bool,
}

/// What a successful rerequest does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RerequestPlan {
    /// Publish `check_run.rerequested` for each of these run ids, then reset the
    /// suite once per run (`CheckRun#rerequest` calls `suite.reset`).
    RerunFailedRuns(Vec<u64>),
    /// Publish `check_suite.rerequest` and reset the suite.
    ResetSuite,
}

/// `CheckSuite#reset` (check_suite.rb:517-532): back to `queued` (or `pending`
/// for a concurrency-limited workflow with no runs), no conclusion, restarted.
pub fn reset_suite(suite: &mut CheckSuite, ctx: SuiteContext, has_runs: bool, now: u64) {
    suite.status = if !has_runs && ctx.workflow_has_concurrency { CheckStatus::Pending } else { CheckStatus::Queued };
    suite.conclusion = None;
    suite.started_at = Some(now);
    suite.completed_at = None;
}

/// The rules of `CheckSuite#rerequest` (check_suite.rb:397-418), in legacy
/// order. The untrusted-workflow hold and Actions partial-rerun plumbing are
/// not modelled.
pub fn plan_rerequest(
    suite: &CheckSuite,
    latest_runs: &[&CheckRun],
    opts: RerequestOptions,
    actions: ActionsRerunContext,
) -> Result<RerequestPlan, ChecksError> {
    if !suite.rerequestable {
        return Err(ChecksError::NotRerequestable);
    }
    if opts.only_failed_check_runs && !actions.has_workflow_run {
        if !suite.check_runs_rerunnable {
            return Err(ChecksError::NotRerequestable);
        }
        let ids = latest_runs.iter().filter(|r| r.failed()).map(|r| r.id).collect();
        return Ok(RerequestPlan::RerunFailedRuns(ids));
    }
    if (opts.only_failed_check_suites && !suite.completed()) || (actions.actions_app && !suite.completed()) {
        return Err(ChecksError::AlreadyRerunning);
    }
    if actions.expired_workflow_run {
        return Err(ChecksError::ExpiredWorkflowRun);
    }
    if actions.missing_workflow_run {
        return Err(ChecksError::MissingWorkflowRun);
    }
    if actions.disabled_workflow {
        return Err(ChecksError::DisabledWorkflow);
    }
    if opts.only_failed_check_suites && !suite.failed() {
        return Err(ChecksError::NotRerequestable);
    }
    Ok(RerequestPlan::ResetSuite)
}

/// `CheckRun#rerequest` (check_run.rb:679-711).
pub fn check_run_rerequest(suite: &CheckSuite) -> Result<(), ChecksError> {
    if suite.check_runs_rerunnable {
        Ok(())
    } else {
        Err(ChecksError::CheckRunsNotRerunnable)
    }
}

/// `rerunnable?` (check_suite.rb:368-380), with the
/// `checks_rerunnable_non_actions_suite` flag at its default (on).
pub fn rerunnable(suite: &CheckSuite, repo_archived: bool, actions: ActionsRerunContext) -> bool {
    !repo_archived
        && (suite.check_runs_rerunnable || suite.rerequestable)
        && suite.completed()
        && !(actions.expired_workflow_run && actions.actions_app)
}

/// `annotation_level` values (check_annotation.rb:54).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationLevel {
    Failure,
    Warning,
    Notice,
}

impl AnnotationLevel {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "failure" => Some(Self::Failure),
            "warning" => Some(Self::Warning),
            "notice" => Some(Self::Notice),
            _ => None,
        }
    }

    /// `WARNING_LEVEL_SORT` (check_annotation.rb:54-61); unknown levels sort as 3.
    pub fn sort_key(raw: &str) -> u8 {
        match Self::parse(raw) {
            Some(Self::Failure) => 0,
            Some(Self::Warning) => 1,
            Some(Self::Notice) => 2,
            None => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub path: String,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub start_column: Option<u32>,
    pub end_column: Option<u32>,
    /// Kept as a string: legacy stores whatever level it is given (check_annotation.rb:56-57).
    pub annotation_level: String,
    pub message: String,
    pub title: Option<String>,
    pub raw_details: Option<String>,
}

impl Annotation {
    /// Presence and `range_validation` (check_annotation.rb:27-36, 95-128).
    pub fn validate(&self) -> Result<(), Vec<Invalid>> {
        let mut errs = Vec::new();
        for (field, blank) in [
            ("path", self.path.trim().is_empty()),
            ("start_line", self.start_line.is_none()),
            ("end_line", self.end_line.is_none()),
            ("annotation_level", self.annotation_level.trim().is_empty()),
            ("message", self.message.trim().is_empty()),
        ] {
            if blank {
                errs.push(Invalid::new(field, "can't be blank"));
            }
        }
        if self.raw_details.as_deref().is_some_and(|d| !crate::text::unicode3(d)) {
            errs.push(Invalid::new("raw_details", "doesn't accept 4-byte Unicode"));
        }
        if let (Some(start), Some(end)) = (self.start_line, self.end_line) {
            let same_line = start == end;
            if start > end {
                errs.push(Invalid::new("start_line", "must be less than or equal to `end_line`"));
                errs.push(Invalid::new("end_line", "must be greater than or equal to `start_line`"));
            }
            if let Some(sc) = self.start_column {
                if !same_line {
                    errs.push(Invalid::new("start_column", "can't be provided across multiple lines"));
                }
                if self.end_column.is_some_and(|ec| sc > ec) {
                    errs.push(Invalid::new("start_column", "must be less than or equal to `end_column`"));
                }
            }
            if let Some(ec) = self.end_column {
                if !same_line {
                    errs.push(Invalid::new("end_column", "can't be provided across multiple lines"));
                }
                if self.start_column.is_some_and(|sc| ec < sc) {
                    errs.push(Invalid::new("end_column", "must be greater than or equal to `start_column`"));
                }
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }

    /// `truncate_fields` (check_annotation.rb:209-214). `filename` is the
    /// stored name of `path`.
    pub fn truncate(&mut self) {
        truncate_bytes(&mut self.path, MAX_VARBINARY_FIELD_LENGTH);
        if let Some(t) = &mut self.title {
            truncate_bytes(t, MAX_VARBINARY_FIELD_LENGTH);
        }
        if let Some(d) = &mut self.raw_details {
            truncate_bytes(d, MAX_ANNOTATION_TEXT_BYTES);
        }
        truncate_bytes(&mut self.message, MAX_ANNOTATION_TEXT_BYTES);
    }
}

/// Annotations per create/update request are capped (check_annotation.rb:40).
pub fn check_annotation_batch(annotations: &[Annotation]) -> Result<(), ChecksError> {
    if annotations.len() > MAX_ANNOTATIONS_PER_REQUEST {
        return Err(ChecksError::invalid(
            "annotations",
            format!("exceeds a maximum quantity of {MAX_ANNOTATIONS_PER_REQUEST}"),
        ));
    }
    let mut errs = Vec::new();
    for a in annotations {
        if let Err(e) = a.validate() {
            errs.extend(e);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(ChecksError::Invalid(errs))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn run(id: u64, suite: u64, name: &str, status: CheckStatus, conclusion: Option<Conclusion>) -> CheckRun {
        CheckRun {
            id,
            repo: RepoId::new(1).unwrap(),
            check_suite_id: suite,
            name: name.into(),
            display_name: None,
            status,
            conclusion,
            details_url: None,
            external_id: None,
            output: CheckOutput::default(),
            created_at: 100,
            started_at: None,
            completed_at: None,
        }
    }

    pub fn suite(id: u64) -> CheckSuite {
        CheckSuite {
            id,
            repo: RepoId::new(1).unwrap(),
            head_sha: Oid::new(&"a".repeat(40)).unwrap(),
            app_id: 9,
            status: CheckStatus::Queued,
            conclusion: None,
            rerequestable: true,
            check_runs_rerunnable: true,
            explicit_completion: false,
            workflow_file_path: None,
            created_at: 50,
            started_at: None,
            completed_at: None,
        }
    }

    use CheckStatus::*;

    #[test]
    fn status_rollup_ranks_pending_and_waiting_before_queued() {
        let a = run(1, 1, "a", Queued, None);
        let b = run(2, 1, "b", Waiting, None);
        let c = run(3, 1, "c", Pending, None);
        assert_eq!(rollup_status([&a, &b]), Waiting);
        assert_eq!(rollup_status([&a, &b, &c]), Pending);
        let r = run(4, 1, "d", Requested, None);
        assert_eq!(rollup_status([&c, &r]), Requested);
        assert_eq!(rollup_status([]), Requested);
    }

    #[test]
    fn conclusion_rollup_uses_hierarchy() {
        let a = run(1, 1, "a", Completed, Some(Conclusion::Success));
        let b = run(2, 1, "b", Completed, Some(Conclusion::Cancelled));
        let c = run(3, 1, "c", Completed, Some(Conclusion::Stale));
        let d = run(4, 1, "d", Completed, Some(Conclusion::Failure));
        assert_eq!(rollup_conclusion([&a, &b]), Some(Conclusion::Cancelled));
        assert_eq!(rollup_conclusion([&a, &b, &c, &d]), Some(Conclusion::Stale));
        let n = run(5, 1, "n", Completed, Some(Conclusion::Neutral));
        let s = run(6, 1, "s", Completed, Some(Conclusion::Skipped));
        assert_eq!(rollup_conclusion([&s, &n]), Some(Conclusion::Neutral));
        assert_eq!(rollup_conclusion([&n, &a]), Some(Conclusion::Success));
    }

    #[test]
    fn suite_update_and_explicit_completion() {
        let s = suite(1);
        let a = run(1, 1, "a", Completed, Some(Conclusion::Success));
        let up = update_suite_after_run_change(&s, &[&a], SuiteContext::default(), 500).unwrap();
        assert_eq!(up, SuiteUpdate { status: Completed, conclusion: Some(Conclusion::Success), completed_at: Some(500) });
        let mut ex = suite(2);
        ex.explicit_completion = true;
        let up = update_suite_after_run_change(&ex, &[&a], SuiteContext::default(), 500).unwrap();
        assert_eq!(up.status, InProgress);
        assert_eq!(up.conclusion, None);
        assert!(complete_explicitly(&mut ex, Conclusion::Failure, 600));
        assert_eq!(update_suite_after_run_change(&ex, &[&a], SuiteContext::default(), 700), None);
        let ctx = SuiteContext { workflow_has_concurrency: true };
        assert_eq!(suite_rollup(&[], ctx), (Pending, None));
    }

    #[test]
    fn latest_runs_per_name() {
        let a1 = run(1, 1, "a", Completed, Some(Conclusion::Failure));
        let a2 = run(5, 1, "a", Completed, Some(Conclusion::Success));
        let b = run(3, 1, "b", InProgress, None);
        let latest = latest_runs_in_suite([&a1, &a2, &b]);
        assert_eq!(latest.iter().map(|r| r.id).collect::<Vec<_>>(), [3, 5]);
        let mut wf = suite(1);
        wf.workflow_file_path = Some(".github/workflows/ci.yml".into());
        wf.started_at = Some(200);
        let mut new = run(7, 1, "c", Queued, None);
        new.created_at = 250;
        assert_eq!(latest_runs_for_sha(&[wf], [&a1, &new]).iter().map(|r| r.id).collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn rerequest_rules() {
        let mut s = suite(1);
        let f = run(1, 1, "a", Completed, Some(Conclusion::TimedOut));
        let ok = run(2, 1, "b", Completed, Some(Conclusion::Success));
        let opts = RerequestOptions { only_failed_check_runs: true, ..Default::default() };
        let plan = plan_rerequest(&s, &[&f, &ok], opts, ActionsRerunContext::default()).unwrap();
        assert_eq!(plan, RerequestPlan::RerunFailedRuns(vec![1]));
        let only_failed_suite = RerequestOptions { only_failed_check_suites: true, ..Default::default() };
        assert_eq!(
            plan_rerequest(&s, &[], only_failed_suite, ActionsRerunContext::default()),
            Err(ChecksError::AlreadyRerunning)
        );
        s.conclusion = Some(Conclusion::Success);
        assert_eq!(
            plan_rerequest(&s, &[], only_failed_suite, ActionsRerunContext::default()),
            Err(ChecksError::NotRerequestable)
        );
        assert_eq!(plan_rerequest(&s, &[], RerequestOptions::default(), ActionsRerunContext::default()), Ok(RerequestPlan::ResetSuite));
        s.rerequestable = false;
        assert_eq!(
            plan_rerequest(&s, &[], RerequestOptions::default(), ActionsRerunContext::default()),
            Err(ChecksError::NotRerequestable)
        );
        assert!(rerunnable(&s, false, ActionsRerunContext::default()));
        assert!(!rerunnable(&s, true, ActionsRerunContext::default()));
    }

    #[test]
    fn save_callbacks_and_validation() {
        let mut r = run(1, 1, " build ", InProgress, Some(Conclusion::Success));
        r.completed_at = Some(10_000);
        r.apply_save_callbacks(1_000, true);
        assert_eq!((r.name.as_str(), r.status, r.completed_at), ("build", Completed, Some(1_000)));
        assert!(r.validate().is_ok());
        let mut bad = run(2, 1, "x", Completed, None);
        bad.details_url = Some("ftp://x".into());
        bad.output.actions_count = 4;
        let e = bad.validate().unwrap_err();
        assert_eq!(e.iter().map(|i| i.field).collect::<Vec<_>>(), ["conclusion", "details_url", "actions"]);
    }

    #[test]
    fn annotation_ranges() {
        let a = Annotation {
            path: "a.rs".into(),
            start_line: Some(3),
            end_line: Some(2),
            start_column: Some(1),
            end_column: None,
            annotation_level: "warning".into(),
            message: "m".into(),
            title: None,
            raw_details: None,
        };
        let e = a.validate().unwrap_err();
        assert_eq!(e.len(), 3);
        assert!(check_annotation_batch(&vec![a.clone(); 26]).is_err());
        assert_eq!(AnnotationLevel::sort_key("success"), 3);
    }
}
