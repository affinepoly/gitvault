//! Discussions (packages/discussions/app/models/discussion.rb).

use crate::category::Category;
use crate::error::{DiscussionError, Errors};
use crate::ids::{CategoryId, CommentId, DiscussionId, IssueId, IssueNumber, RepoId, UserId};
use crate::validation::{bytesize_message, is_blank, BLANK, MYSQL_UNICODE_BLOB_LIMIT};

/// VARBINARY title limit (discussion.rb:154).
pub const TITLE_BYTESIZE_LIMIT: usize = 1024;
/// Body limit (discussion.rb:168).
pub const BODY_BYTESIZE_LIMIT: usize = MYSQL_UNICODE_BLOB_LIMIT;

/// `enum :state` (discussion.rb:92-101). `locked` (3) became `locked_at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionState {
    Open,
    Converting,
    Error,
    Transferring,
    Closed,
    Draft,
    Scheduled,
}

impl DiscussionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Converting => "converting",
            Self::Error => "error",
            Self::Transferring => "transferring",
            Self::Closed => "closed",
            Self::Draft => "draft",
            Self::Scheduled => "scheduled",
        }
    }
}

/// discussion/state_reasonable.rb:9-17.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateReason {
    Resolved,
    Outdated,
    Duplicate,
    Reopened,
}

impl StateReason {
    /// The serialized enum value (`T::Enum#serialize`): lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resolved => "resolved",
            Self::Outdated => "outdated",
            Self::Duplicate => "duplicate",
            Self::Reopened => "reopened",
        }
    }

    /// state_reasonable.rb:19-30.
    pub fn description(self) -> &'static str {
        match self {
            Self::Resolved => "The discussion has been resolved",
            Self::Outdated => "The discussion is no longer relevant",
            Self::Duplicate => "The discussion is a duplicate of another",
            Self::Reopened => "The discussion was reopened",
        }
    }
}

/// state_reasonable.rb:33-55.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Resolved,
    Outdated,
    Duplicate,
}

impl From<CloseReason> for StateReason {
    fn from(r: CloseReason) -> Self {
        match r {
            CloseReason::Resolved => Self::Resolved,
            CloseReason::Outdated => Self::Outdated,
            CloseReason::Duplicate => Self::Duplicate,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub id: DiscussionId,
    pub repo: RepoId,
    pub number: IssueNumber,
    pub category: CategoryId,
    /// `None` once the author is deleted (ghost).
    pub author: Option<UserId>,
    pub title: String,
    pub body: String,
    pub state: DiscussionState,
    pub state_reason: Option<StateReason>,
    pub closed_by: Option<UserId>,
    /// `locked_at` (locking_dependency.rb:146-148).
    pub locked_at: Option<i64>,
    /// Lock that still allows reactions (locking_dependency.rb:42-55).
    pub allow_reactions: bool,
    pub chosen_comment: Option<CommentId>,
    pub chosen_by: Option<UserId>,
    pub chosen_at: Option<i64>,
    /// Set when the discussion was converted from an issue.
    pub issue: Option<IssueId>,
    pub comment_count: u64,
    pub upvote_count: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Discussion {
    pub fn locked(&self) -> bool {
        self.locked_at.is_some()
    }

    /// `publishable?`: drafts and scheduled discussions (state_dependency.rb:126-129).
    pub fn publishable(&self) -> bool {
        matches!(self.state, DiscussionState::Draft | DiscussionState::Scheduled)
    }

    /// API `state`: `locked` when locked, else the state name
    /// (app/api/serializer/discussions_dependency.rb:44-48).
    pub fn api_state(&self) -> &'static str {
        if self.locked() {
            "locked"
        } else {
            self.state.as_str()
        }
    }

    /// `active_lock_reason`: always "resolved" when locked (locking_dependency.rb:150-157).
    pub fn active_lock_reason(&self) -> Option<&'static str> {
        self.locked().then_some("resolved")
    }
}

/// Input for a new discussion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDiscussion {
    pub repo: RepoId,
    pub category: CategoryId,
    pub author: UserId,
    pub title: String,
    pub body: String,
}

/// Field validations of discussion.rb:163-179 that need only the record and
/// its category: title presence and size, body presence and size, category
/// in the same repository and not being deleted. Title is stripped first
/// (`strip_title`, :158). Permission-based checks are in the service.
pub fn validate_fields(
    title: &str,
    body: &str,
    repo: RepoId,
    category: &Category,
    on_create: bool,
) -> Result<String, DiscussionError> {
    let title = title.trim().to_owned();
    let mut e = Errors::default();
    if title.is_empty() {
        e.add("title", BLANK);
    } else if title.len() > TITLE_BYTESIZE_LIMIT {
        e.add("title", bytesize_message(TITLE_BYTESIZE_LIMIT));
    }
    if body.len() > BODY_BYTESIZE_LIMIT {
        e.add("body", bytesize_message(BODY_BYTESIZE_LIMIT));
    }
    // body_can_be_empty? is true only for converted issues and releases.
    if on_create && is_blank(body) {
        e.add("body", BLANK);
    }
    if category.repo != repo {
        e.add("category", "must belong to the same repository");
    }
    if category.deleting {
        e.add("category", "is being deleted");
    }
    e.finish()?;
    Ok(title)
}

/// `cannot_change_poll_discussion_category` and
/// `cannot_change_to_poll_discussion_category` (discussion.rb:1782-1804).
pub fn validate_category_change(from: &Category, to: &Category) -> Result<(), DiscussionError> {
    if from.supports_polls && !to.supports_polls {
        return Err(DiscussionError::invalid("category", "cannot change a poll's category"));
    }
    if !from.supports_polls && to.supports_polls {
        return Err(DiscussionError::invalid(
            "category",
            "cannot change a non-poll discussion category to a poll supporting category",
        ));
    }
    Ok(())
}
