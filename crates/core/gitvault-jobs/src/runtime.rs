//! The partitioned outbox worker (fundamental 08, decisions 2-4, 7, 11).
//!
//! One pass ([`OutboxWorker::tick`]):
//!
//! 1. Read a batch of unpublished rows (`OutboxSource::fetch_unpublished`)
//!    and group them by partition: the repository, or the row itself when it
//!    cannot be decoded.
//! 2. Skip partitions whose oldest row is backing off after a failure.
//! 3. Take leases on the rest ([`LeaseStore::acquire`]). Partitions leased by
//!    another worker are skipped.
//! 4. Read the batch again, now under the leases. A row another worker
//!    published before we got the lease is gone from this read, so it is not
//!    handled twice.
//! 5. Process each leased partition in its own task (at most `concurrency`
//!    at once), rows in id order. A retryable failure records an attempt with
//!    a backoff and stops that partition only; later rows of the same
//!    repository wait, other repositories go on. After `max_attempts`
//!    failures, or on a permanent failure, the row is dead-lettered and
//!    marked published so it no longer blocks its partition.
//! 6. Release the leases.
//!
//! The lease is renewed before each row after the first; a worker that lost
//! its lease stops the partition. Handlers must still be idempotent (core
//! `Idempotent`/`ProcessedLog`): a crash after a handler's effect and before
//! `mark_published` redelivers the row.
//!
//! A panicking handler is contained (fundamental 05, decision 8): it counts
//! as a retryable failure of the row it was handling.
//!
//! # Known limit
//!
//! `OutboxSource` only offers "the oldest N unpublished rows". When one
//! repository has more than `batch` rows stuck behind a failing head, the
//! batch is all that repository and others wait until the head is retried
//! to its cap and dead-lettered. The attempt cap bounds the stall; a source
//! method that skips blocked partitions removes it (see the crate report).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::outbox::{
    DeadLetters, EventId, HandlerError, Handlers, OutboxHandler, OutboxRecord, OutboxSource, Undecodable,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::clock::{plus, Clock};
use crate::metrics::{add, inc, Metrics};
use crate::retry::{entropy, RetryPolicy};
use crate::shutdown::Shutdown;
use crate::state::{AttemptStore, LeaseStore, PartitionKey, RetryState};

type Item = Result<OutboxRecord, Undecodable>;

/// The row a partition task is handling, for panic accounting.
type Current = Arc<Mutex<Option<EventId>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerConfig {
    /// Lease owner name; unique per worker process (host and pid).
    pub owner: String,
    /// Rows read per pass.
    pub batch: usize,
    /// Partitions processed at once.
    pub concurrency: usize,
    pub lease_ttl: Duration,
    pub retry: RetryPolicy,
    /// Sleep between passes that found nothing to do.
    pub poll_interval: Duration,
    /// How long shutdown waits for in-flight handlers before abandoning them
    /// (their rows stay unpublished and their leases expire).
    pub shutdown_grace: Duration,
}

impl WorkerConfig {
    pub fn new(owner: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            batch: 100,
            concurrency: 8,
            lease_ttl: Duration::from_secs(60),
            retry: RetryPolicy::default(),
            poll_interval: Duration::from_millis(500),
            shutdown_grace: Duration::from_secs(30),
        }
    }
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    /// Rows marked published (including those dead-lettered by a handler).
    pub published: Vec<EventId>,
    /// Rows with at least one dead letter.
    pub dead_lettered: Vec<EventId>,
    /// Rows that failed and will be retried.
    pub retried: Vec<EventId>,
    pub lease_conflicts: usize,
    pub backing_off: usize,
    pub leases_lost: usize,
}

impl TickReport {
    /// Whether the pass moved any row out of the outbox.
    pub fn progressed(&self) -> bool {
        !self.published.is_empty() || !self.dead_lettered.is_empty()
    }

    fn merge(&mut self, other: TickReport) {
        self.published.extend(other.published);
        self.dead_lettered.extend(other.dead_lettered);
        self.retried.extend(other.retried);
        self.lease_conflicts += other.lease_conflicts;
        self.backing_off += other.backing_off;
        self.leases_lost += other.leases_lost;
    }
}

pub struct OutboxWorker<S, H, D, J, C> {
    pub source: S,
    pub handlers: H,
    pub dead_letters: D,
    /// Leases and attempt counts.
    pub state: J,
    pub clock: C,
    pub config: WorkerConfig,
    pub metrics: Metrics,
}

fn key_of(item: &Item) -> PartitionKey {
    match item {
        Ok(r) => PartitionKey::repo(r.envelope.repo),
        Err(bad) => PartitionKey::event(bad.id),
    }
}

fn id_of(item: &Item) -> EventId {
    match item {
        Ok(r) => r.id,
        Err(bad) => bad.id,
    }
}

/// Groups rows by partition, keeping id order inside each partition.
fn group(items: Vec<Item>) -> Vec<(PartitionKey, Vec<Item>)> {
    let mut index: HashMap<PartitionKey, usize> = HashMap::new();
    let mut out: Vec<(PartitionKey, Vec<Item>)> = Vec::new();
    for item in items {
        let key = key_of(&item);
        match index.get(&key) {
            Some(&i) => out[i].1.push(item),
            None => {
                index.insert(key.clone(), out.len());
                out.push((key, vec![item]));
            }
        }
    }
    out
}

impl<S, H, D, J, C> OutboxWorker<S, H, D, J, C>
where
    S: OutboxSource + Send + Sync + 'static,
    H: Handlers + Send + Sync + 'static,
    D: DeadLetters + Send + Sync + 'static,
    J: LeaseStore + AttemptStore + Send + Sync + 'static,
    C: Clock + 'static,
{
    pub fn new(source: S, handlers: H, dead_letters: D, state: J, clock: C, config: WorkerConfig) -> Self {
        Self { source, handlers, dead_letters, state, clock, config, metrics: Metrics::default() }
    }

    fn storage(&self, e: StorageError) -> StorageError {
        inc(&self.metrics.storage_errors);
        e
    }

    /// One pass; see the module docs.
    pub async fn tick(self: &Arc<Self>, shutdown: &Shutdown) -> Result<TickReport, StorageError> {
        inc(&self.metrics.ticks);
        let mut report = TickReport::default();
        if shutdown.requested() {
            return Ok(report);
        }
        let now = self.clock.now();
        let first = self.source.fetch_unpublished(self.config.batch).await.map_err(|e| self.storage(e))?;
        let mut candidates = Vec::new();
        for (key, items) in group(first) {
            let head = id_of(&items[0]);
            match self.state.get(head).await.map_err(|e| self.storage(e))? {
                Some(st) if st.next_attempt_at > now => {
                    report.backing_off += 1;
                    inc(&self.metrics.backing_off);
                }
                _ => candidates.push(key),
            }
        }
        if candidates.is_empty() {
            return Ok(report);
        }
        let owner = &self.config.owner;
        let leased =
            self.state.acquire(&candidates, owner, self.config.lease_ttl, now).await.map_err(|e| self.storage(e))?;
        report.lease_conflicts = candidates.len() - leased.len();
        add(&self.metrics.lease_conflicts, report.lease_conflicts as u64);
        if leased.is_empty() {
            return Ok(report);
        }

        // Read again under the leases (step 4).
        let fresh = match self.source.fetch_unpublished(self.config.batch).await {
            Ok(rows) => rows,
            Err(e) => {
                for key in &leased {
                    let _ = self.state.release(key, owner).await;
                }
                return Err(self.storage(e));
            }
        };
        let mut groups: HashMap<PartitionKey, Vec<Item>> = group(fresh).into_iter().collect();

        let sem = Arc::new(Semaphore::new(self.config.concurrency.max(1)));
        let mut set = JoinSet::new();
        let mut running: HashMap<tokio::task::Id, (PartitionKey, Current)> = HashMap::new();
        for key in leased {
            let items = groups.remove(&key).unwrap_or_default();
            let permit = sem.clone().acquire_owned().await.expect("semaphore is never closed");
            let current = Arc::new(Mutex::new(None));
            let (w, sd, k, cur) = (self.clone(), shutdown.clone(), key.clone(), current.clone());
            let handle = set.spawn(async move {
                let _permit = permit;
                let result = w.process_partition(&k, items, &sd, &cur).await;
                let released = w.state.release(&k, &w.config.owner).await;
                (result, released)
            });
            running.insert(handle.id(), (key, current));
        }

        let mut first_err = None;
        let mut deadline: Option<tokio::time::Instant> = None;
        loop {
            if deadline.is_none() && shutdown.requested() {
                deadline = Some(tokio::time::Instant::now() + self.config.shutdown_grace);
            }
            let next = match deadline {
                None => tokio::select! {
                    r = set.join_next_with_id() => r,
                    _ = shutdown.wait() => continue,
                },
                Some(at) => match tokio::time::timeout_at(at, set.join_next_with_id()).await {
                    Ok(r) => r,
                    Err(_) => {
                        // Grace period over: abandon the rest. Their rows stay
                        // unpublished; their leases expire.
                        set.abort_all();
                        while set.join_next().await.is_some() {}
                        break;
                    }
                },
            };
            let Some(joined) = next else { break };
            match joined {
                Ok((id, (result, released))) => {
                    running.remove(&id);
                    match result {
                        Ok(r) => report.merge(r),
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    }
                    if let Err(e) = released {
                        first_err.get_or_insert(self.storage(e));
                    }
                }
                Err(err) => {
                    let Some((key, current)) = running.remove(&err.id()) else { continue };
                    if err.is_panic() {
                        let id = *current.lock().unwrap_or_else(|p| p.into_inner());
                        if let Some(id) = id {
                            match self.on_panic(&key, id).await {
                                Ok(r) => report.merge(r),
                                Err(e) => {
                                    first_err.get_or_insert(e);
                                }
                            }
                        }
                        let _ = self.state.release(&key, &self.config.owner).await;
                    }
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(report),
        }
    }

    async fn process_partition(
        &self,
        key: &PartitionKey,
        items: Vec<Item>,
        shutdown: &Shutdown,
        current: &Mutex<Option<EventId>>,
    ) -> Result<TickReport, StorageError> {
        let mut report = TickReport::default();
        let cfg = &self.config;
        for (i, item) in items.into_iter().enumerate() {
            if shutdown.requested() {
                break;
            }
            if i > 0 {
                let renewed = self
                    .state
                    .renew(key, &cfg.owner, cfg.lease_ttl, self.clock.now())
                    .await
                    .map_err(|e| self.storage(e))?;
                if !renewed {
                    report.leases_lost += 1;
                    inc(&self.metrics.leases_lost);
                    break;
                }
            }
            match item {
                Err(bad) => {
                    inc(&self.metrics.undecodable);
                    self.dead_letters.dead_letter(bad.id, &bad.error.to_string()).await.map_err(|e| self.storage(e))?;
                    self.source.mark_published(bad.id).await.map_err(|e| self.storage(e))?;
                    inc(&self.metrics.dead_lettered);
                    report.dead_lettered.push(bad.id);
                }
                Ok(record) => {
                    let prev = self.state.get(record.id).await.map_err(|e| self.storage(e))?;
                    if prev.as_ref().is_some_and(|p| p.next_attempt_at > self.clock.now()) {
                        report.backing_off += 1;
                        inc(&self.metrics.backing_off);
                        break;
                    }
                    *current.lock().unwrap_or_else(|p| p.into_inner()) = Some(record.id);
                    inc(&self.metrics.dispatched);
                    let failures = self.handlers.dispatch(&record).await;
                    *current.lock().unwrap_or_else(|p| p.into_inner()) = None;
                    if !self.settle(key, record.id, prev, &failures, &mut report).await? {
                        break;
                    }
                }
            }
        }
        Ok(report)
    }

    /// Applies the handlers' verdict on one row. Returns `false` when the
    /// partition must stop (the row will be retried).
    async fn settle(
        &self,
        key: &PartitionKey,
        id: EventId,
        prev: Option<RetryState>,
        failures: &[(&'static str, HandlerError)],
        report: &mut TickReport,
    ) -> Result<bool, StorageError> {
        let policy = &self.config.retry;
        let retryable: Vec<String> = failures
            .iter()
            .filter_map(|(name, e)| match e {
                HandlerError::Retryable(m) => Some(format!("{name}: {m}")),
                HandlerError::Permanent(_) => None,
            })
            .collect();
        let attempts = prev.as_ref().map_or(0, |p| p.attempts) + 1;
        if !retryable.is_empty() && !policy.exhausted(attempts) {
            let delay = policy.delay(attempts, entropy(id.0, attempts));
            let state =
                RetryState { attempts, next_attempt_at: plus(self.clock.now(), delay), last_error: retryable.join("; ") };
            self.state.record_failure(id, key, &state).await.map_err(|e| self.storage(e))?;
            report.retried.push(id);
            inc(&self.metrics.retried);
            return Ok(false);
        }
        for (name, e) in failures {
            let reason = match e {
                HandlerError::Retryable(m) => format!("{name}: gave up after {attempts} attempts: {m}"),
                HandlerError::Permanent(m) => format!("{name}: {m}"),
            };
            self.dead_letters.dead_letter(id, &reason).await.map_err(|e| self.storage(e))?;
        }
        if !failures.is_empty() {
            report.dead_lettered.push(id);
            inc(&self.metrics.dead_lettered);
        }
        self.source.mark_published(id).await.map_err(|e| self.storage(e))?;
        report.published.push(id);
        inc(&self.metrics.published);
        if prev.is_some() {
            self.state.clear(id).await.map_err(|e| self.storage(e))?;
        }
        Ok(true)
    }

    async fn on_panic(&self, key: &PartitionKey, id: EventId) -> Result<TickReport, StorageError> {
        let mut report = TickReport::default();
        let prev = self.state.get(id).await.map_err(|e| self.storage(e))?;
        let failures = [("runtime", HandlerError::Retryable("handler panicked".into()))];
        self.settle(key, id, prev, &failures, &mut report).await?;
        Ok(report)
    }

    /// Passes until one makes no progress (the `--once` mode). Rows that are
    /// backing off stay for a later run.
    pub async fn drain(self: &Arc<Self>, shutdown: &Shutdown) -> Result<TickReport, StorageError> {
        let mut total = TickReport::default();
        for _ in 0..10_000 {
            let r = self.tick(shutdown).await?;
            let progressed = r.progressed();
            total.merge(r);
            if !progressed || shutdown.requested() {
                break;
            }
        }
        Ok(total)
    }

    /// Runs until `shutdown` is triggered. Storage errors are counted and the
    /// pass is retried after `poll_interval`.
    pub async fn run(self: Arc<Self>, shutdown: Shutdown) {
        while !shutdown.requested() {
            let progressed = matches!(self.tick(&shutdown).await, Ok(r) if r.progressed());
            if !progressed {
                tokio::select! {
                    _ = tokio::time::sleep(self.config.poll_interval) => {}
                    _ = shutdown.wait() => {}
                }
            }
        }
    }
}

/// A handler that may be switched off by configuration. A disabled handler
/// accepts every row.
pub struct Toggle<H>(pub Option<H>);

impl<H: OutboxHandler + Sync> OutboxHandler for Toggle<H> {
    fn name(&self) -> &'static str {
        self.0.as_ref().map_or("disabled", |h| h.name())
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        match &self.0 {
            Some(h) => h.handle(record).await,
            None => Ok(()),
        }
    }
}
