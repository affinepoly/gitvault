//! Legacy enum values and discriminators, each with its definition
//! (paths relative to `/work/decoded`), plus the pure decoders for them.
//! Unknown values are storage errors, never guesses.

use gitvault_core::StorageError;
use gitvault_pulls::{ReviewState, ReviewableState};

use crate::pulls::bad_data;

/// `enum :reviewable_state, { ready: 0, in_progress: 10, draft: 20 }`
/// (packages/pull_requests/app/models/pull_request.rb:412).
pub mod reviewable_state {
    pub const READY: u8 = 0;
    pub const IN_PROGRESS: u8 = 10;
    pub const DRAFT: u8 = 20;
}

/// `enum :fork_collab_state, { denied: 0, allowed: 1 }`
/// (packages/pull_requests/app/models/pull_request.rb:421).
pub mod fork_collab_state {
    pub const DENIED: i32 = 0;
    pub const ALLOWED: i32 = 1;
}

/// `issues.state` and `pull_requests.status`: `enum('closed','open')` in the
/// dump; `pull_request.status = issue.state` (pull_request.rb:2547-2549,
/// `Issue#sync_pull_request_status`, packages/issues/app/models/issue.rb:589-595).
pub const OPEN: &str = "open";
pub const CLOSED: &str = "closed";

/// `review_requests.reviewer_type` (packages/pull_requests/app/models/review_request.rb:82-84).
pub mod reviewer_type {
    pub const USER: &str = "User";
    pub const TEAM: &str = "Team";
    pub const BUSINESS_TEAM: &str = "BusinessTeam";
}

/// `issue_events.event` values written here.
pub mod event {
    /// `PullRequestReview#dismiss` (packages/pull_requests/app/models/pull_request_review.rb:1558-1565).
    pub const REVIEW_DISMISSED: &str = "review_dismissed";
    /// `PullRequest#mark_as_merged` (packages/pull_requests/app/models/pull_request.rb:3550-3552).
    pub const MERGED: &str = "merged";
    /// `mark_as_merged` then `close(actor)` (pull_request.rb:3567); also the
    /// event of a `merged_indirectly` merge, which carries the commit id.
    pub const CLOSED: &str = "closed";
}

/// `pull_requests.reviewable_state` -> `ReviewableState`.
pub fn reviewable(v: u8) -> Result<ReviewableState, StorageError> {
    match v {
        reviewable_state::READY => Ok(ReviewableState::Ready),
        reviewable_state::IN_PROGRESS => Ok(ReviewableState::InProgress),
        reviewable_state::DRAFT => Ok(ReviewableState::Draft),
        other => Err(bad_data(format!("pull_requests.reviewable_state: unknown value {other}"))),
    }
}

pub fn reviewable_value(s: ReviewableState) -> u8 {
    match s {
        ReviewableState::Ready => reviewable_state::READY,
        ReviewableState::InProgress => reviewable_state::IN_PROGRESS,
        ReviewableState::Draft => reviewable_state::DRAFT,
    }
}

/// `pull_requests.fork_collab_state` -> `fork_collab_allowed`.
pub fn fork_collab(v: i32) -> Result<bool, StorageError> {
    match v {
        fork_collab_state::DENIED => Ok(false),
        fork_collab_state::ALLOWED => Ok(true),
        other => Err(bad_data(format!("pull_requests.fork_collab_state: unknown value {other}"))),
    }
}

pub fn fork_collab_value(allowed: bool) -> i32 {
    if allowed {
        fork_collab_state::ALLOWED
    } else {
        fork_collab_state::DENIED
    }
}

/// `issues.state` -> open?
pub fn issue_open(v: Option<&str>) -> Result<bool, StorageError> {
    match v {
        Some(OPEN) => Ok(true),
        Some(CLOSED) => Ok(false),
        other => Err(bad_data(format!("issues.state: unknown value {other:?}"))),
    }
}

/// `pull_requests.mergeable`: `attribute :mergeable, ActiveRecord::Type::Boolean`
/// (pull_request.rb:526), stored as NULL / 0 / 1.
pub fn mergeable(v: Option<u8>) -> Result<Option<bool>, StorageError> {
    match v {
        None => Ok(None),
        Some(0) => Ok(Some(false)),
        Some(1) => Ok(Some(true)),
        Some(other) => Err(bad_data(format!("pull_requests.mergeable: unknown value {other}"))),
    }
}

/// `pull_request_reviews.state` (workflow states, pull_request_review.rb:177-212;
/// the values live in `ReviewState::db_value`).
pub fn review_state(v: i32) -> Result<ReviewState, StorageError> {
    u8::try_from(v)
        .ok()
        .and_then(ReviewState::from_db)
        .ok_or_else(|| bad_data(format!("pull_request_reviews.state: unknown value {v}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewable_round_trips_and_rejects_unknown() {
        for s in [ReviewableState::Ready, ReviewableState::InProgress, ReviewableState::Draft] {
            assert_eq!(reviewable(reviewable_value(s)).unwrap(), s);
        }
        assert!(reviewable(5).is_err());
    }

    #[test]
    fn fork_collab_and_mergeable() {
        assert!(fork_collab(fork_collab_value(true)).unwrap());
        assert!(!fork_collab(fork_collab_value(false)).unwrap());
        assert!(fork_collab(2).is_err());
        assert_eq!(mergeable(None).unwrap(), None);
        assert_eq!(mergeable(Some(1)).unwrap(), Some(true));
        assert_eq!(mergeable(Some(0)).unwrap(), Some(false));
        assert!(mergeable(Some(2)).is_err());
    }

    #[test]
    fn issue_state_and_review_state() {
        assert!(issue_open(Some("open")).unwrap());
        assert!(!issue_open(Some("closed")).unwrap());
        assert!(issue_open(None).is_err());
        assert_eq!(review_state(40).unwrap(), ReviewState::Approved);
        assert_eq!(review_state(50).unwrap(), ReviewState::Dismissed);
        assert!(review_state(2).is_err());
        assert!(review_state(-1).is_err());
    }
}
