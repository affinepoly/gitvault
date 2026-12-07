//! Threads, comments and reactions as stored, plus the validation error
//! shape the API renders.
//!
//! Ids, sides, subject types and comment states are `gitvault_pulls`'
//! (`review_comments`); this crate adds the stored columns the REST API
//! reads (`pull_request_review_threads`, `pull_request_review_comments`,
//! `pull_request_review_comment_reactions`).

use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{IssueNumber, PullRequestId, UserId};
use gitvault_timeline::reaction::Emotion;

pub use gitvault_pulls::review_comments::{CommentState, ReviewCommentId, ReviewThreadId, Side, SubjectType};
pub use gitvault_pulls::reviews::ReviewId;

/// Database id of a `pull_request_review_comment_reactions` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReactionId(pub u64);

/// Unix seconds.
pub type UnixTime = i64;

/// `PullRequestReviewThread`. The comment's positioning attributes are the
/// thread's (`POSITIONING_ATTRS` delegate to it,
/// pull_request_review_comment.rb:957).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub id: ReviewThreadId,
    pub repo: RepoId,
    pub pull: PullRequestId,
    /// The pull request's number, for URLs.
    pub pull_number: IssueNumber,
    /// The review that started the thread (`None` for legacy threads).
    pub review: Option<ReviewId>,
    pub subject_type: SubjectType,
    pub path: String,
    pub commit_id: Oid,
    pub original_commit_id: Oid,
    /// The comparison's start (the merge base) when the thread was created:
    /// `original_base_commit_id`, and the `base_commit_oid` legacy writes
    /// into `original_positioning`/`latest_positioning` (positioner
    /// processors `blobs.rb`, `diff_relative.rb`). `original_commit_id` is
    /// their `head_commit_oid`. `None` for threads stored without it.
    pub original_base_commit_id: Option<Oid>,
    /// Diff position in the current diff; `None` when outdated or on a file.
    pub position: Option<u32>,
    pub original_position: Option<u32>,
    pub diff_hunk: Option<String>,
    /// `left_blob`: the comment is on the left (deleted) side.
    pub left_blob: bool,
    /// Current 1-based blob line (`safe_line`); `None` when outdated.
    pub line: Option<u32>,
    pub original_line: Option<u32>,
    /// Multi-line comments only.
    pub start_line: Option<u32>,
    pub original_start_line: Option<u32>,
    pub start_side: Option<Side>,
    pub start_position_offset: Option<u32>,
    pub resolved: bool,
    pub outdated: bool,
}

impl Thread {
    /// `side` (pull_request_review_thread.rb:1428).
    pub fn side(&self) -> Side {
        if self.left_blob {
            Side::Left
        } else {
            Side::Right
        }
    }

    pub fn on_line(&self) -> bool {
        self.subject_type == SubjectType::Line
    }
}

/// `PullRequestReviewComment`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: ReviewCommentId,
    pub repo: RepoId,
    pub pull: PullRequestId,
    pub thread: ReviewThreadId,
    pub review: ReviewId,
    pub user: UserId,
    pub body: String,
    pub state: CommentState,
    /// `reply_to_id`: the thread's first comment, for replies.
    pub reply_to: Option<ReviewCommentId>,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
    /// `hide_from_user?` for everyone but the author: the author is spammy.
    pub user_hidden: bool,
}

impl Comment {
    pub fn is_pending(&self) -> bool {
        self.state == CommentState::Pending
    }

    /// `reply?` (pull_request_review_comment.rb:885).
    pub fn is_reply(&self) -> bool {
        self.reply_to.is_some()
    }

    /// `hide_from_user?(viewer)`: a spammy author's content is hidden from
    /// everyone else.
    pub fn hidden_from(&self, viewer: Option<UserId>) -> bool {
        self.user_hidden && viewer != Some(self.user)
    }
}

/// `PullRequestReviewCommentReaction`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub id: ReactionId,
    pub comment: ReviewCommentId,
    pub user: UserId,
    pub emotion: Emotion,
    pub created_at: UnixTime,
    /// The reacting user is spammy (`not_spammy` scope, counts).
    pub user_hidden: bool,
}

/// The record a validation error belongs to: the `resource` of
/// `Api::Serializer.validation_errors` (`@base.class.name`, serializer.rb:260).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Comment,
    Thread,
    Review,
}

impl Resource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Comment => "PullRequestReviewComment",
            Self::Thread => "PullRequestReviewThread",
            Self::Review => "PullRequestReview",
        }
    }
}

/// One ActiveModel error: `errors.add(attribute, message)`. `attribute` is
/// `"base"` for record-level errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    pub resource: Resource,
    pub attribute: &'static str,
    pub message: String,
}

impl Invalid {
    pub fn new(resource: Resource, attribute: &'static str, message: impl Into<String>) -> Self {
        Self { resource, attribute, message: message.into() }
    }
}
