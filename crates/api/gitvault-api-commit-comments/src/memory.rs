//! In-memory [`CommitCommentsBackend`] for tests: the domain's memory store,
//! a table of commits, settable lookups and a settable clock.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_commit_comments::memory::MemCommitComments;
use gitvault_commit_comments::model::WriteFacts;
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::association::AuthorAssociation;
use gitvault_timeline::ids::UserId;

use crate::{CommentLookups, CommitCommentSettings, CommitCommentsBackend, CommitResolver, WriteKind};

/// Revisions (branch names, short or full oids) per repository.
#[derive(Default)]
pub struct MemCommits {
    pub revs: Mutex<HashMap<(RepoId, String), String>>,
}

impl MemCommits {
    pub fn insert(&self, repo: RepoId, rev: &str, oid: &str) {
        self.revs.lock().unwrap().insert((repo, rev.to_owned()), oid.to_owned());
    }
}

impl CommitResolver for MemCommits {
    async fn resolve<'a>(&'a self, repo: &'a RepoInfo, rev: &'a str) -> Result<Option<String>, StorageError> {
        Ok(self.revs.lock().unwrap().get(&(repo.id, rev.to_owned())).cloned())
    }
}

#[derive(Default)]
pub struct MemLookups {
    /// `user_hash` JSON text per user.
    pub users: Mutex<HashMap<UserId, String>>,
    /// `simple_user_hash` JSON text per user; falls back to `users`.
    pub simple_users: Mutex<HashMap<UserId, String>>,
    pub associations: Mutex<HashMap<UserId, AuthorAssociation>>,
    pub unverified: Mutex<HashSet<UserId>>,
    pub spammy: Mutex<HashSet<UserId>>,
    /// Returned by `write_facts` for every write.
    pub facts: Mutex<WriteFacts>,
}

impl CommentLookups for MemLookups {
    async fn user_hash(&self, user: Option<UserId>) -> Option<String> {
        user.and_then(|u| self.users.lock().unwrap().get(&u).cloned())
    }
    async fn simple_user_hash(&self, user: UserId) -> Option<String> {
        if let Some(s) = self.simple_users.lock().unwrap().get(&user) {
            return Some(s.clone());
        }
        self.users.lock().unwrap().get(&user).cloned()
    }
    async fn author_association<'a>(
        &'a self,
        _repo: &'a RepoInfo,
        author: Option<UserId>,
        _viewer: Option<UserId>,
    ) -> AuthorAssociation {
        author
            .and_then(|a| self.associations.lock().unwrap().get(&a).copied())
            .unwrap_or(AuthorAssociation::None)
    }
    async fn must_verify_email(&self, user: UserId) -> bool {
        self.unverified.lock().unwrap().contains(&user)
    }
    async fn is_spammy(&self, user: UserId) -> bool {
        self.spammy.lock().unwrap().contains(&user)
    }
    async fn write_facts<'a>(&'a self, _repo: &'a RepoInfo, _actor: UserId, _commit_id: &'a str, _kind: WriteKind) -> WriteFacts {
        self.facts.lock().unwrap().clone()
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemCommitCommentsBackend<A> {
    pub api: Arc<A>,
    pub comments: MemCommitComments,
    pub commits: MemCommits,
    pub lookups: MemLookups,
    pub settings: CommitCommentSettings,
    pub clock: AtomicI64,
}

impl<A> MemCommitCommentsBackend<A> {
    pub fn new(api: Arc<A>, now: i64) -> Self {
        Self {
            api,
            comments: MemCommitComments::default(),
            commits: MemCommits::default(),
            lookups: MemLookups::default(),
            settings: CommitCommentSettings::default(),
            clock: AtomicI64::new(now),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> CommitCommentsBackend for MemCommitCommentsBackend<A> {
    type Api = A;
    type Comments = MemCommitComments;
    type Commits = MemCommits;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn comments(&self) -> &MemCommitComments {
        &self.comments
    }
    fn commits(&self) -> &MemCommits {
        &self.commits
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn settings(&self) -> &CommitCommentSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
