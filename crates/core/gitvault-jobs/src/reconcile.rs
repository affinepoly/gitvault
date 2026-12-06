//! The ref history reconciler (fundamental 01, decision 6).
//!
//! `UpdateRefService` moves the ref in git first, then commits the history
//! row and the outbox rows in one database transaction. When that commit
//! fails, the git write stands and the service calls
//! `ReconcileQueue::enqueue` with the command. The queue is durable
//! ([`ReconcileStore`]); the [`Reconciler`] works it off:
//!
//! 1. If `ref_history` already has the row (`before -> after`, recorded
//!    around the time of the failure), the commit did land (an ambiguous
//!    commit: the acknowledgement was lost). Nothing to do.
//! 2. Otherwise read the evidence from git, the source of truth for refs:
//!    - the ref's reflog contains `before -> after`: the write happened; its
//!      reflog time becomes the event time;
//!    - no reflog entry, but the ref's current value is `after`;
//!    - no reflog at all (bare repositories keep none unless configured, and
//!      a deleted ref loses its log) and the ref moved on: the queue entry is
//!      itself the proof, because the service only enqueues after a
//!      successful compare-and-swap.
//!
//!    A reflog that exists, lacks the entry, and a ref that is not at
//!    `after` contradict the queue entry: the item is dead for an operator.
//! 3. Write the missing history row and a `ref.updated` outbox event through
//!    the core `Transactional` port, the same single transaction as the write
//!    path, so consumers (webhooks, search) see the push too.
//!
//! # Legacy
//!
//! Legacy has no reconciler: gitauth commits refs and records pushes in one
//! request, and gaps were repaired by hand-run backfills. The closest job is
//! `RefPushBackfillJob` (`packages/repositories/app/jobs/ref_push_backfill_job.rb`),
//! which replays the `pushes` table into `ref_pushes` and, with
//! `compare_with_git`, treats git as the source of truth: it adds a "ghost"
//! record for every branch git has and the table lacks, and prunes rows for
//! branches git no longer has (lines 125-150). It retries on
//! `Orchestration::RETRYABLE_ERRORS` with `attempts: 8` (line 19) and runs
//! one at a time per repository (`locked_by`, line 25). This reconciler
//! keeps those rules (git wins; idempotent; one worker per item; capped
//! retries) but works per failed write, from a durable queue, instead of
//! replaying a whole repository. Legacy reads the reflog through
//! `Repository::ReflogDependency#reflog` (`packages/git/app/models/repository/reflog_dependency.rb`)
//! and parses `ref before after ...` lines in `LoggedPush.parse_reflog_line`
//! (`packages/git/app/models/logged_push.rb:64`).
//!
//! # Gaps
//!
//! `ReconcileQueue::enqueue` receives only the `UpdateRef`: the actor and
//! the `forced` flag of the lost outbox event are unknown, so the repaired
//! event has `actor: None` and `forced: None`.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::outbox::{OutboxPayload, UnixMillis};
use gitvault_core::ports::{OutboxEnvelope, PushRecord, RefStore, Transactional};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::RepoId;

use crate::clock::{plus, Clock};
use crate::metrics::{inc, ReconcileMetrics};
use crate::retry::{entropy, RetryPolicy};
use crate::shutdown::Shutdown;

/// How far before its enqueue time a history row still counts as the one
/// the failed commit wrote.
pub const MATCH_WINDOW: Duration = Duration::from_secs(600);

/// One queued repair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconcileItem {
    pub id: u64,
    pub cmd: UpdateRef,
    /// Failed attempts so far.
    pub attempts: u32,
    pub enqueued_at: UnixMillis,
}

/// The durable queue behind `ReconcileQueue`. Claims are leases: an item
/// claimed by one worker is invisible to others until `ttl` expires.
pub trait ReconcileStore {
    /// Up to `limit` due items (not done, not dead, `next_attempt_at <= now`,
    /// lease free), leased to `owner` until `now + ttl`, oldest first.
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        limit: usize,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<ReconcileItem>, StorageError>> + Send + 'a;

    /// Marks an item done with a short outcome label.
    fn complete<'a>(&'a self, id: u64, owner: &'a str, outcome: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Records a failed attempt and frees the lease until `next_attempt_at`.
    fn retry_later<'a>(
        &'a self,
        id: u64,
        owner: &'a str,
        attempts: u32,
        next_attempt_at: UnixMillis,
        error: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Gives up on an item; it stays in the table for an operator.
    fn dead<'a>(&'a self, id: u64, owner: &'a str, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// One reflog line: `old new ... <timestamp>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflogEntry {
    pub old: Oid,
    pub new: Oid,
    pub at: UnixMillis,
}

/// The ref's reflog, oldest first.
pub trait RefLog {
    /// `None` if the ref has no reflog.
    fn entries<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Vec<ReflogEntry>>, GitError>> + Send + 'a;
}

/// Read side of `ref_history`.
pub trait HistoryLookup {
    /// Whether a row `record.before -> record.after` for the ref exists,
    /// pushed at or after `since`.
    fn has_record<'a>(
        &'a self,
        record: &'a PushRecord,
        since: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

/// What proved the git write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Reflog,
    CurrentValue,
    /// No reflog; the queue entry (written only after a successful
    /// compare-and-swap) is the proof.
    QueueOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Repair {
    AlreadyRecorded,
    Recorded(Evidence),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairError {
    /// Git or the database is unavailable; try again later.
    Retryable(String),
    /// The evidence contradicts the queue entry; an operator decides.
    Unverifiable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconcilerConfig {
    pub owner: String,
    pub batch: usize,
    pub lease_ttl: Duration,
    pub retry: RetryPolicy,
    pub poll_interval: Duration,
}

impl ReconcilerConfig {
    pub fn new(owner: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            batch: 20,
            lease_ttl: Duration::from_secs(120),
            retry: RetryPolicy::default(),
            poll_interval: Duration::from_secs(2),
        }
    }
}

/// What one reconciler pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub repaired: Vec<(u64, Repair)>,
    pub retried: Vec<u64>,
    pub dead: Vec<u64>,
}

impl ReconcileReport {
    pub fn progressed(&self) -> bool {
        !self.repaired.is_empty() || !self.dead.is_empty()
    }
}

pub struct Reconciler<Q, R, L, Hs, T, C> {
    pub queue: Q,
    pub refs: R,
    pub reflog: L,
    pub history: Hs,
    pub tx: T,
    pub clock: C,
    pub config: ReconcilerConfig,
    pub metrics: Arc<ReconcileMetrics>,
}

fn zero_oid() -> Oid {
    Oid::new(&"0".repeat(40)).expect("the zero oid is valid")
}

impl<Q, R, L, Hs, T, C> Reconciler<Q, R, L, Hs, T, C>
where
    Q: ReconcileStore + Sync,
    R: RefStore + Sync,
    L: RefLog + Sync,
    Hs: HistoryLookup + Sync,
    T: Transactional + Sync,
    C: Clock,
{
    /// Repairs one item; see the module docs.
    pub async fn repair(&self, item: &ReconcileItem) -> Result<Repair, RepairError> {
        let cmd = &item.cmd;
        let record =
            PushRecord { repo: cmd.repo, ref_name: cmd.name.clone(), before: cmd.expected_old.clone(), after: cmd.new.clone() };
        let since = UnixMillis(item.enqueued_at.0.saturating_sub(MATCH_WINDOW.as_millis() as u64));
        let retry = |e: String| RepairError::Retryable(e);
        if self.history.has_record(&record, since).await.map_err(|e| retry(format!("history: {e:?}")))? {
            return Ok(Repair::AlreadyRecorded);
        }
        let current = self
            .refs
            .current(cmd.repo, &cmd.name)
            .await
            .map_err(|e| retry(format!("git: {e:?}")))?
            .unwrap_or_else(zero_oid);
        let log = self.reflog.entries(cmd.repo, &cmd.name).await.map_err(|e| retry(format!("reflog: {e:?}")))?;
        let (evidence, at) = match &log {
            Some(entries) => match entries.iter().rev().find(|e| e.old == cmd.expected_old && e.new == cmd.new) {
                Some(entry) => (Evidence::Reflog, entry.at),
                None if current == cmd.new => (Evidence::CurrentValue, item.enqueued_at),
                None => {
                    return Err(RepairError::Unverifiable(format!(
                        "reflog of {} has no {} -> {} entry and the ref is at {}",
                        cmd.name,
                        cmd.expected_old.as_str(),
                        cmd.new.as_str(),
                        current.as_str()
                    )))
                }
            },
            None if current == cmd.new => (Evidence::CurrentValue, item.enqueued_at),
            None => (Evidence::QueueOnly, item.enqueued_at),
        };
        let event = OutboxEnvelope {
            repo: cmd.repo,
            occurred_at: at,
            actor: None,
            payload: OutboxPayload::RefUpdated {
                ref_name: cmd.name.clone(),
                before: cmd.expected_old.clone(),
                after: cmd.new.clone(),
                forced: None,
            },
        };
        self.tx.commit_ref_update(&record, &[event]).await.map_err(|e| retry(format!("commit: {e:?}")))?;
        Ok(Repair::Recorded(evidence))
    }

    /// One pass over due items.
    pub async fn tick(&self, shutdown: &Shutdown) -> Result<ReconcileReport, StorageError> {
        inc(&self.metrics.ticks);
        let mut report = ReconcileReport::default();
        if shutdown.requested() {
            return Ok(report);
        }
        let cfg = &self.config;
        let storage = |e: StorageError| {
            inc(&self.metrics.storage_errors);
            e
        };
        let items = self.queue.claim(&cfg.owner, cfg.batch, cfg.lease_ttl, self.clock.now()).await.map_err(storage)?;
        for item in items {
            if shutdown.requested() {
                // Unstarted claims are simply left to expire.
                break;
            }
            match self.repair(&item).await {
                Ok(repair) => {
                    let outcome = match repair {
                        Repair::AlreadyRecorded => {
                            inc(&self.metrics.already_recorded);
                            "already_recorded"
                        }
                        Repair::Recorded(ev) => {
                            inc(&self.metrics.repaired);
                            inc(match ev {
                                Evidence::Reflog => &self.metrics.evidence_reflog,
                                Evidence::CurrentValue => &self.metrics.evidence_current_value,
                                Evidence::QueueOnly => &self.metrics.evidence_queue_only,
                            });
                            match ev {
                                Evidence::Reflog => "recorded_from_reflog",
                                Evidence::CurrentValue => "recorded_from_current_value",
                                Evidence::QueueOnly => "recorded_from_queue",
                            }
                        }
                    };
                    self.queue.complete(item.id, &cfg.owner, outcome).await.map_err(storage)?;
                    report.repaired.push((item.id, repair));
                }
                Err(RepairError::Retryable(msg)) => {
                    let attempts = item.attempts + 1;
                    if cfg.retry.exhausted(attempts) {
                        let reason = format!("gave up after {attempts} attempts: {msg}");
                        self.queue.dead(item.id, &cfg.owner, &reason).await.map_err(storage)?;
                        inc(&self.metrics.dead);
                        report.dead.push(item.id);
                    } else {
                        let next = plus(self.clock.now(), cfg.retry.delay(attempts, entropy(item.id, attempts)));
                        self.queue.retry_later(item.id, &cfg.owner, attempts, next, &msg).await.map_err(storage)?;
                        inc(&self.metrics.retried);
                        report.retried.push(item.id);
                    }
                }
                Err(RepairError::Unverifiable(msg)) => {
                    self.queue.dead(item.id, &cfg.owner, &msg).await.map_err(storage)?;
                    inc(&self.metrics.dead);
                    report.dead.push(item.id);
                }
            }
        }
        Ok(report)
    }

    /// Passes until one makes no progress (the `--once` mode).
    pub async fn drain(&self, shutdown: &Shutdown) -> Result<ReconcileReport, StorageError> {
        let mut total = ReconcileReport::default();
        for _ in 0..10_000 {
            let r = self.tick(shutdown).await?;
            let progressed = r.progressed();
            total.repaired.extend(r.repaired);
            total.retried.extend(r.retried);
            total.dead.extend(r.dead);
            if !progressed || shutdown.requested() {
                break;
            }
        }
        Ok(total)
    }

    /// Runs until `shutdown`. The item in progress always finishes.
    pub async fn run(&self, shutdown: Shutdown) {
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
