//! In-memory [`NotifyBackend`] for tests: the domain's memory stores, a
//! table of summaries, subjects and JSON hashes, and a settable clock.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_notify::memory::{MemEntries, MemSubscriptions};
use gitvault_notify::thread::{Subject, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, UnixTime, UserId};

use crate::{NotifyBackend, NotifyLookups, SummaryInfo};

#[derive(Default)]
pub struct MemLookups {
    pub summaries: Mutex<HashMap<SummaryId, SummaryInfo>>,
    pub subjects: Mutex<HashMap<ThreadRef, Subject>>,
    pub repositories: Mutex<HashMap<RepoId, String>>,
    pub users: Mutex<HashMap<UserId, String>>,
}

impl NotifyLookups for MemLookups {
    fn summary(&self, id: SummaryId) -> Option<SummaryInfo> {
        self.summaries.lock().unwrap().get(&id).cloned()
    }
    fn subject(&self, thread: &ThreadRef) -> Option<Subject> {
        self.subjects.lock().unwrap().get(thread).cloned()
    }
    fn simple_repository(&self, repo: RepoId) -> Option<String> {
        self.repositories.lock().unwrap().get(&repo).cloned()
    }
    fn user(&self, user: UserId) -> Option<String> {
        self.users.lock().unwrap().get(&user).cloned()
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemNotify<A> {
    pub api: Arc<A>,
    pub subscriptions: MemSubscriptions,
    pub entries: MemEntries,
    pub lookups: MemLookups,
    pub clock: AtomicI64,
}

impl<A> MemNotify<A> {
    pub fn new(api: Arc<A>, now: i64) -> Self {
        Self {
            api,
            subscriptions: MemSubscriptions::default(),
            entries: MemEntries::default(),
            lookups: MemLookups::default(),
            clock: AtomicI64::new(now),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> NotifyBackend for MemNotify<A> {
    type Api = A;
    type Subscriptions = MemSubscriptions;
    type Entries = MemEntries;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn subscriptions(&self) -> &MemSubscriptions {
        &self.subscriptions
    }
    fn entries(&self) -> &MemEntries {
        &self.entries
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn now(&self) -> UnixTime {
        UnixTime(self.clock.load(Ordering::SeqCst))
    }
}
