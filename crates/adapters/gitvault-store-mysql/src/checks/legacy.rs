//! Legacy enum values, each with its definition (paths relative to
//! `/work/decoded`), plus the pure decoders and encoders for them.

use gitvault_checks::check::{CheckStatus, Conclusion};
use gitvault_checks::deployment::DeploymentState;
use gitvault_checks::status::CommitState;
use gitvault_core::StorageError;

use crate::checks::bad_data;

/// `check_runs.status` / `check_suites.status`:
/// `enum :status, { requested: -1, queued: 0, in_progress: 1, completed: 2, waiting: 3, pending: 4 }`
/// (packages/checks/app/models/check_run.rb:99-106); suites reuse it
/// (`enum :status, CheckRun.statuses`, packages/checks/app/models/check_suite.rb:117).
pub mod status {
    pub const REQUESTED: i32 = -1;
    pub const QUEUED: i32 = 0;
    pub const IN_PROGRESS: i32 = 1;
    pub const COMPLETED: i32 = 2;
    pub const WAITING: i32 = 3;
    pub const PENDING: i32 = 4;
}

/// `check_runs.conclusion`:
/// `enum :conclusion, { neutral: 0, success: 1, failure: 2, cancelled: 3,
/// action_required: 4, timed_out: 5, skipped: 6, stale: 7 }`
/// (packages/checks/app/models/check_run.rb:107-116); suites add
/// `startup_failure: 8` (packages/checks/app/models/check_suite.rb:118).
pub mod conclusion {
    pub const NEUTRAL: i32 = 0;
    pub const SUCCESS: i32 = 1;
    pub const FAILURE: i32 = 2;
    pub const CANCELLED: i32 = 3;
    pub const ACTION_REQUIRED: i32 = 4;
    pub const TIMED_OUT: i32 = 5;
    pub const SKIPPED: i32 = 6;
    pub const STALE: i32 = 7;
    /// Suites only.
    pub const STARTUP_FAILURE: i32 = 8;
}

pub fn check_status(table: &str, v: i32) -> Result<CheckStatus, StorageError> {
    Ok(match v {
        status::REQUESTED => CheckStatus::Requested,
        status::QUEUED => CheckStatus::Queued,
        status::IN_PROGRESS => CheckStatus::InProgress,
        status::COMPLETED => CheckStatus::Completed,
        status::WAITING => CheckStatus::Waiting,
        status::PENDING => CheckStatus::Pending,
        other => return Err(bad_data(format!("{table}.status: unknown value {other}"))),
    })
}

pub fn check_status_value(s: CheckStatus) -> i32 {
    match s {
        CheckStatus::Requested => status::REQUESTED,
        CheckStatus::Queued => status::QUEUED,
        CheckStatus::InProgress => status::IN_PROGRESS,
        CheckStatus::Completed => status::COMPLETED,
        CheckStatus::Waiting => status::WAITING,
        CheckStatus::Pending => status::PENDING,
    }
}

/// `allow_startup_failure` is true for `check_suites` only.
pub fn conclusion_of(table: &str, v: Option<i32>, allow_startup_failure: bool) -> Result<Option<Conclusion>, StorageError> {
    let Some(v) = v else { return Ok(None) };
    Ok(Some(match v {
        conclusion::NEUTRAL => Conclusion::Neutral,
        conclusion::SUCCESS => Conclusion::Success,
        conclusion::FAILURE => Conclusion::Failure,
        conclusion::CANCELLED => Conclusion::Cancelled,
        conclusion::ACTION_REQUIRED => Conclusion::ActionRequired,
        conclusion::TIMED_OUT => Conclusion::TimedOut,
        conclusion::SKIPPED => Conclusion::Skipped,
        conclusion::STALE => Conclusion::Stale,
        conclusion::STARTUP_FAILURE if allow_startup_failure => Conclusion::StartupFailure,
        other => return Err(bad_data(format!("{table}.conclusion: unknown value {other}"))),
    }))
}

pub fn conclusion_value(c: Conclusion) -> i32 {
    match c {
        Conclusion::Neutral => conclusion::NEUTRAL,
        Conclusion::Success => conclusion::SUCCESS,
        Conclusion::Failure => conclusion::FAILURE,
        Conclusion::Cancelled => conclusion::CANCELLED,
        Conclusion::ActionRequired => conclusion::ACTION_REQUIRED,
        Conclusion::TimedOut => conclusion::TIMED_OUT,
        Conclusion::Skipped => conclusion::SKIPPED,
        Conclusion::Stale => conclusion::STALE,
        Conclusion::StartupFailure => conclusion::STARTUP_FAILURE,
    }
}

/// `statuses.state` is a string: `validates_inclusion_of :state, in: States - %W[expected]`
/// (packages/statuses/app/models/status.rb:70; `States`, status.rb:38).
/// The column default `'unknown'` (db/repositories-actions-checks-structure.sql)
/// is not a valid state and decodes as bad data.
pub fn commit_state(v: &str) -> Result<CommitState, StorageError> {
    match v {
        "error" | "failure" | "pending" | "success" => {
            CommitState::parse(v).ok_or_else(|| bad_data(format!("statuses.state: unknown value {v:?}")))
        }
        other => Err(bad_data(format!("statuses.state: unknown value {other:?}"))),
    }
}

/// `deployment_statuses.state` and `deployments.latest_status_state` are strings:
/// `STATES = [IN_PROGRESS, "queued", "pending", SUCCESS, "failure", INACTIVE, "error", "waiting"]`
/// (packages/checks/app/models/deployment_status.rb:13, validated at :49).
pub fn deployment_state(column: &str, v: &str) -> Result<DeploymentState, StorageError> {
    DeploymentState::parse(v).ok_or_else(|| bad_data(format!("{column}: unknown value {v:?}")))
}

/// `deployment_statuses.target_url` is the domain's `log_url`:
/// `rename_column target_url: :log_url` (packages/checks/app/models/deployment_status.rb:59).
pub const DEPLOYMENT_STATUS_LOG_URL_COLUMN: &str = "target_url";

#[cfg(test)]
mod tests {
    use super::*;

    const STATUSES: [CheckStatus; 6] = [
        CheckStatus::Requested,
        CheckStatus::Queued,
        CheckStatus::InProgress,
        CheckStatus::Completed,
        CheckStatus::Waiting,
        CheckStatus::Pending,
    ];

    const CONCLUSIONS: [Conclusion; 9] = [
        Conclusion::Neutral,
        Conclusion::Success,
        Conclusion::Failure,
        Conclusion::Cancelled,
        Conclusion::ActionRequired,
        Conclusion::TimedOut,
        Conclusion::Skipped,
        Conclusion::Stale,
        Conclusion::StartupFailure,
    ];

    #[test]
    fn status_round_trips_and_agrees_with_domain() {
        for s in STATUSES {
            let v = check_status_value(s);
            assert_eq!(v, i32::from(s.db_value()));
            assert_eq!(check_status("check_runs", v).unwrap(), s);
        }
        assert!(check_status("check_runs", 5).is_err());
        assert!(check_status("check_runs", -2).is_err());
    }

    #[test]
    fn conclusion_round_trips_and_agrees_with_domain() {
        for c in CONCLUSIONS {
            let v = conclusion_value(c);
            assert_eq!(v, i32::from(c.db_value()));
            assert_eq!(conclusion_of("check_suites", Some(v), true).unwrap(), Some(c));
        }
        assert_eq!(conclusion_of("check_runs", None, false).unwrap(), None);
        assert!(conclusion_of("check_runs", Some(8), false).is_err());
        assert!(conclusion_of("check_suites", Some(9), true).is_err());
        assert!(conclusion_of("check_suites", Some(-1), true).is_err());
    }

    #[test]
    fn commit_state_strings() {
        for s in ["error", "failure", "pending", "success"] {
            assert_eq!(commit_state(s).unwrap().as_str(), s);
        }
        assert!(commit_state("unknown").is_err());
        assert!(commit_state("expected").is_err());
        assert!(commit_state("SUCCESS").is_err());
    }

    #[test]
    fn deployment_state_strings() {
        for s in ["in_progress", "queued", "pending", "success", "failure", "inactive", "error", "waiting"] {
            assert_eq!(deployment_state("deployment_statuses.state", s).unwrap().as_str(), s);
        }
        assert!(deployment_state("deployment_statuses.state", "unknown").is_err());
    }
}
