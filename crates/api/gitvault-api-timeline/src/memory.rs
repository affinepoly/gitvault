//! In-memory [`TimelineBackend`] for tests: the domain's in-memory adapters
//! around any `gitvault_api::Backend`.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_authz::RepoRole;
use gitvault_core::ids::RepoId;
use gitvault_issues::MemIssueStore;
use gitvault_timeline::comment::{CommentEdit, IssueComment, Minimized, NewComment};
use gitvault_timeline::error::TimelineError;
use gitvault_timeline::ids::{CommentId, IssueId, Timestamp, UserId};
use gitvault_timeline::memory::{MemComments, MemEvents, MemReactions};
use gitvault_timeline::ports::CommentStore;

use crate::{CommentDeletion, RepoSettings, TimelineBackend, UserView};

/// `MemComments` plus deletion (rows are hidden once deleted).
#[derive(Default)]
pub struct MemCommentStore {
    pub inner: MemComments,
    deleted: Mutex<HashSet<CommentId>>,
}

impl MemCommentStore {
    fn is_deleted(&self, id: CommentId) -> bool {
        self.deleted.lock().unwrap().contains(&id)
    }
}

impl CommentStore for MemCommentStore {
    fn insert<'a>(&'a self, c: &'a NewComment) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        self.inner.insert(c)
    }

    fn get(&self, id: CommentId) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + '_ {
        let deleted = self.is_deleted(id);
        async move {
            if deleted {
                return Err(TimelineError::NotFound);
            }
            self.inner.get(id).await
        }
    }

    async fn list_for_issue(&self, issue: IssueId) -> Result<Vec<IssueComment>, TimelineError> {
        let rows = self.inner.list_for_issue(issue).await?;
        Ok(rows.into_iter().filter(|c| !self.is_deleted(c.id)).collect())
    }

    fn update_body<'a>(
        &'a self,
        id: CommentId,
        body: &'a str,
        editor: Option<UserId>,
        now: Timestamp,
    ) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        self.inner.update_body(id, body, editor, now)
    }

    fn edits(&self, id: CommentId) -> impl Future<Output = Result<Vec<CommentEdit>, TimelineError>> + Send + '_ {
        self.inner.edits(id)
    }

    fn set_minimized(&self, id: CommentId, m: Minimized) -> impl Future<Output = Result<(), TimelineError>> + Send + '_ {
        self.inner.set_minimized(id, m)
    }
}

impl CommentDeletion for MemCommentStore {
    fn delete(&self, id: CommentId) -> impl Future<Output = Result<(), TimelineError>> + Send + '_ {
        self.deleted.lock().unwrap().insert(id);
        ready(Ok(()))
    }
}

/// The in-memory backend. `api` answers authentication, authorization and
/// repository lookups.
pub struct MemTimeline<A> {
    pub api: A,
    pub issues: MemIssueStore,
    pub comments: MemCommentStore,
    pub reactions: MemReactions,
    pub events: MemEvents,
    pub users: Mutex<HashMap<UserId, UserView>>,
    pub roles: Mutex<HashMap<(UserId, RepoId), RepoRole>>,
    pub settings: Mutex<HashMap<RepoId, RepoSettings>>,
    pub spammy: Mutex<HashSet<UserId>>,
    /// Microseconds since the epoch.
    pub now: AtomicI64,
}

impl<A> MemTimeline<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            issues: MemIssueStore::new(),
            comments: MemCommentStore::default(),
            reactions: MemReactions::default(),
            events: MemEvents::default(),
            users: Mutex::default(),
            roles: Mutex::default(),
            settings: Mutex::default(),
            spammy: Mutex::default(),
            now: AtomicI64::new(1_700_000_000_000_000),
        }
    }

    pub fn add_user(&self, u: UserView) {
        self.users.lock().unwrap().insert(UserId(u.id), u);
    }

    pub fn set_role(&self, user: u64, repo: RepoId, role: RepoRole) {
        self.roles.lock().unwrap().insert((UserId(user), repo), role);
    }

    pub fn set_settings(&self, repo: RepoId, s: RepoSettings) {
        self.settings.lock().unwrap().insert(repo, s);
    }

    pub fn mark_spammy(&self, user: u64) {
        self.spammy.lock().unwrap().insert(UserId(user));
    }

    /// Advances the clock by `secs`.
    pub fn advance(&self, secs: i64) {
        self.now.fetch_add(secs * 1_000_000, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> TimelineBackend for MemTimeline<A> {
    type Api = A;
    type Issues = MemIssueStore;
    type Comments = MemCommentStore;
    type Reactions = MemReactions;
    type Events = MemEvents;

    fn api(&self) -> &A {
        &self.api
    }
    fn issues(&self) -> &MemIssueStore {
        &self.issues
    }
    fn comments(&self) -> &MemCommentStore {
        &self.comments
    }
    fn reactions(&self) -> &MemReactions {
        &self.reactions
    }
    fn events(&self) -> &MemEvents {
        &self.events
    }
    fn now(&self) -> Timestamp {
        Timestamp(self.now.load(Ordering::SeqCst))
    }
    fn repo_settings(&self, repo: RepoId) -> RepoSettings {
        self.settings.lock().unwrap().get(&repo).copied().unwrap_or_default()
    }
    fn user(&self, id: UserId) -> Option<UserView> {
        self.users.lock().unwrap().get(&id).cloned()
    }
    fn role(&self, user: UserId, repo: RepoId) -> Option<RepoRole> {
        self.roles.lock().unwrap().get(&(user, repo)).copied()
    }
    fn is_spammy(&self, user: UserId) -> bool {
        self.spammy.lock().unwrap().contains(&user)
    }
}
