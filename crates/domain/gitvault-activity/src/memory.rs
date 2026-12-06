//! In-memory adapters for tests and development.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::event::{Event, NewEvent};
use crate::filters::{FilterContext, Viewer};
use crate::json::Json;
use crate::ports::{
    ActivityDirectory, EventStore, FilterFacts, IssueFacts, PullFacts, PushCommits, RepoFacts, SourceKey, UserFacts,
};
use crate::timeline::TimelineKey;
use crate::{ActivityError, EventId, OrgId, RepoId, UserId, DEFAULT_INDEX_SIZE};

#[derive(Default)]
struct StoreInner {
    next_id: u64,
    events: BTreeMap<EventId, Event>,
    indexes: HashMap<TimelineKey, Vec<EventId>>,
    sources: HashMap<SourceKey, EventId>,
}

/// Events and indexes in memory. Set `unavailable` to make every call fail.
#[derive(Default)]
pub struct MemEventStore {
    inner: Mutex<StoreInner>,
    pub unavailable: AtomicBool,
}

impl MemEventStore {
    fn check(&self) -> Result<(), ActivityError> {
        if self.unavailable.load(Ordering::SeqCst) {
            Err(ActivityError::Unavailable("memory store marked unavailable".into()))
        } else {
            Ok(())
        }
    }

    /// Stores an event under fixed keys, for tests that build timelines by hand.
    pub fn put(&self, event: NewEvent, keys: &[TimelineKey]) -> EventId {
        let mut g = self.inner.lock().unwrap();
        Self::insert_locked(&mut g, event, keys)
    }

    fn insert_locked(g: &mut StoreInner, event: NewEvent, keys: &[TimelineKey]) -> EventId {
        g.next_id += 1;
        let id = EventId(g.next_id);
        g.events.insert(id, Event::from_new(id, event));
        for k in keys {
            let ix = g.indexes.entry(k.clone()).or_default();
            ix.insert(0, id);
            ix.truncate(DEFAULT_INDEX_SIZE);
        }
        id
    }

    /// Number of stored events.
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The stored event.
    pub fn event(&self, id: EventId) -> Option<Event> {
        self.inner.lock().unwrap().events.get(&id).cloned()
    }

    /// Every index key that holds `id`, as strings, sorted.
    pub fn keys_of(&self, id: EventId) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        let mut keys: Vec<String> =
            g.indexes.iter().filter(|(_, ids)| ids.contains(&id)).map(|(k, _)| k.to_string()).collect();
        keys.sort();
        keys
    }

    /// Forgets an event but leaves index entries (a stale index).
    pub fn delete_event(&self, id: EventId) {
        self.inner.lock().unwrap().events.remove(&id);
    }
}

impl EventStore for MemEventStore {
    fn insert<'a>(
        &'a self,
        source: SourceKey,
        event: NewEvent,
        keys: Vec<TimelineKey>,
    ) -> impl Future<Output = Result<EventId, ActivityError>> + Send + 'a {
        let r = self.check().map(|()| {
            let mut g = self.inner.lock().unwrap();
            if let Some(id) = g.sources.get(&source) {
                return *id;
            }
            let id = Self::insert_locked(&mut g, event, &keys);
            g.sources.insert(source, id);
            id
        });
        std::future::ready(r)
    }

    fn ids<'a>(&'a self, key: &'a TimelineKey) -> impl Future<Output = Result<Vec<EventId>, ActivityError>> + Send + 'a {
        let r = self.check().map(|()| self.inner.lock().unwrap().indexes.get(key).cloned().unwrap_or_default());
        std::future::ready(r)
    }

    fn get_all<'a>(&'a self, ids: &'a [EventId]) -> impl Future<Output = Result<Vec<Event>, ActivityError>> + Send + 'a {
        let r = self.check().map(|()| {
            let g = self.inner.lock().unwrap();
            ids.iter().filter_map(|id| g.events.get(id).cloned()).collect()
        });
        std::future::ready(r)
    }
}

/// Lookups from tables.
#[derive(Default)]
pub struct MemDirectory {
    pub repos: Mutex<HashMap<RepoId, RepoFacts>>,
    pub users: Mutex<HashMap<UserId, UserFacts>>,
    pub subscribers: Mutex<HashMap<RepoId, Vec<UserId>>>,
    /// Readers of private repositories.
    pub readers: Mutex<HashMap<RepoId, HashSet<UserId>>>,
    pub org_members: Mutex<HashMap<UserId, Vec<UserId>>>,
    pub pushes: Mutex<HashMap<(RepoId, String, String), PushCommits>>,
    pub issues: Mutex<HashMap<u64, IssueFacts>>,
    pub pulls: Mutex<HashMap<u64, PullFacts>>,
    pub comments: Mutex<HashMap<u64, Json>>,
}

impl MemDirectory {
    pub fn add_user(&self, id: u64, login: &str) {
        self.users
            .lock()
            .unwrap()
            .insert(UserId(id), UserFacts { id: UserId(id), login: login.into(), display_login: login.into() });
    }
}

impl ActivityDirectory for MemDirectory {
    fn repository(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoFacts>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.repos.lock().unwrap().get(&repo).cloned()))
    }
    fn user(&self, user: UserId) -> impl Future<Output = Result<Option<UserFacts>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.users.lock().unwrap().get(&user).cloned()))
    }
    fn subscribers(&self, repo: RepoId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.subscribers.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }
    fn readers(
        &self,
        repo: RepoId,
        candidates: Vec<UserId>,
    ) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        let readers = self.readers.lock().unwrap().get(&repo).cloned().unwrap_or_default();
        std::future::ready(Ok(candidates.into_iter().filter(|u| readers.contains(u)).collect()))
    }
    fn org_members(&self, org: UserId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.org_members.lock().unwrap().get(&org).cloned().unwrap_or_default()))
    }
    fn push_commits<'a>(
        &'a self,
        repo: RepoId,
        before: &'a str,
        after: &'a str,
    ) -> impl Future<Output = Result<PushCommits, ActivityError>> + Send + 'a {
        let key = (repo, before.to_owned(), after.to_owned());
        std::future::ready(Ok(self.pushes.lock().unwrap().get(&key).cloned().unwrap_or_default()))
    }
    fn issue(&self, issue_id: u64) -> impl Future<Output = Result<Option<IssueFacts>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.issues.lock().unwrap().get(&issue_id).cloned()))
    }
    fn pull_request(&self, issue_id: u64) -> impl Future<Output = Result<Option<PullFacts>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.pulls.lock().unwrap().get(&issue_id).cloned()))
    }
    fn comment(&self, comment_id: u64) -> impl Future<Output = Result<Option<Json>, ActivityError>> + Send + '_ {
        std::future::ready(Ok(self.comments.lock().unwrap().get(&comment_id).cloned()))
    }
}

/// Filter facts from sets. Repositories and actors exist unless listed as
/// deleted. Per-viewer sets are keyed by viewer id.
#[derive(Default)]
pub struct MemFacts {
    pub ignored: Mutex<HashMap<UserId, HashSet<UserId>>>,
    pub spammy: Mutex<HashSet<UserId>>,
    pub private_profiles: Mutex<HashSet<UserId>>,
    pub public_repos: Mutex<HashSet<RepoId>>,
    pub deleted_repos: Mutex<HashSet<RepoId>>,
    pub deleted_actors: Mutex<HashSet<UserId>>,
    pub oauth_blocked_orgs: Mutex<HashSet<OrgId>>,
    pub pat_restricted_orgs: Mutex<HashSet<OrgId>>,
    pub app_permissions: Mutex<HashMap<UserId, HashSet<String>>>,
    pub enterprise: AtomicBool,
}

impl FilterFacts for MemFacts {
    fn context<'a>(
        &'a self,
        viewer: &'a Viewer,
        events: &'a [Event],
    ) -> impl Future<Output = Result<FilterContext, ActivityError>> + Send + 'a {
        let deleted_repos = self.deleted_repos.lock().unwrap().clone();
        let deleted_actors = self.deleted_actors.lock().unwrap().clone();
        let ctx = FilterContext {
            ignored: viewer.id.and_then(|v| self.ignored.lock().unwrap().get(&v).cloned()).unwrap_or_default(),
            spammy: self.spammy.lock().unwrap().clone(),
            private_profiles: self.private_profiles.lock().unwrap().clone(),
            public_repos: self.public_repos.lock().unwrap().clone(),
            existing_repos: events
                .iter()
                .filter_map(|e| e.repo.as_ref().map(|r| r.id))
                .filter(|r| !deleted_repos.contains(r))
                .collect(),
            existing_actors: events.iter().map(|e| e.actor.id).filter(|a| !deleted_actors.contains(a)).collect(),
            oauth_blocked_orgs: self.oauth_blocked_orgs.lock().unwrap().clone(),
            pat_restricted_orgs: self.pat_restricted_orgs.lock().unwrap().clone(),
            app_permissions: viewer
                .id
                .and_then(|v| self.app_permissions.lock().unwrap().get(&v).cloned())
                .unwrap_or_default(),
            enterprise: self.enterprise.load(Ordering::SeqCst),
        };
        std::future::ready(Ok(ctx))
    }
}
