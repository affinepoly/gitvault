//! Integration tests against a real MySQL 8 (fundamental 10).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test webhooks -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the
//! `schemas/webhooks` tables. Table names are fixed constants, so the dynamic
//! SQL is audited and wrapped in `AssertSqlSafe`.

use std::time::Duration;

use gitvault_core::outbox::{DeadLetters, EventId, ProcessedLog};
use gitvault_core::RepoId;
use gitvault_core::outbox::UnixMillis;
use gitvault_store_mysql::webhooks::deliveries::Outcome;
use gitvault_store_mysql::webhooks::{MysqlDeadLetters, MysqlDeliveryLog, MysqlDeliveryQueue, MysqlHookStore, MysqlProcessedLog};
use gitvault_webhooks::queue::{DeliveryQueue, NewDelivery};
use gitvault_webhooks::consumer::{DeliveryLog, HookStore, ProcessedEvents};
use gitvault_webhooks::delivery::DeliveryRecord;
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{Hook, HookError, HookTarget};
use gitvault_webhooks::payload::Envelope;
use sqlx::mysql::MySqlPoolOptions;

mod common;

const BASELINE: &str = include_str!("../../../../schemas/webhooks/0001_baseline.sql");
const JOBS: &str = include_str!("../../../../schemas/webhooks/0002_delivery_jobs.sql");
fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn fresh_pool() -> sqlx::MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(&url()).await.expect("connect");
    common::reset(&pool, &[BASELINE, JOBS]).await;
    pool
}

fn repo_target() -> HookTarget {
    HookTarget { kind: TargetKind::Repository, id: 42 }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn hook_save_load_update_delete() {
    let pool = fresh_pool().await;
    let store = MysqlHookStore::with_codec(pool.clone(), gitvault_secrets::AeadCodec::ephemeral());

    let mut hook = Hook::new_web(repo_target(), "https://example.test/h", &["push", "create"]);
    hook.set_config("secret", "s3");
    let id = store.save(&mut hook, |_, siblings| {
        assert!(siblings.is_empty());
        vec![]
    })
    .await
    .unwrap()
    .unwrap();

    let loaded = store.hooks_for_repo(RepoId::new(42).unwrap()).await.unwrap();
    assert_eq!(loaded, vec![hook.clone()]);

    hook.events = vec!["push".into()];
    hook.set_config("secret", "");
    hook.active = false;
    store.save(&mut hook, |_, _| vec![]).await.unwrap().unwrap();
    let got = store.get(id).await.unwrap().unwrap();
    assert_eq!(got.events, vec!["push"]);
    assert!(got.secret().is_none());
    assert!(!got.active);

    // A failing check rolls back.
    let mut second = Hook::new_web(repo_target(), "https://example.test/2", &["push"]);
    let res = store
        .save(&mut second, |_, siblings| {
            assert_eq!(siblings.len(), 1);
            vec![HookError { field: "base", message: "limit".into() }]
        })
        .await
        .unwrap();
    assert!(res.is_err());
    assert_eq!(store.hooks_for_target(repo_target()).await.unwrap().len(), 1);

    assert!(store.delete(id).await.unwrap());
    assert!(store.get(id).await.unwrap().is_none());
    assert!(!store.delete(id).await.unwrap());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn organization_hooks_are_stored_as_user() {
    let pool = fresh_pool().await;
    let store = MysqlHookStore::with_codec(pool.clone(), gitvault_secrets::AeadCodec::ephemeral());
    let target = HookTarget { kind: TargetKind::Organization, id: 7 };
    let mut hook = Hook::new_web(target, "https://example.test/o", &["push"]);
    let id = store.save(&mut hook, |_, _| vec![]).await.unwrap().unwrap();
    let ty: String = sqlx::query_scalar("SELECT installation_target_type FROM hooks WHERE id = ?")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(ty, "User");
    assert_eq!(store.hooks_for_target(target).await.unwrap()[0].target, target);
    // Without the usersd pool, a "User" row loaded by id is an error, not a guess.
    assert!(store.get(id).await.is_err());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn deliveries_round_trip() {
    let pool = fresh_pool().await;
    let log = MysqlDeliveryLog::new(pool);
    let env = Envelope { event: "push".into(), action: None, guid: "g".into(), payload: serde_json::json!({"a": 1}) };
    let rec = DeliveryRecord {
        guid: "g".into(),
        hook_id: 3,
        event: "push".into(),
        action: None,
        redelivery: false,
        url: "https://example.test/h".into(),
        status_code: 500,
        status: "Internal Server Error".into(),
        request_headers: vec![("X-GitVault-Event".into(), "push".into())],
        request_body: b"{\"a\":1}".to_vec(),
        response_headers: vec![("Content-Type".into(), "text/plain".into())],
        response_body: b"boom".to_vec(),
        response_truncated: false,
        duration: Duration::from_millis(12),
    };
    log.record(&env, &rec).await.unwrap();
    log.record(&env, &rec).await.unwrap();
    let got = log.for_hook(3, 10).await.unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], (env.clone(), rec.clone()));

    // Pages, newest first, filtered by outcome; lookups by hook and id.
    let push = Envelope { payload: serde_json::json!({"repository": {"id": 42}}), guid: "p".into(), ..env.clone() };
    let ok = DeliveryRecord { status_code: 200, status: "OK".into(), guid: "p".into(), ..rec.clone() };
    log.record(&push, &ok).await.unwrap();
    let (page, more) = log.page(3, Outcome::Any, 0, 2).await.unwrap();
    assert!(more);
    assert_eq!(page.iter().map(|d| d.record.status_code).collect::<Vec<_>>(), [200, 500]);
    assert!(page[0].id > page[1].id && page[0].delivered_at > 1_700_000_000);
    let (page, more) = log.page(3, Outcome::Any, 2, 2).await.unwrap();
    assert_eq!((page.len(), more), (1, false));
    assert_eq!(log.page(3, Outcome::Success, 0, 10).await.unwrap().0.len(), 1);
    assert_eq!(log.page(3, Outcome::Failure, 0, 10).await.unwrap().0.len(), 2);
    let newest = log.page(3, Outcome::Any, 0, 1).await.unwrap().0.remove(0);
    assert_eq!(log.find(3, newest.id).await.unwrap().unwrap().envelope, push);
    assert!(log.find(4, newest.id).await.unwrap().is_none(), "another hook's id");
    let last = log.last_statuses(&[3, 4]).await.unwrap();
    assert_eq!(last.get(&3), Some(&(200, "OK".to_owned())));
    assert!(!last.contains_key(&4));
    assert_eq!(log.latest_push(42).await.unwrap(), Some(push));
    assert_eq!(log.latest_push(43).await.unwrap(), None);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn delivery_queue_claims_completes_and_retries() {
    let pool = fresh_pool().await;
    let q = MysqlDeliveryQueue::new(pool);
    let env = Envelope { event: "ping".into(), action: None, guid: "g1".into(), payload: serde_json::json!({"zen": "z"}) };
    let now = UnixMillis(1_800_000_000_000);
    let id = q.enqueue(NewDelivery { hook_id: 7, envelope: env.clone(), redelivery: false }, now).await.unwrap();
    // A duplicate first delivery is the same job.
    assert_eq!(q.enqueue(NewDelivery { hook_id: 7, envelope: env.clone(), redelivery: false }, now).await.unwrap(), id);
    let lease = Duration::from_secs(30);
    let jobs = q.claim("w1", now, lease, 10).await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!((jobs[0].hook_id, &jobs[0].envelope), (7, &env));
    assert!(q.claim("w2", now, lease, 10).await.unwrap().is_empty(), "leased");
    assert!(q.retry(id, "w1", 1, UnixMillis(now.0 + 1_000)).await.unwrap());
    assert!(q.claim("w2", now, lease, 10).await.unwrap().is_empty(), "not due yet");
    let again = q.claim("w2", UnixMillis(now.0 + 1_000), lease, 10).await.unwrap();
    assert_eq!(again[0].failures, 1);
    assert!(!q.complete(id, "w1").await.unwrap(), "lease owner only");
    assert!(q.complete(id, "w2").await.unwrap());
    assert!(q.claim("w3", UnixMillis(now.0 + 60_000), lease, 10).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn hook_timestamps() {
    let pool = fresh_pool().await;
    let store = MysqlHookStore::with_codec(pool, gitvault_secrets::AeadCodec::ephemeral());
    let mut hook = Hook::new_web(repo_target(), "https://example.test/h", &["push"]);
    let id = store.save(&mut hook, |_, _| vec![]).await.unwrap().unwrap();
    let t = store.timestamps(&[id, id + 100]).await.unwrap();
    let (c, u) = t[&id];
    assert!(c > 1_700_000_000 && u >= c);
    assert!(!t.contains_key(&(id + 100)));
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn processed_markers_and_transactions() {
    let pool = fresh_pool().await;
    let log = MysqlProcessedLog::new(pool.clone());

    assert!(!ProcessedLog::is_processed(&log, "c", EventId(1)).await.unwrap());
    ProcessedLog::mark(&log, "c", EventId(1)).await.unwrap();
    ProcessedLog::mark(&log, "c", EventId(1)).await.unwrap();
    assert!(ProcessedLog::is_processed(&log, "c", EventId(1)).await.unwrap());
    assert!(!ProcessedLog::is_processed(&log, "other", EventId(1)).await.unwrap());

    ProcessedEvents::mark_processed(&log, 5).await.unwrap();
    assert!(ProcessedEvents::is_processed(&log, 5).await.unwrap());
    assert!(ProcessedLog::is_processed(&log, "webhooks", EventId(5)).await.unwrap());

    // Rolled-back transaction leaves no marker.
    {
        let mut tx = log.begin().await.unwrap();
        assert!(MysqlProcessedLog::claim(&mut tx, "c", EventId(2)).await.unwrap());
        tx.rollback().await.unwrap();
    }
    assert!(!ProcessedLog::is_processed(&log, "c", EventId(2)).await.unwrap());

    // Committed transaction: marker and effect together; a second claim sees it.
    let mut tx = log.begin().await.unwrap();
    assert!(MysqlProcessedLog::claim(&mut tx, "c", EventId(2)).await.unwrap());
    MysqlDeadLetters::dead_letter_on(&mut tx, EventId(2), "effect stand-in").await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = log.begin().await.unwrap();
    assert!(!MysqlProcessedLog::claim(&mut tx, "c", EventId(2)).await.unwrap());
    assert!(MysqlProcessedLog::is_processed_on(&mut tx, "c", EventId(2), true).await.unwrap());
    drop(tx);

    let dl = MysqlDeadLetters::new(pool.clone());
    dl.dead_letter(EventId(9), "bad").await.unwrap();
    dl.dead_letter(EventId(9), "worse").await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox_dead_letters").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 3);
}
