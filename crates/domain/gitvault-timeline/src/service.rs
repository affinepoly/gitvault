//! Use cases: validate, then call the ports. Authorization decisions
//! (can comment, can minimize, can react) are inputs; this unit does not
//! own the permission model.

use crate::comment::{validate_body, Classifier, IssueComment, MinimizeActor, NewComment};
use crate::error::{FieldError, TimelineError};
use crate::event::{validate_payload, IssueEvent, NewEvent};
use crate::ids::{CommentId, IssueId, Timestamp, UserId};
use crate::ports::{CommentStore, EventStore, ReactionStore};
use crate::reaction::{parse_content, ReactStatus, Reaction, ReactionCounts, ReactionSubject};
use crate::timeline::{assemble, page, Page, PageRequest, TimelineQuery, Visibility};

/// Creates a comment after body validation (issue_comment.rb:67-69).
/// `issue_converted_to_discussion` reproduces issue_comment.rb:1085-1096.
pub async fn create_comment<C: CommentStore>(
    store: &C,
    c: &NewComment,
    issue_converted_to_discussion: bool,
) -> Result<IssueComment, TimelineError> {
    let mut errs = validate_body(&c.body).err().unwrap_or_default();
    if issue_converted_to_discussion {
        errs.push(FieldError::new("base", "Cannot be modified since the issue has been converted to a discussion."));
    }
    if !errs.is_empty() {
        return Err(TimelineError::Invalid(errs));
    }
    store.insert(c).await
}

/// Edits a comment body, recording edit history.
pub async fn edit_comment<C: CommentStore>(
    store: &C,
    id: CommentId,
    body: &str,
    editor: UserId,
    now: Timestamp,
) -> Result<IssueComment, TimelineError> {
    validate_body(body).map_err(TimelineError::Invalid)?;
    store.update_body(id, body, Some(editor), now).await
}

/// Minimizes a comment (lib/github/minimize_comment.rb:12-43). Returns
/// whether anything changed.
pub async fn minimize_comment<C: CommentStore>(
    store: &C,
    id: CommentId,
    actor: MinimizeActor,
    reason: Option<String>,
    classifier: Classifier,
) -> Result<bool, TimelineError> {
    let mut c = store.get(id).await?;
    let changed = c.minimized.minimize(actor, reason, classifier);
    if changed {
        store.set_minimized(id, c.minimized).await?;
    }
    Ok(changed)
}

/// Unminimizes a comment (minimize_comment.rb:80-92).
pub async fn unminimize_comment<C: CommentStore>(
    store: &C,
    id: CommentId,
    reason: Option<String>,
) -> Result<bool, TimelineError> {
    let mut c = store.get(id).await?;
    let changed = c.minimized.unminimize(reason);
    if changed {
        store.set_minimized(id, c.minimized).await?;
    }
    Ok(changed)
}

/// `Reaction.react` (reaction/common.rb:70-91). `content` is the raw database
/// value; `subject_locked` is `!subject_unlocked?` (reaction/common.rb:131-148).
pub async fn react<R: ReactionStore>(
    store: &R,
    subject: ReactionSubject,
    user: UserId,
    content: &str,
    subject_locked: bool,
    now: Timestamp,
) -> Result<(Reaction, ReactStatus), TimelineError> {
    let emotion = parse_content(content).map_err(|e| TimelineError::Invalid(vec![e]))?;
    if subject_locked {
        return Err(TimelineError::Locked);
    }
    store.react(subject, user, emotion, now).await
}

/// `Reaction.unreact` (reaction/common.rb:102-124).
pub async fn unreact<R: ReactionStore>(
    store: &R,
    subject: ReactionSubject,
    user: UserId,
    content: &str,
    subject_locked: bool,
) -> Result<ReactStatus, TimelineError> {
    let emotion = parse_content(content).map_err(|e| TimelineError::Invalid(vec![e]))?;
    if subject_locked {
        return Err(TimelineError::Locked);
    }
    store.unreact(subject, user, emotion).await
}

/// Counts for a subject (reaction/summary.rb:12-44).
pub async fn reaction_counts<R: ReactionStore>(
    store: &R,
    subject: ReactionSubject,
    spamminess_check: bool,
) -> Result<ReactionCounts, TimelineError> {
    Ok(ReactionCounts::tally(&store.list(subject).await?, spamminess_check))
}

/// Records an event after payload validation.
pub async fn record_event<E: EventStore>(store: &E, e: &NewEvent) -> Result<IssueEvent, TimelineError> {
    validate_payload(e.event, &e.payload).map_err(TimelineError::Invalid)?;
    store.append(e).await
}

/// Loads, assembles and pages an issue's timeline. Cross references are not
/// owned here and are passed in already permission-checked.
pub async fn timeline_page<C: CommentStore, E: EventStore>(
    comments: &C,
    events: &E,
    issue: IssueId,
    cross_references: &[(crate::ids::CrossReferenceId, Timestamp)],
    vis: &Visibility,
    q: &TimelineQuery,
    req: &PageRequest,
) -> Result<Page, TimelineError> {
    let cs = comments.list_for_issue(issue).await?;
    let es = events.list_for_issue(issue).await?;
    page(&assemble(&cs, &es, cross_references, vis, q), req)
}
