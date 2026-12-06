//! In-memory adapters for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{PullRequestId, UserId};
use gitvault_timeline::reaction::Emotion;

use crate::diff::Diff;
use crate::model::{Comment, Reaction, ReactionId, ReviewCommentId, ReviewId, ReviewThreadId, Thread};
use crate::ports::{CommentStore, DiffSource};

#[derive(Default)]
struct State {
    threads: Vec<Thread>,
    comments: Vec<Comment>,
    reactions: Vec<Reaction>,
    next_thread: u64,
    next_comment: u64,
    next_reaction: u64,
    next_review: u64,
}

/// Threads, comments and reactions in vectors; ids count from 1 (reviews
/// from `review_base + 1`, so they can follow reviews seeded elsewhere).
#[derive(Default)]
pub struct MemComments {
    state: Mutex<State>,
    pub review_base: u64,
}

impl MemComments {
    pub fn with_review_base(review_base: u64) -> Self {
        Self { review_base, ..Self::default() }
    }

    pub fn threads(&self) -> Vec<Thread> {
        self.state.lock().unwrap().threads.clone()
    }

    pub fn comments(&self) -> Vec<Comment> {
        self.state.lock().unwrap().comments.clone()
    }

    /// Inserts a thread as stored (seeding); keeps its id.
    pub fn put_thread(&self, t: Thread) {
        let mut s = self.state.lock().unwrap();
        s.next_thread = s.next_thread.max(t.id.0);
        s.threads.retain(|x| x.id != t.id);
        s.threads.push(t);
    }

    /// Inserts a comment as stored (seeding); keeps its id.
    pub fn put_comment(&self, c: Comment) {
        let mut s = self.state.lock().unwrap();
        s.next_comment = s.next_comment.max(c.id.0);
        s.comments.retain(|x| x.id != c.id);
        s.comments.push(c);
        s.comments.sort_by_key(|c| c.id);
    }

    /// Inserts a reaction as stored (seeding); keeps its id.
    pub fn put_reaction(&self, r: Reaction) {
        let mut s = self.state.lock().unwrap();
        s.next_reaction = s.next_reaction.max(r.id.0);
        s.reactions.push(r);
        s.reactions.sort_by_key(|r| r.id);
    }
}

impl CommentStore for MemComments {
    async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
        let mut s = self.state.lock().unwrap();
        s.next_review += 1;
        Ok(ReviewId(self.review_base + s.next_review))
    }

    async fn create(&self, thread: Option<Thread>, mut comment: Comment) -> Result<(Thread, Comment), StorageError> {
        let mut s = self.state.lock().unwrap();
        let thread = match thread {
            Some(mut t) => {
                s.next_thread += 1;
                t.id = ReviewThreadId(s.next_thread);
                s.threads.push(t.clone());
                t
            }
            None => s
                .threads
                .iter()
                .find(|t| t.id == comment.thread)
                .cloned()
                .ok_or_else(|| StorageError::Other("no such thread".into()))?,
        };
        s.next_comment += 1;
        comment.id = ReviewCommentId(s.next_comment);
        comment.thread = thread.id;
        s.comments.push(comment.clone());
        Ok((thread, comment))
    }

    async fn thread(&self, id: ReviewThreadId) -> Result<Option<Thread>, StorageError> {
        Ok(self.state.lock().unwrap().threads.iter().find(|t| t.id == id).cloned())
    }

    async fn comment(&self, repo: RepoId, id: ReviewCommentId) -> Result<Option<Comment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.iter().find(|c| c.id == id && c.repo == repo).cloned())
    }

    async fn repo_comments(&self, repo: RepoId) -> Result<Vec<Comment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.iter().filter(|c| c.repo == repo).cloned().collect())
    }

    async fn pull_comments(&self, pull: PullRequestId) -> Result<Vec<Comment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.iter().filter(|c| c.pull == pull).cloned().collect())
    }

    async fn thread_comments(&self, thread: ReviewThreadId) -> Result<Vec<Comment>, StorageError> {
        Ok(self.state.lock().unwrap().comments.iter().filter(|c| c.thread == thread).cloned().collect())
    }

    async fn update_comment(&self, comment: Comment) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        match s.comments.iter_mut().find(|c| c.id == comment.id) {
            Some(c) => {
                *c = comment;
                Ok(())
            }
            None => Err(StorageError::Other("no such comment".into())),
        }
    }

    async fn delete_comment(&self, id: ReviewCommentId) -> Result<bool, StorageError> {
        let mut s = self.state.lock().unwrap();
        let Some(idx) = s.comments.iter().position(|c| c.id == id) else { return Ok(false) };
        let gone = s.comments.remove(idx);
        // reparent_replies: the oldest reply becomes the parent of the rest.
        if !gone.is_reply() {
            let new_parent = s
                .comments
                .iter()
                .filter(|c| c.pull == gone.pull && c.reply_to == Some(id))
                .min_by_key(|c| (c.created_at, c.id))
                .map(|c| c.id);
            if let Some(np) = new_parent {
                for c in s.comments.iter_mut().filter(|c| c.pull == gone.pull && c.reply_to == Some(id)) {
                    c.reply_to = if c.id == np { None } else { Some(np) };
                }
            }
        }
        if !s.comments.iter().any(|c| c.thread == gone.thread) {
            s.threads.retain(|t| t.id != gone.thread);
        }
        s.reactions.retain(|r| r.comment != id);
        Ok(true)
    }

    async fn reactions(&self, comment: ReviewCommentId) -> Result<Vec<Reaction>, StorageError> {
        Ok(self.state.lock().unwrap().reactions.iter().filter(|r| r.comment == comment).cloned().collect())
    }

    async fn react(&self, mut reaction: Reaction) -> Result<(Reaction, bool), StorageError> {
        let mut s = self.state.lock().unwrap();
        if let Some(r) = s
            .reactions
            .iter()
            .find(|r| r.comment == reaction.comment && r.user == reaction.user && r.emotion == reaction.emotion)
        {
            return Ok((r.clone(), false));
        }
        s.next_reaction += 1;
        reaction.id = ReactionId(s.next_reaction);
        s.reactions.push(reaction.clone());
        Ok((reaction, true))
    }

    async fn unreact(&self, comment: ReviewCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
        self.state
            .lock()
            .unwrap()
            .reactions
            .retain(|r| !(r.comment == comment && r.user == user && r.emotion == emotion));
        Ok(())
    }

    async fn reaction(&self, comment: ReviewCommentId, id: ReactionId) -> Result<Option<Reaction>, StorageError> {
        Ok(self.state.lock().unwrap().reactions.iter().find(|r| r.comment == comment && r.id == id).cloned())
    }
}

/// Scripted git reads: merge bases, commit lists and diffs keyed by
/// `(repo, base, head)`.
#[derive(Default)]
pub struct MemDiffs {
    pub merge_bases: Mutex<HashMap<(RepoId, Oid, Oid), Oid>>,
    pub commits: Mutex<HashMap<(RepoId, Oid, Oid), Vec<Oid>>>,
    pub diffs: Mutex<HashMap<(RepoId, Oid, Oid), Diff>>,
}

impl MemDiffs {
    pub fn set_merge_base(&self, repo: RepoId, base: &Oid, head: &Oid, mb: Oid) {
        self.merge_bases.lock().unwrap().insert((repo, base.clone(), head.clone()), mb);
    }

    pub fn set_commits(&self, repo: RepoId, base: &Oid, head: &Oid, commits: Vec<Oid>) {
        self.commits.lock().unwrap().insert((repo, base.clone(), head.clone()), commits);
    }

    pub fn set_diff(&self, repo: RepoId, diff: Diff) {
        self.diffs.lock().unwrap().insert((repo, diff.base.clone(), diff.head.clone()), diff);
    }
}

impl DiffSource for MemDiffs {
    async fn merge_base(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Option<Oid>, GitError> {
        Ok(self.merge_bases.lock().unwrap().get(&(repo, base.clone(), head.clone())).cloned())
    }

    async fn commits(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Vec<Oid>, GitError> {
        Ok(self.commits.lock().unwrap().get(&(repo, base.clone(), head.clone())).cloned().unwrap_or_default())
    }

    async fn diff(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Diff, GitError> {
        Ok(self.diffs.lock().unwrap().get(&(repo, base.clone(), head.clone())).cloned().unwrap_or(Diff {
            base: base.clone(),
            head: head.clone(),
            entries: Vec::new(),
        }))
    }
}
