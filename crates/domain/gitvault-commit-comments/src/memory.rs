//! In-memory adapters for tests. One [`MemCommitComments`] holds both
//! comments and reactions, so deleting a comment drops its reactions.

use std::collections::BTreeMap;
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_timeline::ids::UserId;

use crate::model::{CommitComment, CommitCommentId};
use crate::ports::{CommentRow, CommitCommentReactionStore, CommitCommentStore};
use crate::reaction::{CommitCommentReaction, Emotion, ReactStatus, ReactionId};

#[derive(Default)]
struct State {
    comments: BTreeMap<CommitCommentId, CommitComment>,
    reactions: BTreeMap<ReactionId, CommitCommentReaction>,
    next_comment: u64,
    next_reaction: u64,
}

#[derive(Default)]
pub struct MemCommitComments {
    state: Mutex<State>,
}

impl MemCommitComments {
    /// Stores a comment as is (for fixtures); its id is kept.
    pub fn put(&self, c: CommitComment) {
        let mut s = self.state.lock().unwrap();
        s.next_comment = s.next_comment.max(c.id.0);
        s.comments.insert(c.id, c);
    }

    /// Stores a reaction as is (for fixtures); its id is kept.
    pub fn put_reaction(&self, r: CommitCommentReaction) {
        let mut s = self.state.lock().unwrap();
        s.next_reaction = s.next_reaction.max(r.id.0);
        s.reactions.insert(r.id, r);
    }

    pub fn comment(&self, id: CommitCommentId) -> Option<CommitComment> {
        self.state.lock().unwrap().comments.get(&id).cloned()
    }

    pub fn reaction_count(&self) -> usize {
        self.state.lock().unwrap().reactions.len()
    }
}

impl CommitCommentStore for MemCommitComments {
    async fn insert<'a>(&'a self, row: &'a CommentRow) -> Result<CommitComment, StorageError> {
        let mut s = self.state.lock().unwrap();
        s.next_comment += 1;
        let c = CommitComment {
            id: CommitCommentId(s.next_comment),
            repo: row.repo,
            user: Some(row.user),
            commit_id: row.commit_id.clone(),
            body: row.body.clone(),
            path: row.path.clone(),
            position: row.position,
            line: row.line,
            created_at: row.created_at,
            updated_at: row.created_at,
            user_hidden: row.user_hidden,
        };
        s.comments.insert(c.id, c.clone());
        Ok(c)
    }

    async fn get(&self, repo: RepoId, id: CommitCommentId) -> Result<Option<CommitComment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.get(&id).filter(|c| c.repo == repo).cloned())
    }

    async fn list_for_repo(&self, repo: RepoId) -> Result<Vec<CommitComment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.values().filter(|c| c.repo == repo).cloned().collect())
    }

    async fn list_for_commit<'a>(&'a self, repo: RepoId, commit_id: &'a str) -> Result<Vec<CommitComment>, StorageError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .comments
            .values()
            .filter(|c| c.repo == repo && c.commit_id == commit_id)
            .cloned()
            .collect())
    }

    async fn update_body<'a>(
        &'a self,
        repo: RepoId,
        id: CommitCommentId,
        body: &'a str,
        now: i64,
    ) -> Result<Option<CommitComment>, StorageError> {
        let mut s = self.state.lock().unwrap();
        let Some(c) = s.comments.get_mut(&id).filter(|c| c.repo == repo) else { return Ok(None) };
        if c.body != body {
            c.body = body.to_owned();
            c.updated_at = now;
        }
        Ok(Some(c.clone()))
    }

    async fn delete(&self, repo: RepoId, id: CommitCommentId) -> Result<bool, StorageError> {
        let mut s = self.state.lock().unwrap();
        if s.comments.get(&id).is_none_or(|c| c.repo != repo) {
            return Ok(false);
        }
        s.comments.remove(&id);
        s.reactions.retain(|_, r| r.comment != id);
        Ok(true)
    }
}

impl CommitCommentReactionStore for MemCommitComments {
    async fn list(&self, comment: CommitCommentId) -> Result<Vec<CommitCommentReaction>, StorageError> {
        Ok(self.state.lock().unwrap().reactions.values().filter(|r| r.comment == comment).cloned().collect())
    }

    async fn get(&self, comment: CommitCommentId, id: ReactionId) -> Result<Option<CommitCommentReaction>, StorageError> {
        Ok(self.state.lock().unwrap().reactions.get(&id).filter(|r| r.comment == comment).cloned())
    }

    async fn react(
        &self,
        comment: CommitCommentId,
        user: UserId,
        emotion: Emotion,
        user_hidden: bool,
        now: i64,
    ) -> Result<(ReactStatus, CommitCommentReaction), StorageError> {
        let mut s = self.state.lock().unwrap();
        if let Some(r) = s.reactions.values().find(|r| r.comment == comment && r.user == user && r.emotion == emotion) {
            return Ok((ReactStatus::Exists, r.clone()));
        }
        s.next_reaction += 1;
        let r = CommitCommentReaction {
            id: ReactionId(s.next_reaction),
            comment,
            user,
            emotion,
            created_at: now,
            user_hidden,
        };
        s.reactions.insert(r.id, r.clone());
        Ok((ReactStatus::Created, r))
    }

    async fn unreact(&self, comment: CommitCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
        self.state
            .lock()
            .unwrap()
            .reactions
            .retain(|_, r| !(r.comment == comment && r.user == user && r.emotion == emotion));
        Ok(())
    }
}
