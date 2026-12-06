//! Discussion comments and threaded replies
//! (packages/discussions/app/models/discussion_comment.rb).
//!
//! Threads are one level deep: a reply's parent must be a top-level comment
//! of the same discussion (`ensure_at_most_one_level_deep`, :1469-1476).

use crate::category::Category;
use crate::discussion::Discussion;
use crate::error::{DiscussionError, Errors};
use crate::ids::{CommentId, DiscussionId, RepoId, UserId};
use crate::validation::{bytesize_message, is_blank, BLANK, MYSQL_UNICODE_BLOB_LIMIT};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: CommentId,
    pub repo: RepoId,
    pub discussion: DiscussionId,
    pub author: Option<UserId>,
    pub parent: Option<CommentId>,
    pub body: String,
    /// `comment_hidden` (minimized by a moderator).
    pub hidden: bool,
    /// Body wiped by the author's deletion while replies remain.
    pub wiped: bool,
    /// Counter cache `nested_comments_count`.
    pub reply_count: u64,
    pub upvote_count: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Comment {
    pub fn top_level(&self) -> bool {
        self.parent.is_none()
    }

    /// `can_be_commented_on?` (:737-739).
    pub fn can_be_replied_to(&self) -> bool {
        self.top_level() && !self.hidden
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewComment {
    pub discussion: DiscussionId,
    pub author: UserId,
    pub parent: Option<CommentId>,
    pub body: String,
}

/// Body validations (:103-106) and the parent checks (:1457-1503).
/// `parent` is the looked-up parent row when `new.parent` is set.
pub fn validate_new(new: &NewComment, parent: Option<&Comment>) -> Result<(), DiscussionError> {
    let mut e = Errors::default();
    if is_blank(&new.body) {
        e.add("body", BLANK);
    } else if new.body.len() > MYSQL_UNICODE_BLOB_LIMIT {
        e.add("body", bytesize_message(MYSQL_UNICODE_BLOB_LIMIT));
    }
    if new.parent.is_some() {
        match parent {
            None => e.add("parent_comment", "does not exist"),
            Some(p) => {
                if p.discussion != new.discussion {
                    e.add("parent_comment", "is in a different discussion");
                }
                if p.parent.is_some() {
                    e.add("parent_comment", "is already in a thread, cannot reply to it");
                }
                if p.hidden {
                    e.add("parent_comment", "has been hidden and cannot be replied to");
                }
            }
        }
    }
    e.finish()
}

/// `DISALLOW_REASONS` (discussion_comment.rb:39-48).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerDisallowReason {
    DiscussionDeleting,
    UnsupportedCategory,
    AlreadyMarked,
    AlreadyUnmarked,
    AlreadyAnswered,
    Wiped,
    Minimized,
    ChildComment,
}

impl AnswerDisallowReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::DiscussionDeleting => "belongs to a discussion that is being deleted",
            Self::UnsupportedCategory => "does not belong to a discussion in a category that supports answers",
            Self::AlreadyMarked => "is already marked as the answer",
            Self::AlreadyUnmarked => "is not currently marked as the answer",
            Self::AlreadyAnswered => "belongs to a discussion that is already answered",
            Self::Wiped => "may not be chosen as an answer because its contents have been wiped",
            Self::Minimized => "may not be chosen as an answer because it has been minimized",
            Self::ChildComment => "is not a top-level comment",
        }
    }
}

/// `disallow_marking_as_answer_reason` (:838-858). Legacy does not use
/// `child_comment` here, so replies may be chosen.
pub fn disallow_marking(c: &Comment, d: &Discussion, cat: &Category) -> Option<AnswerDisallowReason> {
    if !cat.supports_mark_as_answer {
        return Some(AnswerDisallowReason::UnsupportedCategory);
    }
    if let Some(chosen) = d.chosen_comment {
        return Some(if chosen == c.id {
            AnswerDisallowReason::AlreadyMarked
        } else {
            AnswerDisallowReason::AlreadyAnswered
        });
    }
    if c.wiped {
        return Some(AnswerDisallowReason::Wiped);
    }
    if c.hidden {
        return Some(AnswerDisallowReason::Minimized);
    }
    None
}

/// `disallow_unmarking_as_answer_reason` (:921-935).
pub fn disallow_unmarking(c: &Comment, d: &Discussion, cat: &Category) -> Option<AnswerDisallowReason> {
    if !cat.supports_mark_as_answer {
        return Some(AnswerDisallowReason::UnsupportedCategory);
    }
    if d.chosen_comment != Some(c.id) {
        return Some(AnswerDisallowReason::AlreadyUnmarked);
    }
    None
}
