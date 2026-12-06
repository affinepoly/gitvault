//! Workflow runs and jobs: status/conclusion, attempts, and the rerun, approve
//! and cancel rules Rails enforces before it calls the run service.
//!
//! A workflow run's status and conclusion are its check suite's
//! (`packages/actions/app/models/actions/workflow_run.rb:883-910`); a job's are
//! its check run's (`packages/checks/app/models/check_run.rb:99-116`).

use crate::error::{ActionsError, RerunRefusal, RerunVerb};
use crate::{Timestamp, DAY, HOUR};

/// `CheckRun.statuses` (check_run.rb:99-106); suites share it (check_suite.rb:117).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// Actions only: created, job not yet queued in the actions service.
    Requested,
    Queued,
    InProgress,
    Completed,
    /// Actions only: waiting on a gate (environment protection).
    Waiting,
    /// Actions only: waiting for group-based concurrency.
    Pending,
}

impl Status {
    /// The stored integer (check_run.rb:99-106).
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

    /// `STALE_RUN_STATUSES` (workflow_run.rb:34).
    pub fn is_stale_candidate(self) -> bool {
        matches!(self, Self::Queued | Self::Pending | Self::InProgress)
    }
}

/// `CheckRun.conclusions` (check_run.rb:107-116) plus the suite-only
/// `startup_failure: 8` (check_suite.rb:118).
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
    /// Suite (run) only.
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
        match self {
            Self::Neutral => "neutral",
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Cancelled => "cancelled",
            Self::ActionRequired => "action_required",
            Self::TimedOut => "timed_out",
            Self::Skipped => "skipped",
            Self::Stale => "stale",
            Self::StartupFailure => "startup_failure",
        }
    }

    /// `StatusCheckConfig::FAILURE_AND_INCOMPLETE_STATES`, used by
    /// `CheckRun#failed?` (check_run.rb:840-843; status_check_config.rb:24-172).
    pub fn is_failed(self) -> bool {
        matches!(
            self,
            Self::Failure
                | Self::Cancelled
                | Self::TimedOut
                | Self::StartupFailure
                | Self::ActionRequired
                | Self::Stale
        )
    }
}

/// `Actions::WorkflowRunActionRequiredReason.reason`
/// (workflow_run_action_required_reason.rb:12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionRequiredReason {
    Unspecified,
    UntrustedWorkflow,
}

/// Who is asking for a rerun. Public APIs may not release an untrusted hold
/// (`UNTRUSTED_HOLD_BLOCKED_SOURCES`, check_suite.rb:477).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RerunSource {
    Unspecified,
    Web,
    PublicApi,
}

/// What to rerun (`CheckSuite#rerequest` params, check_suite.rb:383-397).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RerunScope {
    All,
    /// `only_failed_check_runs: true`.
    FailedJobs,
    /// `only_check_run_id`.
    SingleJob { check_run_id: u64 },
}

/// The current execution (attempt) of a run (`Actions::WorkflowRunExecution`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    pub attempt: u32,
    pub external_id: String,
    pub completed: bool,
    /// Present once the run service accepted the attempt (check_suite.rb:991-995).
    pub run_stamp_url: Option<String>,
}

/// A job of the latest execution (`Actions::WorkflowJobRun` + its check run).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub check_run_id: u64,
    /// Check run `external_id` (the job id in the run plan).
    pub external_id: Option<String>,
    /// Check run `number`; present only for Actions check runs.
    pub number: Option<u32>,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
}

/// The healer's artificial external id; not rerequestable (check_run/actions_dependency.rb:300-304).
pub const HEALER_EXTERNAL_ID: &str = "gitvault-actions";

impl Job {
    /// `CheckRun#actions_rerequestable?` (check_run/actions_dependency.rb:302-304).
    pub fn actions_rerequestable(&self) -> bool {
        self.number.is_some()
            && self.external_id.as_deref().is_some_and(|e| !e.is_empty() && e != HEALER_EXTERNAL_ID)
    }

    fn failed(&self) -> bool {
        self.status == Status::Completed && self.conclusion.is_some_and(Conclusion::is_failed)
    }
}

/// The Rails-owned facts about a workflow run and its check suite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowRun {
    pub id: u64,
    pub repository_id: u64,
    pub workflow_id: u64,
    pub run_number: u64,
    pub status: Status,
    pub conclusion: Option<Conclusion>,
    /// Check suite `created_at`.
    pub created_at: Timestamp,
    /// Check suite `updated_at` (the requeue time while a rerun is processing).
    pub updated_at: Timestamp,
    pub cancelled_at: Option<Timestamp>,
    /// Check suite `rerequestable` column.
    pub rerequestable: bool,
    /// Check suite `head_repository_id`.
    pub head_repository_id: u64,
    /// The run was triggered by a pull request (`trigger.is_a?(PullRequest)`).
    pub triggered_by_pull_request: bool,
    /// The run's actor is the Actions bot.
    pub actor_is_actions_bot: bool,
    /// `workflow_run.workflow.disabled?` (see `workflow::Workflow::disabled`).
    pub workflow_disabled: bool,
    /// The suite says it is a workflow run but the row is gone (check_suite/actions_dependency.rb:115-121).
    pub workflow_run_missing: bool,
    pub workflow_file_path: String,
    /// `imposer_repository_id` (> 0 for required workflows, workflow_run.rb:335-337).
    pub imposer_repository_id: u64,
    pub action_required_reason: Option<ActionRequiredReason>,
    /// All of the run's logs expired (the plan is deleted with them).
    pub logs_expired: bool,
    pub latest_execution: Option<Execution>,
    pub jobs: Vec<Job>,
}

/// `STUCK_RETRY_THRESHOLD` (workflow_run.rb:38).
pub const STUCK_RETRY_THRESHOLD: i64 = 12 * HOUR;
/// `STALE_RUN_THRESHOLD` (workflow_run.rb:33).
pub const STALE_RUN_THRESHOLD: i64 = 24 * HOUR;
/// `CheckSuite::DEFAULT_STALE_THRESHOLD` (check_suite.rb:40).
pub const DEFAULT_STALE_THRESHOLD: i64 = 31 * DAY;
/// `expired_workflow_run?` uses `1.month.ago` (check_suite/actions_dependency.rb:111-113).
/// Rails months are calendar months; this port uses 30 days.
pub const RERUN_WINDOW: i64 = 30 * DAY;
/// Staff force-cancel eligibility (check_suite/actions_dependency.rb:227-229).
pub const FORCE_CANCEL_STAFF_AGE: i64 = DAY;
/// `SUPPORTED_REUSE_EVENT_TYPES` (workflow_run.rb:40-44).
pub const SUPPORTED_REUSE_EVENT_TYPES: [&str; 3] = ["push", "pull_request", "merge_group"];

/// Feature flags that change these rules in legacy. Defaults match legacy defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunFlags {
    /// `actions_hold_untrusted_workflows` (check_suite.rb:481).
    pub hold_untrusted_workflows: bool,
    /// `actions_cancel_stuck_rerun` (workflow_run.rb:787).
    pub cancel_stuck_rerun: bool,
    /// `actions_cancel_unqueued_run_409` (workflow_runs.rb:585).
    pub cancel_unqueued_run_409: bool,
    /// `actions_cancel_run_handle_404` (workflow_runs.rb:721).
    pub cancel_run_handle_404: bool,
    /// `allow_approve_actions_bot_pr_via_api` (workflow_runs.rb:473).
    pub approve_actions_bot_runs: bool,
    /// `GitVault.enterprise?` (check_suite.rb:991-992).
    pub enterprise: bool,
}

impl WorkflowRun {
    pub fn completed(&self) -> bool {
        self.status == Status::Completed
    }

    /// `cancelled?` (workflow_run.rb:907-909).
    pub fn cancelled(&self) -> bool {
        self.conclusion == Some(Conclusion::Cancelled) && self.cancelled_at.is_some()
    }

    pub fn required_workflow_run(&self) -> bool {
        self.imposer_repository_id > 0
    }

    /// `current_attempt_num` (workflow_run.rb:767-769): the attempt, once > 1.
    pub fn current_attempt(&self) -> u32 {
        self.latest_execution.as_ref().map_or(1, |e| e.attempt.max(1))
    }

    /// `has_multiple_attempts` (workflow_run.rb:759-761).
    pub fn has_multiple_attempts(&self) -> bool {
        self.current_attempt() > 1
    }

    /// The attempt number the next rerun creates (check_suite.rb:446-447).
    pub fn next_attempt(&self) -> u32 {
        self.current_attempt() + 1
    }

    /// `processing_retry?` (workflow_run.rb:772-777).
    pub fn processing_retry(&self) -> bool {
        matches!(self.status, Status::Pending | Status::Queued)
            && self.latest_execution.as_ref().is_some_and(|e| e.completed)
    }

    /// `stuck_processing_retry?` (workflow_run.rb:786-793).
    pub fn stuck_processing_retry(&self, now: Timestamp, flags: RunFlags) -> bool {
        flags.cancel_stuck_rerun && self.processing_retry() && self.updated_at < now - STUCK_RETRY_THRESHOLD
    }

    /// `expired_workflow_run?` (check_suite/actions_dependency.rb:111-113).
    pub fn expired(&self, now: Timestamp) -> bool {
        self.created_at < now - RERUN_WINDOW
    }

    /// `deleteable?` (workflow_run.rb:497-501).
    pub fn deleteable(&self, now: Timestamp) -> bool {
        self.completed() || self.created_at < now - DEFAULT_STALE_THRESHOLD
    }

    /// `CheckSuite#cancelable?` (check_suite.rb:987-989).
    pub fn cancelable(&self) -> bool {
        !self.completed() && !self.workflow_file_path.is_empty()
    }

    /// `queued_to_backend?` (check_suite.rb:991-995).
    pub fn queued_to_backend(&self, flags: RunFlags) -> bool {
        flags.enterprise || self.latest_execution.as_ref().is_some_and(|e| e.run_stamp_url.is_some())
    }

    /// `is_fork_pr_run?` (app/api/workflow_runs.rb:830-833).
    pub fn is_fork_pr_run(&self) -> bool {
        self.triggered_by_pull_request && self.head_repository_id != self.repository_id
    }

    fn action_required(&self) -> bool {
        self.conclusion == Some(Conclusion::ActionRequired)
    }

    /// `failed_workflow_job_runs` (workflow_run.rb:912-918).
    pub fn failed_rerequestable_jobs(&self) -> Vec<&Job> {
        self.jobs.iter().filter(|j| j.failed() && j.actions_rerequestable()).collect()
    }
}

/// What the run service is asked to rerun (`actions_meta.rerun_info`, check_suite.rb:418-428).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RerunPlan {
    pub attempt: u32,
    /// `Some` for partial reruns: the previous plan id and the job ids to rerun.
    pub partial: Option<PartialRerun>,
    pub enable_debug_logging: bool,
    /// Whether this rerun releases an untrusted-workflow hold (instrumented in legacy).
    pub releases_untrusted_hold: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialRerun {
    pub plan_id: String,
    pub job_ids: Vec<String>,
}

/// `CheckSuite#rerequest` for an Actions suite (check_suite.rb:397-430 and
/// check_suite/actions_dependency.rb:408-429). Checks run in legacy order.
pub fn plan_rerun(
    run: &WorkflowRun,
    scope: RerunScope,
    source: RerunSource,
    enable_debug_logging: bool,
    now: Timestamp,
    flags: RunFlags,
) -> Result<RerunPlan, RerunRefusal> {
    use RerunRefusal::*;
    if !run.rerequestable {
        return Err(NotRerequestable);
    }
    // enforce_untrusted_workflow_hold! (check_suite.rb:479-493)
    let untrusted_hold = run.action_required()
        && flags.hold_untrusted_workflows
        && run.action_required_reason == Some(ActionRequiredReason::UntrustedWorkflow);
    if untrusted_hold && source == RerunSource::PublicApi {
        return Err(UntrustedWorkflowApproval);
    }
    if !run.completed() {
        return Err(AlreadyRerunning);
    }
    if run.expired(now) {
        return Err(ExpiredWorkflowRun);
    }
    if run.workflow_run_missing {
        return Err(MissingWorkflowRun);
    }
    if run.workflow_disabled {
        return Err(DisabledWorkflow);
    }
    let partial = match scope {
        RerunScope::All => None,
        RerunScope::FailedJobs | RerunScope::SingleJob { .. } => {
            if run.logs_expired {
                return Err(ExpiredLogs);
            }
            let job_ids: Vec<String> = match scope {
                RerunScope::SingleJob { check_run_id } => {
                    let ids: Vec<String> = run
                        .jobs
                        .iter()
                        .filter(|j| j.check_run_id == check_run_id)
                        .map(|j| j.external_id.clone().unwrap_or_default())
                        .collect();
                    if ids.len() != 1 {
                        return Err(PreviousJobAttempt);
                    }
                    ids
                }
                _ => {
                    let ids: Vec<String> = run
                        .failed_rerequestable_jobs()
                        .into_iter()
                        .map(|j| j.external_id.clone().unwrap_or_default())
                        .collect();
                    if ids.is_empty() {
                        return Err(NotRerequestable);
                    }
                    ids
                }
            };
            let plan_id = run.latest_execution.as_ref().map(|e| e.external_id.clone()).unwrap_or_default();
            Some(PartialRerun { plan_id, job_ids })
        }
    };
    Ok(RerunPlan { attempt: run.next_attempt(), partial, enable_debug_logging, releases_untrusted_hold: untrusted_hold })
}

/// `POST .../approve` preconditions (app/api/workflow_runs.rb:468-481), then
/// the rerun with source `public_api` (`:484`).
pub fn plan_approval(run: &WorkflowRun, now: Timestamp, flags: RunFlags) -> Result<RerunPlan, ActionsError> {
    if !run.action_required() {
        return Err(ActionsError::forbidden("This workflow run is not waiting for approval"));
    }
    if flags.approve_actions_bot_runs {
        if !(run.is_fork_pr_run() || run.actor_is_actions_bot) {
            return Err(ActionsError::forbidden(
                "This run is not from a fork pull request or queued by the Actions bot",
            ));
        }
    } else if !run.is_fork_pr_run() {
        return Err(ActionsError::forbidden("This run is not from a fork pull request"));
    }
    plan_rerun(run, RerunScope::All, RerunSource::PublicApi, false, now, flags)
        .map_err(|refusal| ActionsError::Rerun { refusal, verb: RerunVerb::Approve })
}

/// What a cancel request should do after the Rails-side checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelDecision {
    /// Ask the run service to cancel (check_suite.rb:997-1010).
    CallRunService { force: bool },
    /// A rerun is stuck in requeue: complete the suite locally
    /// (`complete_stuck_rerun!`, workflow_run.rb:804-811).
    CompleteStuckRerunLocally,
}

/// `POST .../cancel` and `.../force-cancel` (app/api/workflow_runs.rb:566-591, 611-636).
pub fn decide_cancel(run: &WorkflowRun, force: bool, now: Timestamp, flags: RunFlags) -> Result<CancelDecision, ActionsError> {
    if run.completed() {
        return Err(ActionsError::conflict("Cannot cancel a workflow run that is completed."));
    }
    if run.processing_retry() && run.latest_execution.is_some() {
        if run.stuck_processing_retry(now, flags) {
            return Ok(CancelDecision::CompleteStuckRerunLocally);
        }
        return Err(ActionsError::conflict("Cannot cancel a workflow re-run that has not yet queued."));
    }
    if flags.cancel_unqueued_run_409 && !run.queued_to_backend(flags) {
        return Err(ActionsError::conflict("Cannot cancel a workflow run that has not been queued yet."));
    }
    Ok(CancelDecision::CallRunService { force })
}

/// `force_set_cancellation_eligible?` (check_suite/actions_dependency.rb:227-229),
/// combined with `force_set_cancellation_state`'s guard (`:206-208`).
pub fn staff_force_cancel_eligible(run: &WorkflowRun, now: Timestamp) -> bool {
    run.cancelable() && run.updated_at < now - FORCE_CANCEL_STAFF_AGE
}

/// The state written by a staff force cancellation (check_suite/actions_dependency.rb:206-225):
/// suite completed/cancelled, every incomplete job completed/cancelled.
pub fn apply_staff_force_cancel(run: &mut WorkflowRun, now: Timestamp) {
    run.cancelled_at = Some(now);
    run.status = Status::Completed;
    run.conclusion = Some(Conclusion::Cancelled);
    for j in run.jobs.iter_mut().filter(|j| j.status != Status::Completed) {
        j.status = Status::Completed;
        j.conclusion = Some(Conclusion::Cancelled);
    }
}

/// `deliver_cancel_result!` failure mapping (app/api/workflow_runs.rb:718-730):
/// a run-service 404 is a 409 behind a flag, anything else a 500.
pub fn cancel_failure(upstream_status: u16, flags: RunFlags) -> ActionsError {
    if upstream_status == 404 && flags.cancel_run_handle_404 {
        ActionsError::conflict("Cannot cancel a workflow run that is not in progress.")
    } else {
        ActionsError::Upstream { message: "Failed to cancel workflow run".into() }
    }
}

/// Delete-logs refusal (workflow_runs.rb:418-419; workflow_run.rb:862).
pub fn check_delete_logs(run: &WorkflowRun) -> Result<(), ActionsError> {
    if run.completed() {
        Ok(())
    } else {
        Err(ActionsError::forbidden("Unable to delete logs while the workflow is running"))
    }
}

/// Delete-run refusal (workflow_runs.rb:446-447; workflow_run.rb:503-504).
pub fn check_delete_run(run: &WorkflowRun, now: Timestamp) -> Result<(), ActionsError> {
    if run.deleteable(now) {
        Ok(())
    } else {
        Err(ActionsError::forbidden("Could not delete the workflow run"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const NOW: Timestamp = 1_700_000_000;

    pub(crate) fn run() -> WorkflowRun {
        WorkflowRun {
            id: 1,
            repository_id: 10,
            workflow_id: 5,
            run_number: 1,
            status: Status::Completed,
            conclusion: Some(Conclusion::Failure),
            created_at: NOW - DAY,
            updated_at: NOW - DAY,
            cancelled_at: None,
            rerequestable: true,
            head_repository_id: 10,
            triggered_by_pull_request: false,
            actor_is_actions_bot: false,
            workflow_disabled: false,
            workflow_run_missing: false,
            workflow_file_path: ".gitvault/workflows/ci.yml".into(),
            imposer_repository_id: 0,
            action_required_reason: None,
            logs_expired: false,
            latest_execution: Some(Execution {
                attempt: 1,
                external_id: "plan-1".into(),
                completed: true,
                run_stamp_url: Some("stamp".into()),
            }),
            jobs: vec![
                Job {
                    check_run_id: 100,
                    external_id: Some("job-a".into()),
                    number: Some(1),
                    status: Status::Completed,
                    conclusion: Some(Conclusion::Failure),
                },
                Job {
                    check_run_id: 101,
                    external_id: Some("job-b".into()),
                    number: Some(2),
                    status: Status::Completed,
                    conclusion: Some(Conclusion::Success),
                },
            ],
        }
    }

    #[test]
    fn rerun_all_increments_attempt() {
        let p = plan_rerun(&run(), RerunScope::All, RerunSource::PublicApi, true, NOW, RunFlags::default()).unwrap();
        assert_eq!(p.attempt, 2);
        assert!(p.partial.is_none());
        assert!(p.enable_debug_logging);
    }

    #[test]
    fn rerun_failed_jobs_picks_failed_rerequestable() {
        let p = plan_rerun(&run(), RerunScope::FailedJobs, RerunSource::Web, false, NOW, RunFlags::default()).unwrap();
        assert_eq!(p.partial, Some(PartialRerun { plan_id: "plan-1".into(), job_ids: vec!["job-a".into()] }));
    }

    #[test]
    fn rerun_failed_jobs_none_failed() {
        let mut r = run();
        r.jobs[0].conclusion = Some(Conclusion::Success);
        let e = plan_rerun(&r, RerunScope::FailedJobs, RerunSource::Web, false, NOW, RunFlags::default());
        assert_eq!(e, Err(RerunRefusal::NotRerequestable));
    }

    #[test]
    fn healer_job_not_rerequestable() {
        let mut r = run();
        r.jobs[0].external_id = Some(HEALER_EXTERNAL_ID.into());
        assert!(r.failed_rerequestable_jobs().is_empty());
    }

    #[test]
    fn single_job_must_match_once() {
        let e = plan_rerun(&run(), RerunScope::SingleJob { check_run_id: 999 }, RerunSource::Web, false, NOW, RunFlags::default());
        assert_eq!(e, Err(RerunRefusal::PreviousJobAttempt));
        let p = plan_rerun(&run(), RerunScope::SingleJob { check_run_id: 101 }, RerunSource::Web, false, NOW, RunFlags::default()).unwrap();
        assert_eq!(p.partial.unwrap().job_ids, vec!["job-b".to_string()]);
    }

    #[test]
    fn rerun_refusals_in_legacy_order() {
        let f = RunFlags::default();
        let mut r = run();
        r.status = Status::InProgress;
        r.created_at = NOW - 40 * DAY;
        assert_eq!(plan_rerun(&r, RerunScope::All, RerunSource::Web, false, NOW, f), Err(RerunRefusal::AlreadyRerunning));
        r.status = Status::Completed;
        assert_eq!(plan_rerun(&r, RerunScope::All, RerunSource::Web, false, NOW, f), Err(RerunRefusal::ExpiredWorkflowRun));
        r.created_at = NOW;
        r.workflow_disabled = true;
        assert_eq!(plan_rerun(&r, RerunScope::All, RerunSource::Web, false, NOW, f), Err(RerunRefusal::DisabledWorkflow));
        r.workflow_disabled = false;
        r.logs_expired = true;
        assert_eq!(plan_rerun(&r, RerunScope::FailedJobs, RerunSource::Web, false, NOW, f), Err(RerunRefusal::ExpiredLogs));
        r.rerequestable = false;
        assert_eq!(plan_rerun(&r, RerunScope::All, RerunSource::Web, false, NOW, f), Err(RerunRefusal::NotRerequestable));
    }

    #[test]
    fn rerun_messages() {
        assert_eq!(RerunRefusal::ExpiredLogs.message(RerunVerb::Retry), "This workflow run cannot be retried");
        assert_eq!(RerunRefusal::DisabledWorkflow.message(RerunVerb::Approve), "Unable to approve and run disabled workflow");
    }

    fn fork_pr_run() -> WorkflowRun {
        let mut r = run();
        r.conclusion = Some(Conclusion::ActionRequired);
        r.triggered_by_pull_request = true;
        r.head_repository_id = 11;
        r
    }

    #[test]
    fn approve_rules() {
        let f = RunFlags::default();
        assert!(plan_approval(&fork_pr_run(), NOW, f).is_ok());

        let mut r = fork_pr_run();
        r.conclusion = Some(Conclusion::Failure);
        assert_eq!(plan_approval(&r, NOW, f).unwrap_err().message(), "This workflow run is not waiting for approval");

        let mut r = fork_pr_run();
        r.head_repository_id = 10;
        r.actor_is_actions_bot = true;
        assert_eq!(plan_approval(&r, NOW, f).unwrap_err().message(), "This run is not from a fork pull request");
        let bot = RunFlags { approve_actions_bot_runs: true, ..f };
        assert!(plan_approval(&r, NOW, bot).is_ok());
    }

    #[test]
    fn untrusted_hold_blocks_public_api_only() {
        let mut r = fork_pr_run();
        r.action_required_reason = Some(ActionRequiredReason::UntrustedWorkflow);
        let f = RunFlags { hold_untrusted_workflows: true, ..RunFlags::default() };
        assert_eq!(
            plan_approval(&r, NOW, f).unwrap_err().message(),
            "This workflow run cannot be approved and run through the API"
        );
        let p = plan_rerun(&r, RerunScope::All, RerunSource::Web, false, NOW, f).unwrap();
        assert!(p.releases_untrusted_hold);
    }

    #[test]
    fn cancel_rules() {
        let f = RunFlags::default();
        assert_eq!(
            decide_cancel(&run(), false, NOW, f).unwrap_err().message(),
            "Cannot cancel a workflow run that is completed."
        );
        let mut r = run();
        r.status = Status::Queued; // reset but no new execution yet
        r.updated_at = NOW - 13 * HOUR;
        assert_eq!(
            decide_cancel(&r, false, NOW, f).unwrap_err().message(),
            "Cannot cancel a workflow re-run that has not yet queued."
        );
        let stuck = RunFlags { cancel_stuck_rerun: true, ..f };
        assert_eq!(decide_cancel(&r, false, NOW, stuck), Ok(CancelDecision::CompleteStuckRerunLocally));

        let mut r = run();
        r.status = Status::InProgress;
        r.latest_execution.as_mut().unwrap().completed = false;
        r.latest_execution.as_mut().unwrap().run_stamp_url = None;
        assert_eq!(decide_cancel(&r, true, NOW, f), Ok(CancelDecision::CallRunService { force: true }));
        let unq = RunFlags { cancel_unqueued_run_409: true, ..f };
        assert_eq!(
            decide_cancel(&r, false, NOW, unq).unwrap_err().message(),
            "Cannot cancel a workflow run that has not been queued yet."
        );
    }

    #[test]
    fn cancel_failure_mapping() {
        let f = RunFlags { cancel_run_handle_404: true, ..RunFlags::default() };
        assert_eq!(cancel_failure(404, f).message(), "Cannot cancel a workflow run that is not in progress.");
        assert_eq!(cancel_failure(500, f).message(), "Failed to cancel workflow run");
    }

    #[test]
    fn staff_force_cancel() {
        let mut r = run();
        r.status = Status::InProgress;
        r.jobs[1].status = Status::InProgress;
        r.jobs[1].conclusion = None;
        assert!(!staff_force_cancel_eligible(&r, r.updated_at + HOUR));
        assert!(staff_force_cancel_eligible(&r, NOW + 1));
        apply_staff_force_cancel(&mut r, NOW);
        assert!(r.cancelled());
        assert_eq!(r.jobs[1].conclusion, Some(Conclusion::Cancelled));
        assert_eq!(r.jobs[0].conclusion, Some(Conclusion::Failure));
    }

    #[test]
    fn delete_rules() {
        let mut r = run();
        assert!(check_delete_run(&r, NOW).is_ok());
        r.status = Status::InProgress;
        assert!(check_delete_logs(&r).is_err());
        assert!(check_delete_run(&r, NOW).is_err());
        assert!(check_delete_run(&r, NOW + 31 * DAY).is_ok());
    }
}
