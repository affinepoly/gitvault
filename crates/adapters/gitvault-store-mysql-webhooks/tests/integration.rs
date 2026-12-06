//! Integration tests against a real MySQL 8 (fundamental 10).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-webhooks --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the
//! `schemas/webhooks` tables. Table names are fixed constants, so the dynamic
//! SQL is audited and wrapped in `AssertSqlSafe`.

use std::time::Duration;

use gitvault_core::outbox::{DeadLetters, EventId, ProcessedLog};
use gitvault_core::RepoId;
use gitvault_store_mysql_webhooks::{MysqlDeadLetters, MysqlDeliveryLog, MysqlHookStore, MysqlProcessedLog};
use gitvault_webhooks::consumer::{DeliveryLog, HookStore, ProcessedEvents};
use gitvault_webhooks::delivery::DeliveryRecord;
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{Hook, HookError, HookTarget};
use gitvault_webhooks::payload::Envelope;
use sqlx::mysql::MySqlPoolOptions;

const BASELINE: &str = include_str!("../../../../schemas/webhooks/0001_baseline.sql");
const TABLES: [&str; 6] =
    ["hooks", "hook_config_attributes", "hook_event_subscriptions", "hook_deliveries", "processed_events", "outbox_dead_letters"];

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn fresh_pool() -> sqlx::MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(&url()).await.expect("connect");
    for t in TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {t}"))).execute(&pool).await.unwrap();
    }
    let stmts = BASELINE
        .lines()
        .filter(|l| !l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for stmt in stmts.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned())).execute(&pool).await.expect("baseline statement");
    }
    pool
}

fn repo_target() -> HookTarget {
    HookTarget { kind: TargetKind::Repository, id: 42 }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn hook_save_load_update_delete() {
    let pool = fresh_pool().await;
    let store = MysqlHookStore::new(pool.clone());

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
    let store = MysqlHookStore::new(pool.clone());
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
    assert_eq!(got[0], (env, rec));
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
