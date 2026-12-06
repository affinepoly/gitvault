//! Ports. Adapters (MySQL) implement these; tests use [`crate::memory`].
//! Validation happens in [`crate::service`] before a port is called.

use std::future::Future;

use crate::comment::{CommentEdit, IssueComment, Minimized, NewComment};
use crate::error::TimelineError;
use crate::event::{IssueEvent, NewEvent};
use crate::ids::{CommentId, IssueId, Timestamp, UserId};
use crate::reaction::{Emotion, ReactStatus, Reaction, ReactionSubject};

/// `issue_comments` + `issue_comment_edits`.
pub trait CommentStore {
    fn insert<'a>(&'a self, c: &'a NewComment) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a;

    fn get(&self, id: CommentId) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + '_;

    /// All comments of an issue, any order.
    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueComment>, TimelineError>> + Send + '_;

    /// Sets the body and appends the edit rows from
    /// [`crate::comment::edits_for_body_change`] in one transaction
    /// (user_content_editable.rb:122-158).
    fn update_body<'a>(
        &'a self,
        id: CommentId,
        body: &'a str,
        editor: Option<UserId>,
        now: Timestamp,
    ) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a;

    /// Edit history, oldest first.
    fn edits(&self, id: CommentId) -> impl Future<Output = Result<Vec<CommentEdit>, TimelineError>> + Send + '_;

    fn set_minimized(&self, id: CommentId, m: Minimized) -> impl Future<Output = Result<(), TimelineError>> + Send + '_;
}

/// `issue_reactions` / `issue_comment_reactions`. Unique on
/// `(subject, user, content)`.
pub trait ReactionStore {
    /// `find_or_create_by` (reaction/common.rb:72-73): `Exists` if present.
    fn react(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
        now: Timestamp,
    ) -> impl Future<Output = Result<(Reaction, ReactStatus), TimelineError>> + Send + '_;

    /// Deletes if present; returns `Deleted` either way (reaction/common.rb:102-119).
    fn unreact(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
    ) -> impl Future<Output = Result<ReactStatus, TimelineError>> + Send + '_;

    /// Reactions on a subject, oldest first.
    fn list(&self, subject: ReactionSubject) -> impl Future<Output = Result<Vec<Reaction>, TimelineError>> + Send + '_;
}

/// `issue_events` + `issue_event_details`.
pub trait EventStore {
    fn append<'a>(&'a self, e: &'a NewEvent) -> impl Future<Output = Result<IssueEvent, TimelineError>> + Send + 'a;

    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueEvent>, TimelineError>> + Send + '_;
}
