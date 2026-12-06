//! Issue comments: body validation, edit history and minimization.

use crate::error::FieldError;
use crate::ids::{CommentEditId, CommentId, IssueId, RepoId, Timestamp, UserId};

/// `MYSQL_UNICODE_BLOB_LIMIT` (lib/github/config/mysql.rb:253): the body
/// bytesize cap (packages/issues/app/models/issue_comment.rb:69).
pub const BODY_MAX_BYTES: usize = 262_144;

/// `UserContentEditable::MAX_EDITS_LIMIT`
/// (packages/community_and_safety/app/models/user_content_editable.rb:10).
/// History past this is trimmed asynchronously, oldest first.
pub const MAX_EDITS: usize = 100;

/// Validates a comment body (issue_comment.rb:68-69).
///
/// - `validates_presence_of :body, message: "cannot be blank"`: Rails
///   `blank?`, so whitespace-only bodies are rejected.
/// - `bytesize: { maximum: MYSQL_UNICODE_BLOB_LIMIT }` with the message
///   `"is too long (maximum is #{max / 4} characters)"`
///   (lib/github/validations/bytesize_validator.rb). The `unicode: true`
///   check is enforced by `&str` being valid UTF-8.
///
/// Legacy only runs the bytesize check when the body changed; callers
/// validate on create and on body edits, which is equivalent.
pub fn validate_body(body: &str) -> Result<(), Vec<FieldError>> {
    let mut errs = Vec::new();
    if body.chars().all(char::is_whitespace) {
        errs.push(FieldError::new("body", "cannot be blank"));
    }
    if body.len() > BODY_MAX_BYTES {
        errs.push(FieldError::new(
            "body",
            format!("is too long (maximum is {} characters)", BODY_MAX_BYTES / 4),
        ));
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// Who minimized a comment: `GitVault::MinimizeComment::ROLES`
/// (lib/github/minimize_comment.rb:6-10), stored in `comment_hidden_by`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HiddenBy {
    Author = 0,
    Maintainer = 1,
    Staff = 2,
}

/// `ReportedContentClassifiers` (app/platform/enums/reported_content_classifiers.rb),
/// stored in `comment_hidden_classifier` by its database value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classifier {
    Spam,
    Abuse,
    OffTopic,
    Outdated,
    Duplicate,
    Resolved,
    LowQuality,
}

impl Classifier {
    pub const ALL: [Classifier; 7] = [
        Self::Spam,
        Self::Abuse,
        Self::OffTopic,
        Self::Outdated,
        Self::Duplicate,
        Self::Resolved,
        Self::LowQuality,
    ];

    /// Database / REST value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Abuse => "abuse",
            Self::OffTopic => "off-topic",
            Self::Outdated => "outdated",
            Self::Duplicate => "duplicate",
            Self::Resolved => "resolved",
            Self::LowQuality => "low-quality",
        }
    }

    /// GraphQL enum name.
    pub fn graphql_name(self) -> &'static str {
        match self {
            Self::Spam => "SPAM",
            Self::Abuse => "ABUSE",
            Self::OffTopic => "OFF_TOPIC",
            Self::Outdated => "OUTDATED",
            Self::Duplicate => "DUPLICATE",
            Self::Resolved => "RESOLVED",
            Self::LowQuality => "LOW_QUALITY",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s || c.graphql_name() == s)
    }
}

/// The `comment_hidden*` columns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Minimized {
    pub hidden: bool,
    /// Free-text reason; kept on unminimize (minimize_comment.rb:86-90).
    pub reason: Option<String>,
    pub classifier: Option<Classifier>,
    pub by: Option<HiddenBy>,
}

/// Who is minimizing, as `set_minimized` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinimizeActor {
    pub site_admin: bool,
    /// `repository.pushable_by?(actor)`.
    pub can_push: bool,
    /// Request came through stafftools (`is_staff_actor`).
    pub staff: bool,
}

impl Minimized {
    /// `set_minimized` (minimize_comment.rb:12-43). Returns `false` when the
    /// call is a no-op (already minimized with the same reason and classifier).
    /// Permission (`async_minimizable_by?`, issue_comment.rb:399) is the
    /// caller's job.
    pub fn minimize(&mut self, actor: MinimizeActor, reason: Option<String>, classifier: Classifier) -> bool {
        if self.hidden && self.reason == reason && self.classifier == Some(classifier) {
            return false;
        }
        let by = if actor.staff && actor.site_admin {
            HiddenBy::Staff
        } else if actor.can_push {
            HiddenBy::Maintainer
        } else {
            HiddenBy::Author
        };
        *self = Minimized { hidden: true, reason, classifier: Some(classifier), by: Some(by) };
        true
    }

    /// `set_unminimized` (minimize_comment.rb:80-90). `comment_hidden_by` is
    /// left as it was; the classifier is cleared; the reason is overwritten.
    pub fn unminimize(&mut self, reason: Option<String>) -> bool {
        if !self.hidden && self.reason == reason {
            return false;
        }
        self.hidden = false;
        self.reason = reason;
        self.classifier = None;
        true
    }
}

/// Facts for `async_unminimizable_by?` (issue_comment.rb:455-483), the
/// non-fine-grained-permission path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnminimizeFacts {
    pub actor_present: bool,
    pub site_admin: bool,
    /// `can_have_granular_permissions?` and writable on issues/pulls.
    pub app_with_write: bool,
    pub can_push: bool,
    pub actor_is_author: bool,
}

/// issue_comment.rb:455-483: a maintainer-hidden comment needs push access;
/// an author-hidden one may also be restored by its author. Staff-hidden
/// comments only by site admins.
pub fn can_unminimize(m: &Minimized, f: UnminimizeFacts) -> bool {
    if !f.actor_present {
        return false;
    }
    if f.site_admin || f.app_with_write {
        return true;
    }
    match m.by {
        Some(HiddenBy::Maintainer) => f.can_push,
        Some(HiddenBy::Author) => f.can_push || f.actor_is_author,
        _ => false,
    }
}

/// An `issue_comments` row (the fields this domain owns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueComment {
    pub id: CommentId,
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    /// `None` for a deleted (ghost) author.
    pub user_id: Option<UserId>,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub minimized: Minimized,
}

/// What a caller supplies to create a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewComment {
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub user_id: UserId,
    pub body: String,
    pub at: Timestamp,
}

/// An `issue_comment_edits` row
/// (packages/issues/app/models/issue_comment_edit.rb; columns from
/// `UserContentEdit::Core`). `diff` holds the full body at that revision,
/// not a diff, despite its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentEdit {
    pub id: CommentEditId,
    pub comment_id: CommentId,
    pub editor_id: Option<UserId>,
    pub edited_at: Timestamp,
    pub diff: String,
    pub deleted_at: Option<Timestamp>,
    pub deleted_by: Option<UserId>,
}

/// The edits `update_body` appends
/// (packages/community_and_safety/app/models/user_content_editable.rb:117-150).
///
/// When the body changes and there is no history yet, first an "initial"
/// edit is written with the comment's author, the old body and
/// `edited_at = created_at`; then one edit for the new body by `editor`.
/// Returns `(editor, edited_at, diff)` triples; empty when nothing changed.
pub fn edits_for_body_change(
    comment: &IssueComment,
    has_history: bool,
    new_body: &str,
    editor: Option<UserId>,
    now: Timestamp,
) -> Vec<(Option<UserId>, Timestamp, String)> {
    if comment.body == new_body {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(2);
    if !has_history {
        out.push((comment.user_id, comment.created_at, comment.body.clone()));
    }
    out.push((editor, now, new_body.to_owned()));
    out
}
