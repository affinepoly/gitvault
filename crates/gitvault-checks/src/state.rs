//! The shared state vocabulary of statuses and checks, and the combined rollup.
//!
//! Legacy: `packages/checks/app/models/status_check_config.rb` (the `STATUSES`
//! table and the state categories) and `status_check_rollup.rb`.

/// Every state a status or check run can show: a commit status state, a check
/// run conclusion, or a check run status (`CombinedStatus::CheckRunAdapter#state`
/// is `conclusion || status`, check_run_adapter.rb:8-10).
///
/// Declared in the order of legacy `StatusCheckConfig::STATUSES`
/// (status_check_config.rb:25-166); that order is the `sort_order`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum State {
    ActionRequired,
    TimedOut,
    Error,
    Failure,
    Cancelled,
    Stale,
    Expected,
    Requested,
    Queued,
    InProgress,
    Pending,
    Waiting,
    Neutral,
    Skipped,
    Success,
    StartupFailure,
    /// A check run with status `completed` but no conclusion. Legacy validation
    /// forbids it (check_run.rb:142); it never reaches a rollup.
    Completed,
}

/// `StatusCheckConfig::States` (status_check_config/states.rb).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Pending,
    Incomplete,
    Success,
    Failure,
}

impl State {
    pub const ALL: [State; 16] = [
        State::ActionRequired,
        State::TimedOut,
        State::Error,
        State::Failure,
        State::Cancelled,
        State::Stale,
        State::Expected,
        State::Requested,
        State::Queued,
        State::InProgress,
        State::Pending,
        State::Waiting,
        State::Neutral,
        State::Skipped,
        State::Success,
        State::StartupFailure,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::ActionRequired => "action_required",
            State::TimedOut => "timed_out",
            State::Error => "error",
            State::Failure => "failure",
            State::Cancelled => "cancelled",
            State::Stale => "stale",
            State::Expected => "expected",
            State::Requested => "requested",
            State::Queued => "queued",
            State::InProgress => "in_progress",
            State::Pending => "pending",
            State::Waiting => "waiting",
            State::Neutral => "neutral",
            State::Skipped => "skipped",
            State::Success => "success",
            State::StartupFailure => "startup_failure",
            State::Completed => "completed",
        }
    }

    /// Case-insensitive, as `StatusCheckConfig.for` downcases (status_check_config.rb:211).
    pub fn parse(raw: &str) -> Option<Self> {
        let lower = raw.to_ascii_lowercase();
        if lower == "completed" {
            return Some(State::Completed);
        }
        State::ALL.into_iter().find(|s| s.as_str() == lower)
    }

    /// The category from the config class each entry uses
    /// (status_check_config.rb:25-166). `requested` is a plain
    /// `StatusCheckConfig::Status` with no state, so it has no category.
    pub fn category(self) -> Option<Category> {
        match self {
            State::ActionRequired | State::Error | State::Failure | State::StartupFailure => Some(Category::Failure),
            State::TimedOut | State::Cancelled | State::Stale => Some(Category::Incomplete),
            State::Expected | State::Queued | State::InProgress | State::Pending | State::Waiting => {
                Some(Category::Pending)
            }
            State::Neutral | State::Skipped | State::Success => Some(Category::Success),
            State::Requested | State::Completed => None,
        }
    }

    /// `SUCCESS_STATES` (status_check_config.rb:177).
    pub fn is_success(self) -> bool {
        self.category() == Some(Category::Success)
    }

    /// `FAILURE_AND_INCOMPLETE_STATES` (status_check_config.rb:178).
    pub fn is_failure_or_incomplete(self) -> bool {
        matches!(self.category(), Some(Category::Failure | Category::Incomplete))
    }

    /// `STATE_SORT_ORDER` (status_check_config.rb:168-169): index in `STATUSES`,
    /// default 0 for anything not in the table.
    pub fn sort_order(self) -> usize {
        State::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// `StatusCheckConfig.adjective_state` (status_check_config.rb:183-185):
    /// the configured adjective, underscores replaced with spaces.
    pub fn adjective(self) -> &'static str {
        match self {
            State::ActionRequired => "action required",
            State::TimedOut => "timed out",
            State::Error => "errored",
            State::Failure => "failing",
            State::Cancelled => "cancelled",
            State::Stale => "marked stale by GitVault",
            State::Expected => "expected",
            State::Requested => "requested",
            State::Queued => "queued",
            State::InProgress => "in progress",
            State::Pending => "pending",
            State::Waiting => "waiting",
            State::Neutral => "neutral",
            State::Skipped => "skipped",
            State::Success => "successful",
            State::StartupFailure => "startup failure",
            State::Completed => "completed",
        }
    }
}

/// The value of `StatusCheckRollup.rollup_state` (status_check_rollup.rb:45-51).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollupState {
    Pending,
    Failure,
    Success,
}

impl RollupState {
    pub fn as_str(self) -> &'static str {
        match self {
            RollupState::Pending => "pending",
            RollupState::Failure => "failure",
            RollupState::Success => "success",
        }
    }
}

/// `StatusCheckRollup.rollup_state` (status_check_rollup.rb:45-51): no states is
/// pending; any failure or incomplete state is failure; all success states is
/// success; anything else (a pending or `requested` state) is pending.
pub fn rollup_state(states: &[State]) -> RollupState {
    if states.is_empty() {
        return RollupState::Pending;
    }
    if states.iter().any(|s| s.is_failure_or_incomplete()) {
        return RollupState::Failure;
    }
    if states.iter().all(|s| s.is_success()) {
        return RollupState::Success;
    }
    RollupState::Pending
}

/// `StatusCheckRollup.rollup_short_text` (status_check_rollup.rb:54-61):
/// `"N / M checks OK"` for failure and success, nothing for pending.
pub fn rollup_short_text(states: &[State], state: RollupState) -> Option<String> {
    match state {
        RollupState::Failure | RollupState::Success => {
            let ok = states.iter().filter(|s| s.is_success()).count();
            Some(format!("{ok} / {} checks OK", states.len()))
        }
        RollupState::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollup_matches_legacy() {
        assert_eq!(rollup_state(&[]), RollupState::Pending);
        assert_eq!(rollup_state(&[State::Success, State::Neutral, State::Skipped]), RollupState::Success);
        assert_eq!(rollup_state(&[State::Success, State::Pending]), RollupState::Pending);
        assert_eq!(rollup_state(&[State::Pending, State::Cancelled]), RollupState::Failure);
        assert_eq!(rollup_state(&[State::Error]), RollupState::Failure);
        assert_eq!(rollup_state(&[State::Success, State::Requested]), RollupState::Pending);
        assert_eq!(rollup_state(&[State::TimedOut]), RollupState::Failure);
        assert_eq!(rollup_state(&[State::Expected, State::Success]), RollupState::Pending);
    }

    #[test]
    fn short_text_and_sort_order() {
        let s = [State::Success, State::Failure, State::Neutral];
        assert_eq!(rollup_short_text(&s, rollup_state(&s)).unwrap(), "2 / 3 checks OK");
        assert_eq!(rollup_short_text(&[State::Pending], RollupState::Pending), None);
        assert_eq!(State::ActionRequired.sort_order(), 0);
        assert_eq!(State::StartupFailure.sort_order(), 15);
        assert_eq!(State::parse("IN_PROGRESS"), Some(State::InProgress));
    }
}
