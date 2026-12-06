//! In-memory end-to-end tests of the partitioned outbox worker.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitvault_core::memory::{MemDeadLetters, MemOutbox};
use gitvault_core::outbox::{EventId, HandlerError, OutboxEnvelope, OutboxHandler, OutboxPayload, OutboxRecord, UnixMillis};
use gitvault_core::refs::{Oid, RefName};
use gitvault_core::RepoId;
use gitvault_jobs::memory::MemJobState;
use gitvault_jobs::{ManualClock, OutboxWorker, PartitionKey, RetryPolicy, Shared, Shutdown, WorkerConfig};
use tokio::sync::Notify;

fn env(repo: u64, n: u64) -> OutboxEnvelope {
    OutboxEnvelope {
        repo: RepoId::new(repo).unwrap(),
        occurred_at: UnixMillis(1_700_000_000_000),
        actor: Some(7),
        payload: OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/main").unwrap(),
            before: Oid::new(&"0".repeat(40)).unwrap(),
            after: Oid::new(&format!("{n:040x}")).unwrap(),
            forced: None,
        },
    }
}

/// What a scripted handler does for an event.
#[derive(Clone)]
enum Script {
    FailTimes(u32),
    AlwaysRetryable,
    Permanent,
    Panic,
    /// Signals `started`, then waits for `gate`.
    Block,
}

#[derive(Default)]
struct Recorder {
    scripts: Mutex<HashMap<EventId, Script>>,
    calls: Mutex<Vec<EventId>>,
    effects: Mutex<Vec<EventId>>,
    in_flight: Mutex<HashSet<EventId>>,
    overlap: AtomicBool,
    delay: Option<Duration>,
    started: Notify,
    gate: Notify,
}

impl Recorder {
    fn script(&self, id: EventId, s: Script) {
        self.scripts.lock().unwrap().insert(id, s);
    }
    fn effects(&self) -> Vec<EventId> {
        self.effects.lock().unwrap().clone()
    }
    fn calls(&self, id: EventId) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| **c == id).count()
    }
}

impl OutboxHandler for Recorder {
    fn name(&self) -> &'static str {
        "recorder"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        let id = record.id;
        if !self.in_flight.lock().unwrap().insert(id) {
            self.overlap.store(true, Ordering::SeqCst);
        }
        self.calls.lock().unwrap().push(id);
        if let Some(d) = self.delay {
            tokio::time::sleep(d).await;
        }
        let script = self.scripts.lock().unwrap().get(&id).cloned();
        let result = match script {
            Some(Script::FailTimes(n)) if n > 0 => {
                self.scripts.lock().unwrap().insert(id, Script::FailTimes(n - 1));
                Err(HandlerError::Retryable("db blip".into()))
            }
            Some(Script::AlwaysRetryable) => Err(HandlerError::Retryable("still down".into())),
            Some(Script::Permanent) => Err(HandlerError::Permanent("bad hook".into())),
            Some(Script::Panic) => {
                self.scripts.lock().unwrap().remove(&id);
                self.in_flight.lock().unwrap().remove(&id);
                panic!("handler bug");
            }
            Some(Script::Block) => {
                self.started.notify_one();
                self.gate.notified().await;
                Ok(())
            }
            _ => Ok(()),
        };
        if result.is_ok() {
            self.effects.lock().unwrap().push(id);
        }
        self.in_flight.lock().unwrap().remove(&id);
        result
    }
}

type Worker = OutboxWorker<
    Shared<MemOutbox>,
    (Shared<Recorder>,),
    Shared<MemDeadLetters>,
    Arc<MemJobState>,
    Arc<ManualClock>,
>;

struct Rig {
    outbox: Shared<MemOutbox>,
    handler: Shared<Recorder>,
    letters: Shared<MemDeadLetters>,
    state: Arc<MemJobState>,
    clock: Arc<ManualClock>,
}

impl Rig {
    fn new(handler: Recorder) -> Self {
        Rig {
            outbox: Shared::new(MemOutbox::default()),
            handler: Shared::new(handler),
            letters: Shared::new(MemDeadLetters::default()),
            state: Arc::new(MemJobState::default()),
            clock: Arc::new(ManualClock::at(1_000_000)),
        }
    }

    fn worker(&self, owner: &str, tweak: impl FnOnce(&mut WorkerConfig)) -> Arc<Worker> {
        let mut config = WorkerConfig::new(owner);
        config.retry = RetryPolicy { base: Duration::from_secs(1), cap: Duration::from_secs(10), max_attempts: 3 };
        config.poll_interval = Duration::from_millis(5);
        tweak(&mut config);
        Arc::new(OutboxWorker::new(
            self.outbox.clone(),
            (self.handler.clone(),),
            self.letters.clone(),
            self.state.clone(),
            self.clock.clone(),
            config,
        ))
    }
}

#[tokio::test]
async fn retryable_failure_is_redelivered_after_backoff_in_order() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    let b = rig.outbox.append(env(1, 2));
    rig.handler.script(a, Script::FailTimes(1));
    let w = rig.worker("w1", |_| {});
    let sd = Shutdown::new();

    let r = w.tick(&sd).await.unwrap();
    assert_eq!(r.retried, [a]);
    assert!(r.published.is_empty(), "b must wait behind a in the same repository");
    assert_eq!(rig.state.attempts(a).unwrap().attempts, 1);

    // Still backing off: the partition is skipped.
    let r = w.tick(&sd).await.unwrap();
    assert_eq!(r.backing_off, 1);
    assert_eq!(rig.handler.calls(a), 1);

    rig.clock.advance(Duration::from_secs(11));
    let r = w.tick(&sd).await.unwrap();
    assert_eq!(r.published, [a, b]);
    assert_eq!(rig.handler.effects(), [a, b]);
    assert!(rig.outbox.unpublished().is_empty());
    assert_eq!(rig.state.attempts(a), None, "attempts are cleared once published");
    let m = w.metrics.snapshot();
    assert_eq!((m.retried, m.published, m.dispatched), (1, 2, 3));
}

#[tokio::test]
async fn dead_letters_after_max_attempts_and_unblocks_the_partition() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    let b = rig.outbox.append(env(1, 2));
    rig.handler.script(a, Script::AlwaysRetryable);
    let w = rig.worker("w1", |_| {});
    let sd = Shutdown::new();

    for attempt in 1..=2 {
        let r = w.tick(&sd).await.unwrap();
        assert_eq!(r.retried, [a], "attempt {attempt}");
        rig.clock.advance(Duration::from_secs(11));
    }
    let r = w.tick(&sd).await.unwrap();
    assert_eq!(r.dead_lettered, [a]);
    assert_eq!(r.published, [a, b]);
    assert_eq!(rig.handler.calls(a), 3);
    assert_eq!(rig.letters.letters(), [(a, "recorder: gave up after 3 attempts: still down".to_string())]);
    assert!(rig.outbox.unpublished().is_empty());
    assert_eq!(rig.state.attempts(a), None);
}

#[tokio::test]
async fn permanent_failures_and_undecodable_rows_dead_letter_at_once() {
    let rig = Rig::new(Recorder::default());
    let bad = rig.outbox.append_raw(r#"{"v":9}"#);
    let a = rig.outbox.append(env(1, 1));
    rig.handler.script(a, Script::Permanent);
    let w = rig.worker("w1", |_| {});
    let r = w.tick(&Shutdown::new()).await.unwrap();
    let mut dead = r.dead_lettered.clone();
    dead.sort();
    assert_eq!(dead, [bad, a]);
    assert_eq!(rig.handler.calls(a), 1);
    assert!(rig.outbox.unpublished().is_empty());
    assert_eq!(w.metrics.snapshot().undecodable, 1);
}

#[tokio::test]
async fn a_stuck_repository_does_not_stall_others() {
    let rig = Rig::new(Recorder::default());
    let stuck = rig.outbox.append(env(1, 1));
    let behind = rig.outbox.append(env(1, 2));
    let others: Vec<_> = (0..4).map(|n| rig.outbox.append(env(2 + n % 2, 10 + n))).collect();
    rig.handler.script(stuck, Script::AlwaysRetryable);
    let w = rig.worker("w1", |c| c.retry.max_attempts = 100);

    let r = w.tick(&Shutdown::new()).await.unwrap();
    let mut published = r.published.clone();
    published.sort();
    assert_eq!(published, others);
    assert_eq!(r.retried, [stuck]);
    assert_eq!(rig.outbox.unpublished(), [stuck, behind]);
    assert_eq!(rig.handler.calls(behind), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_workers_never_handle_the_same_row() {
    let rig = Rig::new(Recorder { delay: Some(Duration::from_millis(2)), ..Recorder::default() });
    let ids: Vec<_> = (0..60).map(|n| rig.outbox.append(env(1 + n % 6, n))).collect();
    let w1 = rig.worker("w1", |c| c.batch = 20);
    let w2 = rig.worker("w2", |c| c.batch = 20);
    let sd = Shutdown::new();

    let run = |w: Arc<Worker>, sd: Shutdown, outbox: Shared<MemOutbox>| async move {
        let mut conflicts = 0;
        for _ in 0..1000 {
            if outbox.unpublished().is_empty() {
                break;
            }
            conflicts += w.tick(&sd).await.unwrap().lease_conflicts;
        }
        conflicts
    };
    let (c1, c2) = tokio::join!(
        tokio::spawn(run(w1.clone(), sd.clone(), rig.outbox.clone())),
        tokio::spawn(run(w2.clone(), sd.clone(), rig.outbox.clone())),
    );
    let (c1, c2) = (c1.unwrap(), c2.unwrap());

    assert!(rig.outbox.unpublished().is_empty());
    assert!(!rig.handler.overlap.load(Ordering::SeqCst), "a row was handled by two workers at once");
    for id in &ids {
        assert_eq!(rig.handler.calls(*id), 1, "row {id:?} handled more than once");
    }
    // Per-repository order holds across workers.
    let effects = rig.handler.effects();
    for repo in 0..6u64 {
        let seen: Vec<_> = effects.iter().filter(|e| (e.0 - 1) % 6 == repo).collect();
        assert!(seen.windows(2).all(|w| w[0] < w[1]), "repo {repo} out of order: {seen:?}");
    }
    let (m1, m2) = (w1.metrics.snapshot(), w2.metrics.snapshot());
    assert_eq!(m1.published + m2.published, 60);
    assert_eq!(m1.lease_conflicts + m2.lease_conflicts, (c1 + c2) as u64);
}

#[tokio::test]
async fn a_live_lease_blocks_another_worker_and_an_expired_one_does_not() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    use gitvault_jobs::LeaseStore;
    let key = PartitionKey::repo(RepoId::new(1).unwrap());
    let taken = rig.state.acquire(std::slice::from_ref(&key), "crashed", Duration::from_secs(30), rig.clock_now()).await.unwrap();
    assert_eq!(taken, std::slice::from_ref(&key));

    let w = rig.worker("w1", |_| {});
    let r = w.tick(&Shutdown::new()).await.unwrap();
    assert_eq!(r.lease_conflicts, 1);
    assert_eq!(rig.handler.calls(a), 0);

    rig.clock.advance(Duration::from_secs(31));
    let r = w.tick(&Shutdown::new()).await.unwrap();
    assert_eq!(r.published, [a]);
    assert_eq!(rig.state.holder(&key), None, "released after the pass");
}

impl Rig {
    fn clock_now(&self) -> UnixMillis {
        use gitvault_jobs::Clock;
        self.clock.now()
    }
}

#[tokio::test]
async fn a_panicking_handler_counts_as_a_retryable_failure() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    let b = rig.outbox.append(env(2, 2));
    rig.handler.script(a, Script::Panic);
    let w = rig.worker("w1", |_| {});
    let sd = Shutdown::new();
    let r = w.tick(&sd).await.unwrap();
    assert_eq!(r.retried, [a]);
    assert_eq!(r.published, [b]);
    assert_eq!(rig.state.holder(&PartitionKey::repo(RepoId::new(1).unwrap())), None);
    rig.clock.advance(Duration::from_secs(11));
    assert_eq!(w.tick(&sd).await.unwrap().published, [a]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_finishes_the_in_flight_handler_and_takes_no_new_rows() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    let b = rig.outbox.append(env(1, 2));
    rig.handler.script(a, Script::Block);
    let w = rig.worker("w1", |_| {});
    let sd = Shutdown::new();
    let task = tokio::spawn(w.clone().run(sd.clone()));

    rig.handler.started.notified().await;
    sd.trigger();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!task.is_finished(), "run must wait for the in-flight handler");
    rig.handler.gate.notify_one();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("run returns").unwrap();

    assert_eq!(rig.handler.effects(), [a]);
    assert_eq!(rig.outbox.unpublished(), [b], "no new row after shutdown");
    assert_eq!(rig.state.holder(&PartitionKey::repo(RepoId::new(1).unwrap())), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_abandons_a_handler_that_outlives_the_grace_period() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    rig.handler.script(a, Script::Block);
    let w = rig.worker("w1", |c| c.shutdown_grace = Duration::from_millis(30));
    let sd = Shutdown::new();
    let task = tokio::spawn(w.clone().run(sd.clone()));
    rig.handler.started.notified().await;
    sd.trigger();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("run returns after the grace period").unwrap();
    assert_eq!(rig.outbox.unpublished(), [a], "the abandoned row stays for redelivery");
}

#[tokio::test]
async fn drain_stops_when_only_backing_off_rows_remain() {
    let rig = Rig::new(Recorder::default());
    let a = rig.outbox.append(env(1, 1));
    let b = rig.outbox.append(env(2, 2));
    rig.handler.script(a, Script::AlwaysRetryable);
    let w = rig.worker("w1", |_| {});
    let r = w.drain(&Shutdown::new()).await.unwrap();
    assert_eq!(r.published, [b]);
    assert_eq!(r.retried, [a]);
}
