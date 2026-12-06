//! The reconciler end to end, in memory: `UpdateRefService` moves the ref,
//! its database commit fails, the command lands in the durable queue, and the
//! reconciler writes the missing history row and outbox event.

use std::sync::Arc;
use std::time::Duration;

use gitvault_core::auth::Principal;
use gitvault_core::memory::{AllowAll, MemHooks, MemProtections, MemRefs, MemRulesets};
use gitvault_core::outbox::{OutboxPayload, UnixMillis};
use gitvault_core::ports::{PushRecord, ReconcileQueue};
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use gitvault_core::{RepoId, ServiceError, StorageError, UpdateRefService};
use gitvault_jobs::memory::{ItemStatus, MemHistory, MemRefLog, MemReconcileQueue};
use gitvault_jobs::metrics::ReconcileMetrics;
use gitvault_jobs::reconcile::{Evidence, Reconciler, ReconcilerConfig, ReflogEntry, Repair};
use gitvault_jobs::{ManualClock, RetryPolicy, Shared, Shutdown};

fn oid(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

struct Rig {
    clock: Arc<ManualClock>,
    refs: Shared<MemRefs>,
    history: Shared<MemHistory>,
    queue: Shared<MemReconcileQueue>,
    reflog: Shared<MemRefLog>,
    repo: RepoId,
    main: RefName,
}

type Rec = Reconciler<
    Shared<MemReconcileQueue>,
    Shared<MemRefs>,
    Shared<MemRefLog>,
    Shared<MemHistory>,
    Shared<MemHistory>,
    Arc<ManualClock>,
>;

impl Rig {
    fn new() -> Self {
        let clock = Arc::new(ManualClock::at(1_700_000_000_000));
        Rig {
            refs: Shared::new(MemRefs::default()),
            history: Shared::new(MemHistory::with_clock(clock.clone())),
            queue: Shared::new(MemReconcileQueue::with_clock(clock.clone())),
            reflog: Shared::new(MemRefLog::default()),
            repo: RepoId::new(42).unwrap(),
            main: RefName::new("refs/heads/main").unwrap(),
            clock,
        }
    }

    fn reconciler(&self, owner: &str) -> Rec {
        let mut config = ReconcilerConfig::new(owner);
        config.retry = RetryPolicy { base: Duration::from_secs(1), cap: Duration::from_secs(5), max_attempts: 3 };
        Reconciler {
            queue: self.queue.clone(),
            refs: self.refs.clone(),
            reflog: self.reflog.clone(),
            history: self.history.clone(),
            tx: self.history.clone(),
            clock: self.clock.clone(),
            config,
            metrics: Arc::new(ReconcileMetrics::default()),
        }
    }

    /// Runs the real write path with a failing database commit.
    async fn failed_update(&self, old: Oid, new: Oid) {
        self.refs.add_object(new.clone(), ObjectType::Commit);
        self.history.fail_commits(1);
        let (prot, hooks, rules) = (MemProtections::default(), MemHooks::default(), MemRulesets::default());
        let svc = UpdateRefService {
            refs: &*self.refs,
            tx: &*self.history,
            reconcile: &*self.queue,
            authz: &AllowAll,
            protections: &prot,
            hooks: &hooks,
            rulesets: &rules,
            status_checks: &gitvault_core::memory::FailClosedStatusChecks,
        };
        let cmd = UpdateRef::new(self.repo, self.main.clone(), old, new.clone()).unwrap();
        let err = svc.update_ref(&Principal::actor(5), cmd).await.unwrap_err();
        assert_eq!(err, ServiceError::Storage(StorageError::Unavailable));
        assert_eq!(self.refs.get(self.repo, &self.main), Some(new), "the git write stands");
    }

    fn record(&self, old: &Oid, new: &Oid) -> PushRecord {
        PushRecord { repo: self.repo, ref_name: self.main.clone(), before: old.clone(), after: new.clone() }
    }
}

#[tokio::test]
async fn a_failed_commit_is_repaired_from_the_reflog() {
    let rig = Rig::new();
    let (zero, a) = (oid('0'), oid('a'));
    rig.failed_update(zero.clone(), a.clone()).await;
    assert!(rig.history.records().is_empty());
    rig.reflog.push(rig.repo, &rig.main, ReflogEntry { old: zero.clone(), new: a.clone(), at: UnixMillis(1_699_999_999_000) });

    let rec = rig.reconciler("r1");
    let report = rec.drain(&Shutdown::new()).await.unwrap();
    assert_eq!(report.repaired, [(1, Repair::Recorded(Evidence::Reflog))]);
    assert_eq!(rig.history.records(), [rig.record(&zero, &a)]);
    let outbox = rig.history.outbox();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].occurred_at, UnixMillis(1_699_999_999_000), "event time comes from the reflog");
    assert!(matches!(&outbox[0].payload, OutboxPayload::RefUpdated { after, .. } if *after == a));
    assert_eq!(rig.queue.status(1), Some(ItemStatus::Done("recorded_from_reflog".into())));

    // Running again changes nothing.
    assert!(rec.drain(&Shutdown::new()).await.unwrap().repaired.is_empty());
    assert_eq!(rig.history.records().len(), 1);
}

#[tokio::test]
async fn without_a_reflog_the_current_value_or_the_queue_entry_is_the_evidence() {
    let rig = Rig::new();
    let (a, b, c) = (oid('a'), oid('b'), oid('c'));
    rig.refs.set(rig.repo, &rig.main, a.clone());
    rig.failed_update(a.clone(), b.clone()).await;
    let rec = rig.reconciler("r1");
    assert_eq!(rec.drain(&Shutdown::new()).await.unwrap().repaired, [(1, Repair::Recorded(Evidence::CurrentValue))]);

    // The ref moved on before the reconciler ran, and there is no reflog.
    rig.failed_update(b.clone(), c.clone()).await;
    rig.refs.set(rig.repo, &rig.main, oid('d'));
    assert_eq!(rec.drain(&Shutdown::new()).await.unwrap().repaired, [(2, Repair::Recorded(Evidence::QueueOnly))]);
    assert_eq!(rig.history.records(), [rig.record(&a, &b), rig.record(&b, &c)]);
    let m = rec.metrics.snapshot();
    assert_eq!((m.repaired, m.evidence_current_value, m.evidence_queue_only), (2, 1, 1));
}

#[tokio::test]
async fn an_ambiguous_commit_that_did_land_is_not_recorded_twice() {
    let rig = Rig::new();
    let (zero, a) = (oid('0'), oid('a'));
    // The commit landed but the caller saw an error: history has the row.
    use gitvault_core::ports::Transactional;
    rig.history.commit_ref_update(&rig.record(&zero, &a), &[]).await.unwrap();
    rig.queue.enqueue(&UpdateRef::new(rig.repo, rig.main.clone(), zero, a).unwrap()).await;
    let report = rig.reconciler("r1").drain(&Shutdown::new()).await.unwrap();
    assert_eq!(report.repaired, [(1, Repair::AlreadyRecorded)]);
    assert_eq!(rig.history.records().len(), 1);
}

#[tokio::test]
async fn contradicting_evidence_is_dead_for_an_operator() {
    let rig = Rig::new();
    let (a, b) = (oid('a'), oid('b'));
    rig.refs.set(rig.repo, &rig.main, a.clone());
    rig.failed_update(a.clone(), b.clone()).await;
    // Someone reset the ref; the reflog shows other moves only.
    rig.refs.set(rig.repo, &rig.main, oid('e'));
    rig.reflog.push(rig.repo, &rig.main, ReflogEntry { old: a.clone(), new: oid('e'), at: UnixMillis(1) });
    let report = rig.reconciler("r1").drain(&Shutdown::new()).await.unwrap();
    assert_eq!(report.dead, [1]);
    assert!(matches!(rig.queue.status(1), Some(ItemStatus::Dead(m)) if m.contains("has no")));
    assert!(rig.history.records().is_empty());
}

#[tokio::test]
async fn database_outages_retry_with_backoff_then_give_up() {
    let rig = Rig::new();
    let (zero, a) = (oid('0'), oid('a'));
    rig.failed_update(zero, a).await;
    let rec = rig.reconciler("r1");
    let sd = Shutdown::new();

    rig.history.fail_commits(1);
    assert_eq!(rec.tick(&sd).await.unwrap().retried, [1]);
    assert!(rec.tick(&sd).await.unwrap().retried.is_empty(), "backing off");
    rig.clock.advance(Duration::from_secs(6));
    assert_eq!(rec.tick(&sd).await.unwrap().repaired.len(), 1);

    rig.failed_update(oid('a'), oid('b')).await;
    rig.history.fail_commits(100);
    for _ in 0..2 {
        assert_eq!(rec.tick(&sd).await.unwrap().retried, [2]);
        rig.clock.advance(Duration::from_secs(6));
    }
    assert_eq!(rec.tick(&sd).await.unwrap().dead, [2]);
    assert!(matches!(rig.queue.status(2), Some(ItemStatus::Dead(m)) if m.starts_with("gave up after 3 attempts")));
}

#[tokio::test]
async fn a_claimed_item_is_invisible_to_a_second_reconciler_until_its_lease_expires() {
    let rig = Rig::new();
    rig.queue.enqueue(&UpdateRef::new(rig.repo, rig.main.clone(), oid('0'), oid('a')).unwrap()).await;
    use gitvault_jobs::reconcile::ReconcileStore;
    use gitvault_jobs::Clock;
    let claimed = rig.queue.claim("r1", 10, Duration::from_secs(60), rig.clock.now()).await.unwrap();
    assert_eq!(claimed.len(), 1);
    let r2 = rig.reconciler("r2");
    assert!(r2.drain(&Shutdown::new()).await.unwrap().repaired.is_empty());
    rig.clock.advance(Duration::from_secs(61));
    assert_eq!(r2.drain(&Shutdown::new()).await.unwrap().repaired.len(), 1);
    // The first claimant lost its lease: its late completion is refused.
    assert!(rig.queue.complete(1, "r1", "late").await.is_err());
}
