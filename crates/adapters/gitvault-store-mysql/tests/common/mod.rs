//! Shared helpers for the MySQL integration tests: the database URL, and
//! giving a test empty tables from whole `schemas/` files ([`reset`]).
#![allow(dead_code)]

use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

pub fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

pub async fn connect() -> MySqlPool {
    MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect")
}

/// Names of the tables a schema file creates, in file order.
pub fn created_tables(file: &str) -> Vec<String> {
    file.lines()
        .filter_map(|l| l.trim_start().strip_prefix("CREATE TABLE "))
        .map(|rest| {
            let rest = rest.trim_start().strip_prefix("IF NOT EXISTS ").unwrap_or(rest).trim_start();
            rest.trim_start_matches('`').split(['`', ' ', '(']).next().unwrap_or_default().to_owned()
        })
        .collect()
}

/// Drops every table the files create, then runs each file whole over the
/// text protocol, as the migration runner does (the header comments contain
/// `;`, so splitting a file on it is wrong). Table names come from the
/// checked-in files, hence `AssertSqlSafe`.
pub async fn recreate(pool: &MySqlPool, files: &[&str]) {
    for file in files.iter().rev() {
        for table in created_tables(file).iter().rev() {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS `{table}`")))
                .execute(pool)
                .await
                .unwrap_or_else(|e| panic!("drop {table}: {e}"));
        }
    }
    for file in files {
        sqlx::raw_sql(sqlx::AssertSqlSafe(file.to_string()))
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("schema file starting {:?}: {e}", &file[..file.len().min(80)]));
    }
}

/// FNV-1a, to key the fixture on the exact file contents.
fn fnv(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain([0u8]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// Gives the test empty tables, exactly as the files create them.
///
/// DDL is slow on a durable MySQL (each statement syncs the data
/// dictionary), so the tables are only recreated when the set of files
/// differs from the one the database was last reset with (recorded in
/// `gitvault_test_fixture`). Otherwise every table of the files that holds
/// rows is emptied with `DELETE` and its `AUTO_INCREMENT` reset, which gives
/// the same starting state: empty tables whose ids start at 1.
pub async fn reset(pool: &MySqlPool, files: &[&str]) {
    use sqlx::Row;
    let key = fnv(files);
    let tables: Vec<String> = files.iter().flat_map(|f| created_tables(f)).collect();
    let mut conn = pool.acquire().await.expect("acquire");
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS `gitvault_test_fixture` (\
         `id` tinyint unsigned NOT NULL, `fixture_key` char(16) NOT NULL, PRIMARY KEY (`id`))",
    )
    .execute(&mut *conn)
    .await
    .expect("fixture table");
    let current: Option<String> = sqlx::query("SELECT fixture_key FROM gitvault_test_fixture WHERE id = 1")
        .fetch_optional(&mut *conn)
        .await
        .expect("fixture key")
        .map(|r| r.get(0));
    sqlx::raw_sql("SET SESSION information_schema_stats_expiry = 0").execute(&mut *conn).await.expect("stats expiry");
    let existing: Vec<(String, Option<u64>)> = sqlx::query(
        "SELECT CAST(TABLE_NAME AS CHAR) AS t, CAST(AUTO_INCREMENT AS UNSIGNED) AS ai \
         FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE()",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("information_schema")
    .iter()
    .map(|r| (r.get("t"), r.get("ai")))
    .collect();
    let all_exist = tables.iter().all(|t| existing.iter().any(|(e, _)| e == t));
    if current.as_deref() == Some(key.as_str()) && all_exist {
        for t in &tables {
            let ai = existing.iter().find(|(e, _)| e == t).and_then(|(_, ai)| *ai);
            let has_rows: bool = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM `{t}`)")))
                .fetch_one(&mut *conn)
                .await
                .map(|r| r.get::<i64, _>(0) == 1)
                .unwrap_or_else(|e| panic!("probe {t}: {e}"));
            if has_rows {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DELETE FROM `{t}`")))
                    .execute(&mut *conn)
                    .await
                    .unwrap_or_else(|e| panic!("empty {t}: {e}"));
            }
            if has_rows || ai.is_some_and(|ai| ai > 1) {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!("ALTER TABLE `{t}` AUTO_INCREMENT = 1")))
                    .execute(&mut *conn)
                    .await
                    .unwrap_or_else(|e| panic!("reset {t}: {e}"));
            }
        }
        return;
    }
    sqlx::raw_sql("DELETE FROM gitvault_test_fixture").execute(&mut *conn).await.expect("clear fixture");
    drop(conn);
    recreate(pool, files).await;
    sqlx::query("INSERT INTO gitvault_test_fixture (id, fixture_key) VALUES (1, ?)")
        .bind(&key)
        .execute(pool)
        .await
        .expect("record fixture");
}

/// Runs one fixed statement of a test.
pub async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}
