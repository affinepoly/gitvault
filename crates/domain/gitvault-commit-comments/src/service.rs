//! Operations over the ports: validate, then write.

use gitvault_core::ids::RepoId;
use gitvault_timeline::ids::UserId;

use crate::error::CommitCommentError;
use crate::model::{normalized, validate_create, validate_update, CommitComment, CommitCommentId, NewCommitComment, WriteFacts};
use crate::ports::{CommentRow, CommitCommentReactionStore, CommitCommentStore};
use crate::reaction::{CommitCommentReaction, Emotion, ReactStatus};

/// `CommitComment.new(attributes).save` (app/api/repository_commit_comments.rb:87-88,113-115).
/// `author_hidden` is the author's current spammy flag.
pub async fn create<S: CommitCommentStore>(
    store: &S,
    c: &NewCommitComment,
    facts: &WriteFacts,
    author_hidden: bool,
    now: i64,
) -> Result<CommitComment, CommitCommentError> {
    validate_create(c, facts).map_err(CommitCommentError::Invalid)?;
    let (path, position, line) = normalized(c);
    let row = CommentRow {
        repo: c.repo,
        user: c.user,
        commit_id: c.commit_id.clone().unwrap_or_default(),
        body: c.body.clone().unwrap_or_default(),
        path,
        position,
        line,
        created_at: now,
        user_hidden: author_hidden,
    };
    Ok(store.insert(&row).await?)
}

/// `comment.update_body(body, current_user)` (repository_commit_comments.rb:156).
pub async fn update_body<S: CommitCommentStore>(
    store: &S,
    current: &CommitComment,
    body: &str,
    facts: &WriteFacts,
    now: i64,
) -> Result<CommitComment, CommitCommentError> {
    validate_update(current, body, facts).map_err(CommitCommentError::Invalid)?;
    store
        .update_body(current.repo, current.id, body, now)
        .await?
        .ok_or(CommitCommentError::NotFound)
}

/// `comment.destroy` (repository_commit_comments.rb:185). Reactions go with it.
pub async fn delete<S: CommitCommentStore>(store: &S, repo: RepoId, id: CommitCommentId) -> Result<(), CommitCommentError> {
    if store.delete(repo, id).await? {
        Ok(())
    } else {
        Err(CommitCommentError::NotFound)
    }
}

/// `Reaction.react` (repository_commit_comment_reactions.rb:52-55).
pub async fn react<S: CommitCommentReactionStore>(
    store: &S,
    comment: CommitCommentId,
    user: UserId,
    emotion: Emotion,
    user_hidden: bool,
    now: i64,
) -> Result<(ReactStatus, CommitCommentReaction), CommitCommentError> {
    Ok(store.react(comment, user, emotion, user_hidden, now).await?)
}

/// `Reaction.unreact` (repository_commit_comment_reactions.rb:84-88): keyed
/// on the acting user, not on the reaction's author.
pub async fn unreact<S: CommitCommentReactionStore>(
    store: &S,
    comment: CommitCommentId,
    user: UserId,
    emotion: Emotion,
) -> Result<(), CommitCommentError> {
    Ok(store.unreact(comment, user, emotion).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemCommitComments;
    use crate::model::PositionInput;

    #[tokio::test]
    async fn lifecycle() {
        let m = MemCommitComments::default();
        let repo = RepoId::new(5).unwrap();
        let mut n = NewCommitComment {
            repo,
            user: UserId(1),
            commit_id: Some("c".repeat(40)),
            body: Some("hi".into()),
            path: Some("a.rb".into()),
            position: PositionInput::Number(2),
            line: Some(3),
        };
        let c = create(&m, &n, &WriteFacts::default(), false, 10).await.unwrap();
        assert_eq!((c.path.as_deref(), c.position, c.line, c.created_at), (Some("a.rb"), Some(2), Some(3), 10));
        n.body = None;
        assert!(matches!(create(&m, &n, &WriteFacts::default(), false, 10).await, Err(CommitCommentError::Invalid(_))));

        let u = update_body(&m, &c, "edited", &WriteFacts::default(), 20).await.unwrap();
        assert_eq!((u.body.as_str(), u.updated_at), ("edited", 20));

        let (s, r) = react(&m, c.id, UserId(2), Emotion::Heart, false, 30).await.unwrap();
        assert_eq!(s, ReactStatus::Created);
        let (s, r2) = react(&m, c.id, UserId(2), Emotion::Heart, false, 31).await.unwrap();
        assert_eq!((s, r2.id), (ReactStatus::Exists, r.id));
        unreact(&m, c.id, UserId(3), Emotion::Heart).await.unwrap();
        assert_eq!(m.reaction_count(), 1);

        delete(&m, repo, c.id).await.unwrap();
        assert_eq!(m.reaction_count(), 0);
        assert_eq!(delete(&m, repo, c.id).await, Err(CommitCommentError::NotFound));
    }
}
