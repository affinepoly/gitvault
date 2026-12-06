//! In-memory implementations of this crate's ports, for tests and local runs.
//! One instance stands for one shared database: give the same `Arc` to
//! several workers to model several processes.

use std::collections::{BTreeMap, HashMap};
use std::future::{ready, Future};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::outbox::{EventId, UnixMillis};
use gitvault_core::ports::{OutboxEnvelope, PushRecord, ReconcileQueue, Transactional};
use gitvault_core::refs::{RefName, UpdateRef};
use gitvault_core::RepoId;

use crate::clock::{plus, Clock, SystemClock};
use crate::reconcile::{HistoryLookup, ReconcileItem, ReconcileStore, RefLog, ReflogEntry};
use crate::state::{AttemptStore, LeaseStore, PartitionKey, RetryState};

#[derive(Clone, Debug)]
struct Lease {
    owner: String,
    expires_at: UnixMillis,
}

/// Leases and attempt counts.
#[derive(Default)]
pub struct MemJobState {
    leases: Mutex<HashMap<PartitionKey, Lease>>,
    attempts: Mutex<HashMap<EventId, RetryState>>,
}

impl MemJobState {
    /// The current holder of a lease, if any (expired or not).
    pub fn holder(&self, key: &PartitionKey) -> Option<String> {
        self.leases.lock().unwrap().get(key).map(|l| l.owner.clone())
    }

    pub fn attempts(&self, id: EventId) -> Option<RetryState> {
        self.attempts.lock().unwrap().get(&id).cloned()
    }
}

impl LeaseStore for MemJobState {
    fn acquire<'a>(
        &'a self,
        keys: &'a [PartitionKey],
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<PartitionKey>, StorageError>> + Send + 'a {
        let mut leases = self.leases.lock().unwrap();
        let mut taken = Vec::new();
        for key in keys {
            let free = leases.get(key).is_none_or(|l| l.owner == owner || l.expires_at <= now);
            if free {
                leases.insert(key.clone(), Lease { owner: owner.to_owned(), expires_at: plus(now, ttl) });
                taken.push(key.clone());
            }
        }
        ready(Ok(taken))
    }

    fn renew<'a>(
        &'a self,
        key: &'a PartitionKey,
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let mut leases = self.leases.lock().unwrap();
        let ok = match leases.get_mut(key) {
            Some(l) if l.owner == owner => {
                l.expires_at = plus(now, ttl);
                true
            }
            _ => false,
        };
        ready(Ok(ok))
    }

    fn release<'a>(&'a self, key: &'a PartitionKey, owner: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut leases = self.leases.lock().unwrap();
        if leases.get(key).is_some_and(|l| l.owner == owner) {
            leases.remove(key);
        }
        ready(Ok(()))
    }
}

impl AttemptStore for MemJobState {
    fn get(&self, id: EventId) -> impl Future<Output = Result<Option<RetryState>, StorageError>> + Send + '_ {
        ready(Ok(self.attempts(id)))
    }

    fn record_failure<'a>(
        &'a self,
        id: EventId,
        _key: &'a PartitionKey,
        state: &'a RetryState,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.attempts.lock().unwrap().insert(id, state.clone());
        ready(Ok(()))
    }

    fn clear(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.attempts.lock().unwrap().remove(&id);
        ready(Ok(()))
    }
}

/// State of one queued repair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    Pending,
    Done(String),
    Dead(String),
}

#[derive(Clone, Debug)]
struct Row {
    item: ReconcileItem,
    status: ItemStatus,
    next_attempt_at: UnixMillis,
    lease: Option<Lease>,
    last_error: Option<String>,
}

/// The reconcile queue: core `ReconcileQueue` (write side, used by
/// `UpdateRefService`) and [`ReconcileStore`] (the reconciler's side).
pub struct MemReconcileQueue {
    rows: Mutex<BTreeMap<u64, Row>>,
    clock: Arc<dyn Clock>,
}

impl Default for MemReconcileQueue {
    fn default() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }
}

impl MemReconcileQueue {
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self { rows: Mutex::default(), clock }
    }

    pub fn status(&self, id: u64) -> Option<ItemStatus> {
        self.rows.lock().unwrap().get(&id).map(|r| r.status.clone())
    }

    pub fn last_error(&self, id: u64) -> Option<String> {
        self.rows.lock().unwrap().get(&id).and_then(|r| r.last_error.clone())
    }

    pub fn ids(&self) -> Vec<u64> {
        self.rows.lock().unwrap().keys().copied().collect()
    }

    fn with_owned_row<T>(&self, id: u64, owner: &str, f: impl FnOnce(&mut Row) -> T) -> Result<T, StorageError> {
        let mut rows = self.rows.lock().unwrap();
        match rows.get_mut(&id) {
            Some(row) if row.lease.as_ref().is_some_and(|l| l.owner == owner) => Ok(f(row)),
            _ => Err(StorageError::Conflict { table: "reconcile_queue" }),
        }
    }
}

impl ReconcileQueue for MemReconcileQueue {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        let now = self.clock.now();
        let mut rows = self.rows.lock().unwrap();
        let id = rows.keys().next_back().map_or(1, |k| k + 1);
        rows.insert(
            id,
            Row {
                item: ReconcileItem { id, cmd: cmd.clone(), attempts: 0, enqueued_at: now },
                status: ItemStatus::Pending,
                next_attempt_at: now,
                lease: None,
                last_error: None,
            },
        );
        ready(())
    }
}

impl ReconcileStore for MemReconcileQueue {
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        limit: usize,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<ReconcileItem>, StorageError>> + Send + 'a {
        let mut rows = self.rows.lock().unwrap();
        let mut out = Vec::new();
        for row in rows.values_mut() {
            if out.len() >= limit {
                break;
            }
            let lease_free = row.lease.as_ref().is_none_or(|l| l.expires_at <= now);
            if row.status == ItemStatus::Pending && row.next_attempt_at <= now && lease_free {
                row.lease = Some(Lease { owner: owner.to_owned(), expires_at: plus(now, ttl) });
                out.push(row.item.clone());
            }
        }
        ready(Ok(out))
    }

    fn complete<'a>(&'a self, id: u64, owner: &'a str, outcome: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        ready(self.with_owned_row(id, owner, |row| {
            row.status = ItemStatus::Done(outcome.to_owned());
            row.lease = None;
        }))
    }

    fn retry_later<'a>(
        &'a self,
        id: u64,
        owner: &'a str,
        attempts: u32,
        next_attempt_at: UnixMillis,
        error: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        ready(self.with_owned_row(id, owner, |row| {
            row.item.attempts = attempts;
            row.next_attempt_at = next_attempt_at;
            row.last_error = Some(error.to_owned());
            row.lease = None;
        }))
    }

    fn dead<'a>(&'a self, id: u64, owner: &'a str, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        ready(self.with_owned_row(id, owner, |row| {
            row.status = ItemStatus::Dead(reason.to_owned());
            row.lease = None;
        }))
    }
}

/// `ref_history` and the outbox: core `Transactional` plus [`HistoryLookup`].
#[derive(Default)]
pub struct MemHistory {
    rows: Mutex<Vec<(PushRecord, UnixMillis)>>,
    outbox: Mutex<Vec<OutboxEnvelope>>,
    fail_commits: Mutex<u32>,
    clock: Option<Arc<dyn Clock>>,
}

impl MemHistory {
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self { clock: Some(clock), ..Self::default() }
    }

    /// The next `n` commits fail with `Unavailable`.
    pub fn fail_commits(&self, n: u32) {
        *self.fail_commits.lock().unwrap() = n;
    }

    pub fn records(&self) -> Vec<PushRecord> {
        self.rows.lock().unwrap().iter().map(|(r, _)| r.clone()).collect()
    }

    pub fn outbox(&self) -> Vec<OutboxEnvelope> {
        self.outbox.lock().unwrap().clone()
    }

    fn now(&self) -> UnixMillis {
        self.clock.as_ref().map_or_else(UnixMillis::now, |c| c.now())
    }
}

impl Transactional for MemHistory {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEnvelope],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut fail = self.fail_commits.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return ready(Err(StorageError::Unavailable));
        }
        self.rows.lock().unwrap().push((record.clone(), self.now()));
        self.outbox.lock().unwrap().extend_from_slice(outbox);
        ready(Ok(()))
    }
}

impl HistoryLookup for MemHistory {
    fn has_record<'a>(
        &'a self,
        record: &'a PushRecord,
        since: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let found = self.rows.lock().unwrap().iter().any(|(r, at)| r == record && *at >= since);
        ready(Ok(found))
    }
}

/// Reflogs keyed by repository and ref. A ref without an entry has no reflog.
#[derive(Default)]
pub struct MemRefLog {
    logs: Mutex<HashMap<(RepoId, RefName), Vec<ReflogEntry>>>,
}

impl MemRefLog {
    pub fn push(&self, repo: RepoId, name: &RefName, entry: ReflogEntry) {
        self.logs.lock().unwrap().entry((repo, name.clone())).or_default().push(entry);
    }
}

impl RefLog for MemRefLog {
    fn entries<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Vec<ReflogEntry>>, GitError>> + Send + 'a {
        ready(Ok(self.logs.lock().unwrap().get(&(repo, name.clone())).cloned()))
    }
}
