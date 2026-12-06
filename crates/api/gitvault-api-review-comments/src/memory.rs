//! In-memory [`ReviewCommentsBackend`] for tests: the domain's memory
//! stores, `gitvault_pulls`' memory pull store, a lookup table and a
//! settable clock.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_core::ids::RepoId;
use gitvault_issues::ids::{PullRequestId, UserId};
use gitvault_pulls::memory::MemPullStore;
use gitvault_pulls::model::PullRequest;
use gitvault_review_comments::memory::{MemComments, MemDiffs};

use crate::{ReviewCommentLookups, ReviewCommentsBackend};

#[derive(Default)]
pub struct MemLookups {
    pub users: Mutex<HashMap<UserId, serde_json::Value>>,
    /// `(repo, author)` to badge; `NONE` when absent.
    pub associations: Mutex<HashMap<(RepoId, UserId), String>>,
    pub locked: Mutex<HashSet<PullRequestId>>,
    pub blocked: Mutex<HashSet<(PullRequestId, UserId)>>,
}

impl ReviewCommentLookups for MemLookups {
    fn user(&self, id: UserId) -> Option<serde_json::Value> {
        self.users.lock().unwrap().get(&id).cloned()
    }
    fn author_association(&self, repo: RepoId, author: UserId, _viewer: Option<UserId>) -> String {
        self.associations.lock().unwrap().get(&(repo, author)).cloned().unwrap_or_else(|| "NONE".into())
    }
    fn conversation_locked(&self, pull: &PullRequest) -> bool {
        self.locked.lock().unwrap().contains(&pull.id)
    }
    fn blocked(&self, pull: &PullRequest, user: UserId) -> bool {
        self.blocked.lock().unwrap().contains(&(pull.id, user))
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemReviewComments<A> {
    pub api: Arc<A>,
    pub pulls: MemPullStore,
    pub comments: MemComments,
    pub diffs: MemDiffs,
    pub lookups: MemLookups,
    pub clock: AtomicI64,
}

impl<A> MemReviewComments<A> {
    pub fn new(api: Arc<A>, now: i64) -> Self {
        Self {
            api,
            pulls: MemPullStore::default(),
            comments: MemComments::with_review_base(1000),
            diffs: MemDiffs::default(),
            lookups: MemLookups::default(),
            clock: AtomicI64::new(now),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> ReviewCommentsBackend for MemReviewComments<A> {
    type Api = A;
    type Pulls = MemPullStore;
    type Comments = MemComments;
    type Diffs = MemDiffs;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn pulls(&self) -> &MemPullStore {
        &self.pulls
    }
    fn comments(&self) -> &MemComments {
        &self.comments
    }
    fn diffs(&self) -> &MemDiffs {
        &self.diffs
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
