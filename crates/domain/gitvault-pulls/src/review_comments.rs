//! Review comments and threads, data model only (legacy
//! `PullRequestReviewComment`, packages/pull_requests/app/models/pull_request_review_comment.rb,
//! and `PullRequestReviewThread`, pull_request_review_thread.rb). Diff
//! position translation is not ported.

use gitvault_core::refs::Oid;
use gitvault_issues::ids::{PullRequestId, UserId};

use crate::error::{FieldError, PullError};
use crate::model::BODY_BYTESIZE_LIMIT;
use crate::reviews::{ReviewId, ReviewState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReviewCommentId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReviewThreadId(pub u64);

/// Which side of the diff a line is on (legacy `:left` / `:right`; REST `LEFT` / `RIGHT`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Left,
    #[default]
    Right,
}

/// Legacy thread `subject_type`: `line` or `file`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubjectType {
    #[default]
    Line,
    File,
}

/// Legacy comment `state` enum (pull_request_review_comment.rb:75-78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentState {
    Pending,
    Submitted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewThread {
    pub id: ReviewThreadId,
    pub pull: PullRequestId,
    /// The review that started the thread.
    pub review: Option<ReviewId>,
    pub path: String,
    pub subject_type: SubjectType,
    /// End line of the comment range and its side.
    pub line: Option<u32>,
    pub side: Side,
    /// Start line for multi-line comments, and its side.
    pub start_line: Option<u32>,
    pub start_side: Option<Side>,
    pub resolved: bool,
    pub outdated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewComment {
    pub id: ReviewCommentId,
    pub pull: PullRequestId,
    pub review: ReviewId,
    pub thread: ReviewThreadId,
    pub user: UserId,
    pub body: String,
    pub state: CommentState,
    pub path: String,
    pub commit_id: Oid,
    pub original_commit_id: Oid,
    /// Legacy diff `position` (line index into the diff hunk); `None` when outdated.
    pub position: Option<u32>,
    pub original_position: Option<u32>,
    pub diff_hunk: Option<String>,
    /// Legacy `reply_to_id`.
    pub in_reply_to: Option<ReviewCommentId>,
}

/// Legacy comment validations (pull_request_review_comment.rb:156-205):
/// body presence and size, the review must be pending, and a reply into an
/// unpublished thread must come from the thread review's author.
pub fn validate_comment(
    body: &str,
    review_state: ReviewState,
    reply: Option<(bool, UserId)>,
    author: UserId,
) -> Result<(), PullError> {
    let mut errors = Vec::new();
    if body.trim().is_empty() {
        errors.push(FieldError::new("body", "can't be blank"));
    }
    if body.len() > BODY_BYTESIZE_LIMIT {
        errors.push(FieldError::new(
            "body",
            format!(
                "is too long (maximum is {} characters)",
                BODY_BYTESIZE_LIMIT / 4
            ),
        ));
    }
    if review_state != ReviewState::Pending {
        errors.push(FieldError::new("pull_request_review_id", "must be pending"));
    }
    // validate_reply_relations: (thread published, thread review author)
    if let Some((published, thread_author)) = reply {
        if !published && thread_author != author {
            errors.push(FieldError::new(
                "pull_request_review_thread_id",
                "must be published or must have review with same author as comment",
            ));
        }
    }
    PullError::invalid(errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_rules() {
        assert!(validate_comment("hi", ReviewState::Pending, None, UserId(1)).is_ok());
        let Err(PullError::Validation(e)) = validate_comment(
            "",
            ReviewState::Approved,
            Some((false, UserId(2))),
            UserId(1),
        ) else {
            panic!()
        };
        let msgs: Vec<String> = e.iter().map(FieldError::full_message).collect();
        assert_eq!(
            msgs,
            vec![
                "Body can't be blank",
                "Pull request review must be pending",
                "Pull request review thread must be published or must have review with same author as comment",
            ]
        );
    }
}
