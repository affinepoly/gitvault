//! Integration tests against a real MySQL 8 (fundamental 10).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test integration -- --ignored`
//! Running them without the URL fails, so a skipped run never looks like a pass. The database must be empty
//! or disposable: the tests create and drop the two tables. Table names are
//! fixed constants here, so the dynamic SQL is audited and wrapped in `AssertSqlSafe`.

use gitvault_core::ids::RepoId;
use gitvault_core::ports::{OutboxEvent, PushRecord, Transactional};
use gitvault_core::refs::{Oid, RefName};
use gitvault_store_mysql::MysqlTransactional;
use sqlx::mysql::MySqlPoolOptions;
use sqlx::Row;

const MIGRATION: &str = include_str!("../../../../schemas/repositories_pushes/0001_ref_history_and_outbox.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn fresh_pool(url: &str) -> sqlx::MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(url).await.expect("connect");
    for table in ["outbox", "ref_history"] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}"))).execute(&pool).await.unwrap();
    }
    for stmt in MIGRATION.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(stmt)).execute(&pool).await.expect("migration statement");
    }
    pool
}

fn record() -> PushRecord {
    PushRecord {
        repo: RepoId::new(42).unwrap(),
        ref_name: RefName::new("refs/heads/main").unwrap(),
        before: Oid::new(&"1".repeat(40)).unwrap(),
        after: Oid::new(&"2".repeat(40)).unwrap(),
    }
}

fn event(kind: &'static str) -> OutboxEvent {
    OutboxEvent {
        kind,
        repo: RepoId::new(42).unwrap(),
        ref_name: RefName::new("refs/heads/main").unwrap(),
        new_oid: Oid::new(&"2".repeat(40)).unwrap(),
    }
}

async fn count(pool: &sqlx::MySqlPool, table: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) AS n FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
        .get("n")
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn commit_writes_history_and_outbox_together() {
    let url = url();
    let pool = fresh_pool(&url).await;
    let tx = MysqlTransactional::new(pool.clone());

    tx.commit_ref_update(&record(), &[event("ref.updated"), event("ref.notified")])
        .await
        .expect("commit");

    assert_eq!(count(&pool, "ref_history").await, 1);
    assert_eq!(count(&pool, "outbox").await, 2);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn failing_outbox_row_rolls_back_history_too() {
    let url = url();
    let pool = fresh_pool(&url).await;
    let tx = MysqlTransactional::new(pool.clone());

    // `kind` is VARCHAR(64); 65 characters fails under strict mode, after the
    // history row was already inserted inside the same transaction.
    let too_long: &'static str = Box::leak("x".repeat(65).into_boxed_str());
    let result = tx.commit_ref_update(&record(), &[event(too_long)]).await;

    assert!(result.is_err(), "commit must fail");
    assert_eq!(count(&pool, "ref_history").await, 0, "history must roll back");
    assert_eq!(count(&pool, "outbox").await, 0);
}
