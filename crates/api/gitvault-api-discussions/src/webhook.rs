//! Webhook payload bodies for `discussion` and `discussion_comment` events
//! (packages/discussions/app/models/hook/payload/discussion_payload.rb and
//! discussion_comment_payload.rb). Data only: the webhooks crate adds the
//! common keys (`repository`, `sender`, `organization`, `installation`)
//! after these, as `Hook::Payload` does, and delivers.
//!
//! Not ported: the transfer keys (`changes.old_discussion`,
//! `changes.new_discussion`, `changes.old_repository`, `changes.new_repository`)
//! since transfers are not ported.

use serde::Serialize;
use serde_json::Value;

use gitvault_discussions::{Category, Comment, CommentEvent, Discussion, DiscussionEvent, DiscussionEventAction};

use crate::serial::{category_body, comment_body, discussion_body, CategoryBody, CommentBody, DiscussionBody};
use crate::{DiscussionRepo, DiscussionsBackend};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChangeFrom<T> {
    pub from: T,
}

/// `changes` (discussion_event.rb:55-66, discussion_payload.rb:57-63).
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<ChangeFrom<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<ChangeFrom<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category_id: Option<ChangeFrom<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<ChangeFrom<CategoryBody>>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DiscussionPayload {
    pub action: &'static str,
    pub discussion: DiscussionBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<CommentBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_answer: Option<CommentBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<Value>,
}

/// Rows an event refers to besides the discussion.
#[derive(Clone, Debug, Default)]
pub struct Extras<'a> {
    /// The answer comment for `answered`/`unanswered`.
    pub answer: Option<&'a Comment>,
    /// The previous category for `category_changed`.
    pub old_category: Option<&'a Category>,
    /// The rendered label for `labeled`/`unlabeled`.
    pub label: Option<Value>,
}

/// Builds the payload for `e`.
pub async fn discussion_payload<B: DiscussionsBackend>(
    b: &B,
    repo: &DiscussionRepo,
    e: &DiscussionEvent,
    d: &Discussion,
    cat: &Category,
    extras: Extras<'_>,
) -> DiscussionPayload {
    let Extras { answer, old_category, label } = extras;
    use DiscussionEventAction as A;
    let mut p = DiscussionPayload {
        action: e.action.as_str(),
        discussion: discussion_body(b, repo, d, cat).await,
        changes: None,
        answer: None,
        old_answer: None,
        label: None,
    };
    match e.action {
        A::Edited => {
            p.changes = e.changes.as_ref().map(|c| Changes {
                body: c.body.clone().map(|from| ChangeFrom { from }),
                title: c.title.clone().map(|from| ChangeFrom { from }),
                category_id: c.category_id.map(|from| ChangeFrom { from: from.0 }),
                category: None,
            })
        }
        A::CategoryChanged => {
            p.changes = Some(Changes { category: old_category.map(|c| ChangeFrom { from: category_body(c) }), ..Default::default() })
        }
        A::Answered => {
            if let Some(c) = answer {
                p.answer = Some(comment_body(b, repo, d.number.0, c).await);
            }
        }
        A::Unanswered => {
            if let Some(c) = answer {
                p.old_answer = Some(comment_body(b, repo, d.number.0, c).await);
            }
        }
        A::Labeled | A::Unlabeled => p.label = label,
        _ => {}
    }
    p
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CommentPayload {
    pub action: &'static str,
    pub comment: CommentBody,
    pub discussion: DiscussionBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
}

pub async fn comment_payload<B: DiscussionsBackend>(
    b: &B,
    repo: &DiscussionRepo,
    e: &CommentEvent,
    c: &Comment,
    d: &Discussion,
    cat: &Category,
) -> CommentPayload {
    CommentPayload {
        action: e.action.as_str(),
        comment: comment_body(b, repo, d.number.0, c).await,
        discussion: discussion_body(b, repo, d, cat).await,
        changes: e.old_body.clone().map(|from| Changes { body: Some(ChangeFrom { from }), ..Default::default() }),
    }
}
