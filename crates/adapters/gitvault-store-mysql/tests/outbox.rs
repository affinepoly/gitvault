//! Integration tests against a real MySQL 8 (fundamental 10).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test outbox -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass. The database must be empty
//! or disposable: the tests create and drop the two tables. Table names are
//! fixed constants here, so the dynamic SQL is audited and wrapped in `AssertSqlSafe`.

use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{OutboxEnvelope, OutboxPayload, OutboxSource, UnixMillis};
use gitvault_core::ports::{PushRecord, Transactional};
use gitvault_core::refs::{Oid, RefName};
use gitvault_store_mysql::MysqlTransactional;
use sqlx::mysql::MySqlPoolOptions;
use sqlx::Row;

const MIGRATIONS: [&str; 2] = [
    include_str!("../../../../schemas/repositories_pushes/0001_ref_history_and_outbox.sql"),
    include_str!("../../../../schemas/repositories_pushes/0002_outbox_envelope.sql"),
];

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn fresh_pool(url: &str) -> sqlx::MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(url).await.expect("connect");
    for table in ["outbox", "ref_history"] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}"))).execute(&pool).await.unwrap();
    }
    // Whole files over the text protocol, as the migration runner applies
    // them: the header comments contain `;`, so splitting on it is wrong.
    for file in MIGRATIONS {
        sqlx::raw_sql(sqlx::AssertSqlSafe(file)).execute(&pool).await.expect("migration file");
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

fn event(actor: Option<u64>) -> OutboxEnvelope {
    OutboxEnvelope {
        repo: RepoId::new(42).unwrap(),
        occurred_at: UnixMillis(1_700_000_000_123),
        actor,
        payload: OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/main").unwrap(),
            before: Oid::new(&"1".repeat(40)).unwrap(),
            after: Oid::new(&"2".repeat(40)).unwrap(),
            forced: None,
        },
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

    tx.commit_ref_update(&record(), &[event(Some(7)), event(None)])
        .await
        .expect("commit");

    assert_eq!(count(&pool, "ref_history").await, 1);
    assert_eq!(count(&pool, "outbox").await, 2);

    // The relay reads the envelopes back in id order and marks them published.
    let fetched = tx.fetch_unpublished(10).await.expect("fetch");
    let records: Vec<_> = fetched.into_iter().map(|r| r.expect("decodes")).collect();
    assert_eq!(records[0].envelope, event(Some(7)));
    assert_eq!(records[1].envelope, event(None));
    assert!(records[0].id < records[1].id);
    tx.mark_published(records[0].id).await.expect("mark");
    assert_eq!(tx.fetch_unpublished(10).await.unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn failing_outbox_row_rolls_back_history_too() {
    let url = url();
    let pool = fresh_pool(&url).await;
    let tx = MysqlTransactional::new(pool.clone());

    // Force the outbox insert to fail after the history row
    // was inserted by dropping the outbox table's payload column.
    sqlx::query("ALTER TABLE outbox DROP COLUMN payload").execute(&pool).await.unwrap();
    let result = tx.commit_ref_update(&record(), &[event(Some(1))]).await;

    assert!(result.is_err(), "commit must fail");
    assert_eq!(count(&pool, "ref_history").await, 0, "history must roll back");
    assert_eq!(count(&pool, "outbox").await, 0);
}
