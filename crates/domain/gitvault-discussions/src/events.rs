//! Webhook event data, as produced by the service (data only; delivery is
//! the webhooks crate's job).
//!
//! `discussion` events: packages/discussions/app/models/hook/event/discussion_event.rb
//! (`event_attr :action, :discussion_id, :actor_id`, :34; actions :11-27) and
//! payload hook/payload/discussion_payload.rb. `discussion_comment` events:
//! hook/event/discussion_comment_event.rb and discussion_comment_payload.rb.

use crate::ids::{CategoryId, CommentId, DiscussionId, UserId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionEventAction {
    Created,
    Edited,
    Closed,
    Reopened,
    Pinned,
    Unpinned,
    Locked,
    Unlocked,
    Transferred,
    Answered,
    Unanswered,
    Labeled,
    Unlabeled,
    CategoryChanged,
    Deleted,
}

impl DiscussionEventAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Edited => "edited",
            Self::Closed => "closed",
            Self::Reopened => "reopened",
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Locked => "locked",
            Self::Unlocked => "unlocked",
            Self::Transferred => "transferred",
            Self::Answered => "answered",
            Self::Unanswered => "unanswered",
            Self::Labeled => "labeled",
            Self::Unlabeled => "unlabeled",
            Self::CategoryChanged => "category_changed",
            Self::Deleted => "deleted",
        }
    }
}

/// `changes` of an `edited` event (discussion_event.rb:55-66): each `from`
/// value when that attribute changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditChanges {
    pub body: Option<String>,
    pub title: Option<String>,
    pub category_id: Option<CategoryId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionEvent {
    pub action: DiscussionEventAction,
    pub discussion: DiscussionId,
    pub actor: UserId,
    pub changes: Option<EditChanges>,
    /// `answer` for `answered`, `old_answer` for `unanswered` (discussion_payload.rb:79-89).
    pub answer: Option<CommentId>,
    /// `changes.category.from` for `category_changed` (discussion_payload.rb:57-63).
    pub old_category: Option<CategoryId>,
}

impl DiscussionEvent {
    pub fn new(action: DiscussionEventAction, discussion: DiscussionId, actor: UserId) -> Self {
        Self { action, discussion, actor, changes: None, answer: None, old_category: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentEventAction {
    Created,
    Edited,
    Deleted,
}

impl CommentEventAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Edited => "edited",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentEvent {
    pub action: CommentEventAction,
    pub comment: CommentId,
    pub discussion: DiscussionId,
    pub actor: UserId,
    /// `changes.body.from` for `edited` (discussion_comment_event.rb:37-45).
    pub old_body: Option<String>,
}

/// Any event the service emits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Discussion(DiscussionEvent),
    Comment(CommentEvent),
}
