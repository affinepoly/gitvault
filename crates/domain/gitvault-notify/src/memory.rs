//! In-memory adapters for tests. Thread-safe.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::delivery::{DeliverySettings, Handler};
use crate::ports::{Directory, EntryStore, Outgoing, ProcessedEvents, SettingsStore, SubscriptionStore};
use crate::reason::Reason;
use crate::recipients::{ResolvedTeam, ThreadParticipants};
use crate::subscription::{ListSubscriber, RepositorySubscription, ThreadSubscription};
use crate::thread::{self, ListFilter, Mark, NotificationEntry, SummaryId};
use crate::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};

#[derive(Default)]
pub struct MemSubscriptions {
    /// Insertion order per thread is storage order.
    threads: Mutex<BTreeMap<ThreadRef, Vec<ThreadSubscription>>>,
    repos: Mutex<BTreeMap<(RepoId, UserId), RepositorySubscription>>,
}

impl SubscriptionStore for MemSubscriptions {
    fn thread_subscriptions<'a>(
        &'a self,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Vec<ThreadSubscription>, StorageError>> + Send + 'a {
        let v = self.threads.lock().unwrap().get(thread).cloned().unwrap_or_default();
        async move { Ok(v) }
    }

    fn thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Option<ThreadSubscription>, StorageError>> + Send + 'a {
        let v = self.threads.lock().unwrap().get(thread).and_then(|v| v.iter().find(|s| s.user == user).cloned());
        async move { Ok(v) }
    }

    fn put_thread_subscription<'a>(&'a self, sub: ThreadSubscription) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut m = self.threads.lock().unwrap();
        let v = m.entry(sub.thread.clone()).or_default();
        match v.iter_mut().find(|s| s.user == sub.user) {
            Some(s) => *s = sub,
            None => v.push(sub),
        }
        async { Ok(()) }
    }

    fn delete_thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        if let Some(v) = self.threads.lock().unwrap().get_mut(thread) {
            v.retain(|s| s.user != user);
        }
        async { Ok(()) }
    }

    fn repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
    ) -> impl Future<Output = Result<RepositorySubscription, StorageError>> + Send + 'a {
        let v = self.repos.lock().unwrap().get(&(repo, user)).cloned().unwrap_or_default();
        async move { Ok(v) }
    }

    fn put_repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
        sub: RepositorySubscription,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut m = self.repos.lock().unwrap();
        if sub == RepositorySubscription::default() {
            m.remove(&(repo, user));
        } else {
            m.insert((repo, user), sub);
        }
        async { Ok(()) }
    }

    fn thread_type_watchers<'a>(
        &'a self,
        repo: RepoId,
        thread_type: &'a ThreadType,
    ) -> impl Future<Output = Result<Vec<UserId>, StorageError>> + Send + 'a {
        let v = self
            .repos
            .lock()
            .unwrap()
            .iter()
            .filter(|((r, _), s)| *r == repo && !s.muted && s.thread_types.contains(thread_type))
            .map(|((_, u), _)| *u)
            .collect();
        async move { Ok(v) }
    }

    fn list_subscribers<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<ListSubscriber>, StorageError>> + Send + 'a {
        let v = self
            .repos
            .lock()
            .unwrap()
            .iter()
            .filter(|((r, _), s)| *r == repo && (s.muted || s.subscribed))
            .map(|((_, u), s)| ListSubscriber { user: *u, ignored: s.muted })
            .collect();
        async move { Ok(v) }
    }
}

#[derive(Default)]
pub struct MemEntries {
    entries: Mutex<Vec<NotificationEntry>>,
}

impl MemEntries {
    pub fn all(&self) -> Vec<NotificationEntry> {
        self.entries.lock().unwrap().clone()
    }
}

impl EntryStore for MemEntries {
    fn entry<'a>(
        &'a self,
        user: UserId,
        summary: SummaryId,
    ) -> impl Future<Output = Result<Option<NotificationEntry>, StorageError>> + Send + 'a {
        let v = self.entries.lock().unwrap().iter().find(|e| e.user == user && e.summary == summary).cloned();
        async move { Ok(v) }
    }

    fn put_entry<'a>(&'a self, entry: NotificationEntry) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut v = self.entries.lock().unwrap();
        match v.iter_mut().find(|e| e.user == entry.user && e.summary == entry.summary) {
            Some(e) => *e = entry,
            None => v.push(entry),
        }
        async { Ok(()) }
    }

    fn list<'a>(
        &'a self,
        user: UserId,
        filter: &'a ListFilter,
    ) -> impl Future<Output = Result<Vec<NotificationEntry>, StorageError>> + Send + 'a {
        let v = self.entries.lock().unwrap();
        let out: Vec<NotificationEntry> = thread::list(&v, user, filter).into_iter().cloned().collect();
        async move { Ok(out) }
    }

    fn mark<'a>(
        &'a self,
        user: UserId,
        summaries: &'a [SummaryId],
        op: Mark,
        at: UnixTime,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        for e in self.entries.lock().unwrap().iter_mut() {
            if e.user == user && summaries.contains(&e.summary) {
                thread::apply_mark(e, op, at);
            }
        }
        async { Ok(()) }
    }

    fn mark_all_read<'a>(
        &'a self,
        user: UserId,
        before: UnixTime,
        repo: Option<RepoId>,
        now: UnixTime,
    ) -> impl Future<Output = Result<usize, StorageError>> + Send + 'a {
        let n = thread::mark_all_read(&mut self.entries.lock().unwrap(), user, before, repo, now);
        async move { Ok(n) }
    }
}

#[derive(Default)]
pub struct MemSettings {
    pub by_user: Mutex<HashMap<UserId, DeliverySettings>>,
}

impl SettingsStore for MemSettings {
    fn settings(&self, user: UserId) -> impl Future<Output = Result<DeliverySettings, StorageError>> + Send + '_ {
        let s = self.by_user.lock().unwrap().get(&user).cloned().unwrap_or_default();
        async move { Ok(s) }
    }
}

#[derive(Default)]
pub struct MemDirectory {
    pub users: Mutex<HashMap<String, UserId>>,
    /// Keyed by lowercase `(org, team)`.
    pub teams: Mutex<HashMap<(String, String), ResolvedTeam>>,
    pub participants: Mutex<BTreeMap<ThreadRef, ThreadParticipants>>,
    summaries: Mutex<BTreeMap<ThreadRef, SummaryId>>,
}

impl Directory for MemDirectory {
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send + 'a {
        let v = self.users.lock().unwrap().get(&login.to_ascii_lowercase()).copied();
        async move { Ok(v) }
    }

    fn team<'a>(
        &'a self,
        org: &'a str,
        team: &'a str,
        _thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Option<ResolvedTeam>, StorageError>> + Send + 'a {
        let key = (org.to_ascii_lowercase(), team.to_ascii_lowercase());
        let v = self.teams.lock().unwrap().get(&key).cloned();
        async move { Ok(v) }
    }

    fn participants<'a>(&'a self, thread: &'a ThreadRef) -> impl Future<Output = Result<ThreadParticipants, StorageError>> + Send + 'a {
        let v = self.participants.lock().unwrap().get(thread).cloned().unwrap_or_default();
        async move { Ok(v) }
    }

    fn summary_for<'a>(&'a self, thread: &'a ThreadRef) -> impl Future<Output = Result<SummaryId, StorageError>> + Send + 'a {
        let mut m = self.summaries.lock().unwrap();
        let next = SummaryId(m.len() as u64 + 1);
        let id = *m.entry(thread.clone()).or_insert(next);
        async move { Ok(id) }
    }
}

#[derive(Default)]
pub struct MemProcessed {
    ids: Mutex<BTreeSet<u64>>,
}

impl ProcessedEvents for MemProcessed {
    fn is_processed(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let seen = self.ids.lock().unwrap().contains(&id);
        async move { Ok(seen) }
    }
    fn mark(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.ids.lock().unwrap().insert(id);
        async move { Ok(()) }
    }
}

#[derive(Default)]
pub struct MemOutgoing {
    pub sent: Mutex<Vec<(Handler, UserId, SummaryId, Reason)>>,
}

impl Outgoing for MemOutgoing {
    fn send<'a>(
        &'a self,
        handler: Handler,
        user: UserId,
        summary: SummaryId,
        reason: Reason,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.sent.lock().unwrap().push((handler, user, summary, reason));
        async { Ok(()) }
    }
}
