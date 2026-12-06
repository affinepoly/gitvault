//! Legacy enum values, discriminators and column codecs, each with its
//! definition (paths relative to `/work/decoded`), plus their pure decoders.
//! Unknown stored values are storage errors, never guesses.

use gitvault_core::StorageError;
use gitvault_issues::milestone::DueOn;
use gitvault_issues::{IssueState, MilestoneState, StateReason};
use gitvault_timeline::comment::{Classifier, HiddenBy};

use crate::issues::bad_data;

/// `assignments.assignee_type` for users (polymorphic class name,
/// packages/issues/app/models/assignment.rb `belongs_to :assignee, polymorphic: true`).
pub const ASSIGNEE_TYPE_USER: &str = "User";

/// `issue_event_details.subject_type` values (polymorphic class names,
/// packages/issues/app/models/issue_event_detail.rb:12, :56-89).
pub mod subject_type {
    pub const USER: &str = "User";
    /// Bots are users with their own STI class; read as users.
    pub const BOT: &str = "Bot";
    pub const TEAM: &str = "Team";
    pub const ISSUE: &str = "Issue";
    /// Classic projects (issue_event.rb:1163 `subject_type == Project.name`).
    pub const PROJECT: &str = "Project";
}

/// `GitVault::Prioritizable::GAP_SIZE` (lib/github/prioritizable.rb:17).
pub const PRIORITY_GAP: u64 = 100;
/// `GitVault::Prioritizable::START_VALUE = MAX_PRIORITY_VALUE / 2`
/// (lib/github/prioritizable.rb:25-27).
pub const PRIORITY_START: u64 = u64::MAX / 2;

// ---------------------------------------------------------------------------
// issues.state / issues.state_reason
// ---------------------------------------------------------------------------

/// `issues.state` is `enum('closed','open')` (db/issues-pull-requests-structure.sql;
/// `States = %w(open closed)`, packages/issues/app/models/issue/state.rb:11).
pub fn issue_state(s: Option<&str>) -> Result<IssueState, StorageError> {
    match s {
        Some("open") => Ok(IssueState::Open),
        Some("closed") => Ok(IssueState::Closed),
        other => Err(bad_data(format!("unknown issues.state {other:?}"))),
    }
}

/// `Issue::StateReasonDependency::Values = { not_planned: 1, reopened: 2, duplicate: 3 }`
/// (packages/issues/app/models/issue/state_reason_dependency.rb:22-26); `completed`
/// is NULL (:55). Also used by `issue_event_details.state_reason`
/// (issue_event_detail.rb:9 includes the same dependency).
pub mod state_reason {
    pub const NOT_PLANNED: u8 = 1;
    pub const REOPENED: u8 = 2;
    pub const DUPLICATE: u8 = 3;
}

pub fn state_reason_from_db(v: Option<u8>) -> Result<Option<StateReason>, StorageError> {
    match v {
        None => Ok(None),
        Some(state_reason::NOT_PLANNED) => Ok(Some(StateReason::NotPlanned)),
        Some(state_reason::REOPENED) => Ok(Some(StateReason::Reopened)),
        Some(state_reason::DUPLICATE) => Ok(Some(StateReason::Duplicate)),
        Some(other) => Err(bad_data(format!("unknown state_reason {other}"))),
    }
}

/// `Completed` (and `None`) are stored as NULL.
pub fn state_reason_to_db(r: Option<StateReason>) -> Option<u8> {
    match r {
        None | Some(StateReason::Completed) => None,
        Some(StateReason::NotPlanned) => Some(state_reason::NOT_PLANNED),
        Some(StateReason::Reopened) => Some(state_reason::REOPENED),
        Some(StateReason::Duplicate) => Some(state_reason::DUPLICATE),
    }
}

// ---------------------------------------------------------------------------
// milestones
// ---------------------------------------------------------------------------

/// `milestones.state` varchar (`States = %w(open closed)`, packages/issues/app/models/milestone.rb:20).
pub fn milestone_state(s: Option<&str>) -> Result<MilestoneState, StorageError> {
    match s {
        // Legacy defaults state to open on create (milestone.rb:71); a NULL is read the same way.
        None => Ok(MilestoneState::Open),
        Some(v) => MilestoneState::parse(v).ok_or_else(|| bad_data(format!("unknown milestones.state {v:?}"))),
    }
}

/// `due_on` is stored as midnight UTC of the date (`due_on=`, milestone.rb:250-256).
pub fn due_on_to_db(d: DueOn) -> String {
    format!("{:04}-{:02}-{:02} 00:00:00", d.year, d.month, d.day)
}

/// Parses `DATE_FORMAT(due_on, '%Y-%m-%d')`.
pub fn due_on_from_db(s: &str) -> Result<DueOn, StorageError> {
    let bad = || bad_data(format!("bad milestones.due_on {s:?}"));
    let mut it = s.split('-');
    let (y, m, d) = (it.next().ok_or_else(bad)?, it.next().ok_or_else(bad)?, it.next().ok_or_else(bad)?);
    if it.next().is_some() {
        return Err(bad());
    }
    Ok(DueOn {
        year: y.parse().map_err(|_| bad())?,
        month: m.parse().map_err(|_| bad())?,
        day: d.parse().map_err(|_| bad())?,
    })
}

// ---------------------------------------------------------------------------
// issue_comments minimization
// ---------------------------------------------------------------------------

/// `GitVault::MinimizeComment::ROLES` (lib/github/minimize_comment.rb:6-10).
pub fn hidden_by_from_db(v: Option<i32>) -> Result<Option<HiddenBy>, StorageError> {
    match v {
        None => Ok(None),
        Some(0) => Ok(Some(HiddenBy::Author)),
        Some(1) => Ok(Some(HiddenBy::Maintainer)),
        Some(2) => Ok(Some(HiddenBy::Staff)),
        Some(other) => Err(bad_data(format!("unknown comment_hidden_by {other}"))),
    }
}

pub fn hidden_by_to_db(v: Option<HiddenBy>) -> Option<i32> {
    v.map(|h| h as i32)
}

/// `comment_hidden_classifier` holds the database value of
/// `ReportedContentClassifiers` (app/platform/enums/reported_content_classifiers.rb).
pub fn classifier_from_db(v: Option<&str>) -> Result<Option<Classifier>, StorageError> {
    match v {
        None => Ok(None),
        Some(s) => Classifier::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .map(Some)
            .ok_or_else(|| bad_data(format!("unknown comment_hidden_classifier {s:?}"))),
    }
}

// ---------------------------------------------------------------------------
// pull_request_review_state_was
// ---------------------------------------------------------------------------

/// `PullRequestReview` workflow states (packages/pull_requests/app/models/pull_request_review.rb:177-181):
/// pending 0, commented 1, changes_requested 30, approved 40.
pub fn review_state_from_db(v: i32) -> Result<&'static str, StorageError> {
    match v {
        0 => Ok("pending"),
        1 => Ok("commented"),
        30 => Ok("changes_requested"),
        40 => Ok("approved"),
        other => Err(bad_data(format!("unknown pull_request_review_state_was {other}"))),
    }
}

pub fn review_state_to_db(s: &str) -> Result<i32, StorageError> {
    match s {
        "pending" => Ok(0),
        "commented" => Ok(1),
        "changes_requested" => Ok(30),
        "approved" => Ok(40),
        other => Err(bad_data(format!("unknown review state {other:?}"))),
    }
}

// ---------------------------------------------------------------------------
// Column codecs
// ---------------------------------------------------------------------------

/// `CompressedString`/`CompressedBinary` columns (`issues.compressed_body`,
/// `issue_comments.compressed_body`, `issue_comment_edits.compressed_diff`):
/// zstd at level 3 (lib/active_record/column_types/compressed_string.rb:51,77;
/// compressed_binary.rb:75, and its zstd control path at :101, :118).
pub fn compress(s: &str) -> Result<Vec<u8>, StorageError> {
    zstd::bulk::compress(s.as_bytes(), 3).map_err(|e| bad_data(format!("zstd compress: {e}")))
}

/// Inverse of [`compress`]; blank stays blank (`value.present?`, compressed_string.rb:50).
pub fn decompress(b: &[u8]) -> Result<String, StorageError> {
    if b.is_empty() {
        return Ok(String::new());
    }
    let raw = zstd::stream::decode_all(b).map_err(|e| bad_data(format!("zstd decompress: {e}")))?;
    String::from_utf8(raw).map_err(|_| bad_data("compressed column is not UTF-8"))
}

/// A VARBINARY/BLOB column read as UTF-8 (`StringFromBinary`).
pub fn utf8(b: Vec<u8>, column: &str) -> Result<String, StorageError> {
    String::from_utf8(b).map_err(|_| bad_data(format!("{column} is not UTF-8")))
}

/// A stored id as u64; negative values are bad data.
pub fn id(v: i64, column: &str) -> Result<u64, StorageError> {
    u64::try_from(v).map_err(|_| bad_data(format!("negative {column} {v}")))
}

/// `PinnedIssue` sort for a new pin: `pluck(:sort).max.to_i + 1`
/// (packages/issues/app/models/issue/pin_dependency.rb:15). Bug for bug: the
/// max is the lexicographic max of the strings, then Ruby `to_i` (leading
/// digits, 0 if none).
pub fn next_pin_sort<'a>(sorts: impl IntoIterator<Item = &'a str>) -> String {
    let max = sorts.into_iter().max();
    let n: i64 = max
        .map(|s| {
            let s = s.trim_start();
            let (sign, rest) = match s.strip_prefix('-') {
                Some(r) => (-1, r),
                None => (1, s.strip_prefix('+').unwrap_or(s)),
            };
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<i64>().map(|v| sign * v).unwrap_or(0)
        })
        .unwrap_or(0);
    (n + 1).to_string()
}

/// Priority for a new sub-issue at the bottom of its parent's list
/// (`add_or_replace_parent_with_lock!`, packages/hierarchy/app/models/issue/sub_issues_dependency.rb:275-288).
pub fn next_sub_issue_priority(current_min: Option<u64>) -> Result<u64, StorageError> {
    match current_min {
        None => Ok(PRIORITY_START),
        Some(m) => m.checked_sub(PRIORITY_GAP).ok_or_else(|| bad_data("sub_issues priority exhausted")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_reason_round_trip() {
        for r in [StateReason::NotPlanned, StateReason::Reopened, StateReason::Duplicate] {
            assert_eq!(state_reason_from_db(state_reason_to_db(Some(r))).unwrap(), Some(r));
        }
        assert_eq!(state_reason_to_db(Some(StateReason::Completed)), None);
        assert_eq!(state_reason_from_db(None).unwrap(), None);
        assert!(state_reason_from_db(Some(9)).is_err());
    }

    #[test]
    fn issue_and_milestone_states() {
        assert_eq!(issue_state(Some("open")).unwrap(), IssueState::Open);
        assert_eq!(issue_state(Some("closed")).unwrap(), IssueState::Closed);
        assert!(issue_state(None).is_err());
        assert!(issue_state(Some("merged")).is_err());
        assert_eq!(milestone_state(None).unwrap(), MilestoneState::Open);
        assert!(milestone_state(Some("x")).is_err());
    }

    #[test]
    fn due_on_codec() {
        let d = DueOn { year: 2024, month: 2, day: 9 };
        assert_eq!(due_on_to_db(d), "2024-02-09 00:00:00");
        assert_eq!(due_on_from_db("2024-02-09").unwrap(), d);
        assert!(due_on_from_db("2024-02").is_err());
    }

    #[test]
    fn hidden_by_and_classifier() {
        assert_eq!(hidden_by_from_db(Some(1)).unwrap(), Some(HiddenBy::Maintainer));
        assert_eq!(hidden_by_to_db(Some(HiddenBy::Staff)), Some(2));
        assert!(hidden_by_from_db(Some(3)).is_err());
        assert_eq!(classifier_from_db(Some("off-topic")).unwrap(), Some(Classifier::OffTopic));
        assert!(classifier_from_db(Some("OFF_TOPIC")).is_err());
    }

    #[test]
    fn review_states() {
        for s in ["pending", "commented", "changes_requested", "approved"] {
            assert_eq!(review_state_from_db(review_state_to_db(s).unwrap()).unwrap(), s);
        }
        assert!(review_state_from_db(2).is_err());
    }

    #[test]
    fn compression_round_trip() {
        let c = compress("hello wörld").unwrap();
        assert_eq!(&c[..4], &[0x28, 0xb5, 0x2f, 0xfd]); // zstd frame magic
        assert_eq!(decompress(&c).unwrap(), "hello wörld");
        assert_eq!(decompress(&[]).unwrap(), "");
        assert!(decompress(b"not zstd").is_err());
    }

    #[test]
    fn pin_sort_is_lexicographic_like_legacy() {
        assert_eq!(next_pin_sort([]), "1");
        assert_eq!(next_pin_sort(["1", "2"]), "3");
        // "9" > "10" as strings, so legacy computes 10 again.
        assert_eq!(next_pin_sort(["10", "9"]), "10");
        assert_eq!(next_pin_sort(["abc"]), "1");
    }

    #[test]
    fn sub_issue_priority() {
        assert_eq!(next_sub_issue_priority(None).unwrap(), 9_223_372_036_854_775_807);
        assert_eq!(next_sub_issue_priority(Some(1000)).unwrap(), 900);
        assert!(next_sub_issue_priority(Some(5)).is_err());
    }
}
