//! Integration tests against a real MySQL 8 (fundamental 10).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-jobs --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the
//! `schemas/jobs`, `schemas/repositories_pushes` and the webhooks
//! `processed_events` / `outbox_dead_letters` tables. Table names are fixed
//! constants, so the dynamic SQL is audited and wrapped in `AssertSqlSafe`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitvault_core::outbox::{EventId, HandlerError, OutboxEnvelope, OutboxHandler, OutboxPayload, OutboxRecord, UnixMillis};
use gitvault_core::ports::{PushRecord, ReconcileQueue, Transactional};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::RepoId;
use gitvault_jobs::reconcile::{HistoryLookup, ReconcileStore};
use gitvault_jobs::state::{AttemptStore, LeaseStore, PartitionKey, RetryState};
use gitvault_jobs::{ManualClock, OutboxWorker, RetryPolicy, Shared, Shutdown, WorkerConfig};
use gitvault_store_mysql::MysqlTransactional;
use gitvault_store_mysql_jobs::{MysqlHistoryLookup, MysqlJobState, MysqlReconcileQueue};
use gitvault_store_mysql_webhooks::MysqlDeadLetters;
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const JOBS: &str = include_str!("../../../../schemas/jobs/0001_baseline.sql");
const PUSHES_1: &str = include_str!("../../../../schemas/repositories_pushes/0001_ref_history_and_outbox.sql");
const PUSHES_2: &str = include_str!("../../../../schemas/repositories_pushes/0002_outbox_envelope.sql");
const TABLES: [&str; 6] = ["job_leases", "job_attempts", "reconcile_queue", "ref_history", "outbox", "outbox_dead_letters"];
const DEAD_LETTERS: &str = "CREATE TABLE `outbox_dead_letters` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `event_id` bigint unsigned NOT NULL,
  `reason` text NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `replayed_at` datetime(6) DEFAULT NULL,
  PRIMARY KEY (`id`)
)";

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn run_script(pool: &MySqlPool, script: &str) {
    let stmts = script.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    for stmt in stmts.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned())).execute(pool).await.expect("schema statement");
    }
}

async fn fresh_pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    for t in TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {t}"))).execute(&pool).await.unwrap();
    }
    for script in [JOBS, PUSHES_1, PUSHES_2, DEAD_LETTERS] {
        run_script(&pool, script).await;
    }
    pool
}

fn key(n: u64) -> PartitionKey {
    PartitionKey::repo(RepoId::new(n).unwrap())
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn leases_are_exclusive_until_they_expire() {
    let state = MysqlJobState::new(fresh_pool().await);
    let ttl = Duration::from_secs(30);
    let keys = [key(1), key(2)];
    assert_eq!(state.acquire(&keys, "a", ttl, UnixMillis(1_000)).await.unwrap(), keys);
    assert!(state.acquire(&keys, "b", ttl, UnixMillis(2_000)).await.unwrap().is_empty());
    assert!(state.renew(&keys[0], "a", ttl, UnixMillis(3_000)).await.unwrap());
    assert!(!state.renew(&keys[0], "b", ttl, UnixMillis(3_000)).await.unwrap());
    state.release(&keys[1], "a").await.unwrap();
    assert_eq!(state.acquire(&keys, "b", ttl, UnixMillis(4_000)).await.unwrap(), [key(2)]);
    // key 1 was renewed at 3 s, so it expires at 33 s.
    assert!(state.acquire(&keys[..1], "b", ttl, UnixMillis(32_000)).await.unwrap().is_empty());
    assert_eq!(state.acquire(&keys[..1], "b", ttl, UnixMillis(33_000)).await.unwrap(), [key(1)]);
    assert!(!state.renew(&keys[0], "a", ttl, UnixMillis(34_000)).await.unwrap(), "a lost its lease");
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn a_row_locked_by_another_worker_is_skipped_not_waited_for() {
    let pool = fresh_pool().await;
    let state = MysqlJobState::new(pool.clone());
    let ttl = Duration::from_secs(30);
    state.acquire(&[key(1)], "seed", ttl, UnixMillis(0)).await.unwrap();
    state.release(&key(1), "seed").await.unwrap();

    let mut other = pool.begin().await.unwrap();
    sqlx::query("SELECT * FROM job_leases WHERE partition_key = 'repo:1' FOR UPDATE").execute(&mut *other).await.unwrap();
    let got = tokio::time::timeout(Duration::from_secs(5), state.acquire(&[key(1), key(2)], "b", ttl, UnixMillis(1)))
        .await
        .expect("acquire must not wait for the lock")
        .unwrap();
    assert_eq!(got, [key(2)]);
    other.rollback().await.unwrap();
    assert_eq!(state.acquire(&[key(1)], "b", ttl, UnixMillis(1)).await.unwrap(), [key(1)]);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn concurrent_acquires_never_share_a_key() {
    let state = Arc::new(MysqlJobState::new(fresh_pool().await));
    let keys: Vec<_> = (1..=20).map(key).collect();
    let mut tasks = Vec::new();
    for w in 0..4 {
        let (state, keys) = (state.clone(), keys.clone());
        tasks.push(tokio::spawn(async move {
            state.acquire(&keys, &format!("w{w}"), Duration::from_secs(30), UnixMillis(1)).await.unwrap()
        }));
    }
    let mut seen = HashSet::new();
    for t in tasks {
        for k in t.await.unwrap() {
            assert!(seen.insert(k.clone()), "{k} leased twice");
        }
    }
    assert_eq!(seen.len(), 20);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn attempts_round_trip() {
    let state = MysqlJobState::new(fresh_pool().await);
    let id = EventId(9);
    assert_eq!(state.get(id).await.unwrap(), None);
    let st = RetryState { attempts: 2, next_attempt_at: UnixMillis(5_000), last_error: "x: down".into() };
    state.record_failure(id, &key(1), &st).await.unwrap();
    assert_eq!(state.get(id).await.unwrap(), Some(st.clone()));
    let st3 = RetryState { attempts: 3, ..st };
    state.record_failure(id, &key(1), &st3).await.unwrap();
    assert_eq!(state.get(id).await.unwrap(), Some(st3));
    state.clear(id).await.unwrap();
    assert_eq!(state.get(id).await.unwrap(), None);
}

fn oid(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn reconcile_queue_claims_are_leased_and_guarded() {
    let q = MysqlReconcileQueue::new(fresh_pool().await);
    let main = RefName::new("refs/heads/main").unwrap();
    let cmd = UpdateRef::new(RepoId::new(42).unwrap(), main, oid('0'), oid('a')).unwrap();
    q.enqueue(&cmd).await;
    q.enqueue(&cmd).await;
    assert_eq!(q.metrics.snapshot().enqueued, 2);
    let now = UnixMillis::now();
    let ttl = Duration::from_secs(60);
    let a = q.claim("a", 1, ttl, now).await.unwrap();
    let b = q.claim("b", 10, ttl, now).await.unwrap();
    assert_eq!((a.len(), b.len()), (1, 1));
    assert_ne!(a[0].id, b[0].id);
    assert_eq!(a[0].cmd, cmd);
    assert!(q.claim("c", 10, ttl, now).await.unwrap().is_empty());
    assert!(q.complete(a[0].id, "b", "x").await.is_err(), "only the lease holder may finish");
    q.retry_later(a[0].id, "a", 1, UnixMillis(now.0 + 5_000), "down").await.unwrap();
    q.complete(b[0].id, "b", "recorded_from_reflog").await.unwrap();
    assert!(q.claim("c", 10, ttl, now).await.unwrap().is_empty(), "backing off");
    let again = q.claim("c", 10, ttl, UnixMillis(now.0 + 5_000)).await.unwrap();
    assert_eq!((again.len(), again[0].attempts), (1, 1));
    q.dead(again[0].id, "c", "unverifiable").await.unwrap();
    assert!(q.claim("d", 10, ttl, UnixMillis(now.0 + 999_999)).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn history_lookup_sees_rows_written_by_the_transaction() {
    let pool = fresh_pool().await;
    let tx = MysqlTransactional::new(pool.clone());
    let history = MysqlHistoryLookup::new(pool);
    let record = PushRecord {
        repo: RepoId::new(42).unwrap(),
        ref_name: RefName::new("refs/heads/main").unwrap(),
        before: oid('0'),
        after: oid('a'),
    };
    let before_write = UnixMillis(UnixMillis::now().0 - 1_000);
    assert!(!history.has_record(&record, before_write).await.unwrap());
    tx.commit_ref_update(&record, &[]).await.unwrap();
    assert!(history.has_record(&record, before_write).await.unwrap());
    assert!(!history.has_record(&record, UnixMillis(UnixMillis::now().0 + 60_000)).await.unwrap());
}

/// Counts calls; fails events listed in `fail`.
#[derive(Default)]
struct Counter {
    calls: Mutex<Vec<EventId>>,
    fail: Mutex<HashSet<EventId>>,
}

impl OutboxHandler for Counter {
    fn name(&self) -> &'static str {
        "counter"
    }
    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        self.calls.lock().unwrap().push(record.id);
        tokio::time::sleep(Duration::from_millis(2)).await;
        if self.fail.lock().unwrap().contains(&record.id) {
            return Err(HandlerError::Retryable("down".into()));
        }
        Ok(())
    }
}

fn env(repo: u64, n: u64) -> OutboxEnvelope {
    OutboxEnvelope {
        repo: RepoId::new(repo).unwrap(),
        occurred_at: UnixMillis(1_700_000_000_000),
        actor: None,
        payload: OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/main").unwrap(),
            before: oid('0'),
            after: Oid::new(&format!("{n:040x}")).unwrap(),
            forced: None,
        },
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn two_workers_on_mysql_never_double_process_and_dead_letter_after_the_cap() {
    let pool = fresh_pool().await;
    let tx = MysqlTransactional::new(pool.clone());
    for n in 0..30u64 {
        let record = PushRecord { repo: RepoId::new(1 + n % 3).unwrap(), ref_name: RefName::new("refs/heads/main").unwrap(), before: oid('0'), after: oid('a') };
        tx.commit_ref_update(&record, &[env(1 + n % 3, n)]).await.unwrap();
    }
    let source = Shared::new(MysqlTransactional::new(pool.clone()));
    let handler = Shared::new(Counter::default());
    handler.fail.lock().unwrap().insert(EventId(1));
    let state = Arc::new(MysqlJobState::new(pool.clone()));
    let letters = Shared::new(MysqlDeadLetters::new(pool.clone()));
    let clock = Arc::new(ManualClock::at(1_000_000));
    let worker = |owner: &str| {
        let mut c = WorkerConfig::new(owner);
        c.batch = 10;
        c.retry = RetryPolicy { base: Duration::from_millis(10), cap: Duration::from_millis(10), max_attempts: 2 };
        Arc::new(OutboxWorker::new(source.clone(), (handler.clone(),), letters.clone(), state.clone(), clock.clone(), c))
    };
    let (w1, w2) = (worker("w1"), worker("w2"));
    let sd = Shutdown::new();
    for _ in 0..50 {
        let (a, b) = tokio::join!(w1.tick(&sd), w2.tick(&sd));
        a.unwrap();
        b.unwrap();
        clock.advance(Duration::from_millis(20));
    }
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox WHERE published_at IS NULL").fetch_one(&pool).await.unwrap();
    assert_eq!(remaining, 0);
    let calls = handler.calls.lock().unwrap().clone();
    for n in 2..=30u64 {
        assert_eq!(calls.iter().filter(|c| c.0 == n).count(), 1, "event {n}");
    }
    assert_eq!(calls.iter().filter(|c| c.0 == 1).count(), 2, "event 1: two attempts, then dead-lettered");
    let reason: String = sqlx::query_scalar("SELECT reason FROM outbox_dead_letters WHERE event_id = 1").fetch_one(&pool).await.unwrap();
    assert_eq!(reason, "counter: gave up after 2 attempts: down");
}
