//! MySQL adapters for the checks ports, reading and writing the legacy tables
//! in place:
//!
//! - [`status::MysqlStatusStore`]: `StatusStore` over `statuses`
//!   (`repositories_actions_checks`).
//! - [`check::MysqlCheckStore`]: `CheckStore` over `check_suites` and
//!   `check_runs` (`repositories_actions_checks`).
//! - [`deployment::MysqlDeploymentStore`]: `DeploymentStore` over
//!   `deployments` and `deployment_statuses`. Legacy `db/schema-domains.yml`
//!   puts those in `issues_pull_requests`, which is not in `schemas/` yet, so
//!   that store takes its own pool.
//!
//! Every legacy integer enum and string value is decoded in [`legacy`], with
//! its definition cited. Unknown values are storage errors, never guesses.
//!
//! Timestamps are `u64` Unix seconds in the domain and naive UTC `DATETIME`
//! in legacy. They are converted in SQL with `TIMESTAMPDIFF`/`DATE_ADD`
//! against `'1970-01-01'`, so the session `time_zone` does not matter.
//!
//! Writes that must be atomic run in one `REPEATABLE READ` transaction
//! ([`begin`]); next-key locks taken by `SELECT ... FOR UPDATE` are what make
//! the per-(sha, context) cap and the auto-inactive guard hold under
//! concurrency, so the isolation level is set explicitly per transaction.

pub mod check;
pub mod deployment;
pub mod legacy;
pub mod status;

pub use check::MysqlCheckStore;
pub use deployment::MysqlDeploymentStore;
pub use status::MysqlStatusStore;

pub use gitvault_store_mysql::map_error;

use gitvault_core::StorageError;
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool, Row};

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

/// `map_error` for a table, as a closure.
pub(crate) fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}

/// Reads a column, mapping decode errors to storage errors.
pub(crate) fn col<'r, T>(row: &'r MySqlRow, name: &str, table: &'static str) -> Result<T, StorageError>
where
    T: sqlx::Decode<'r, MySql> + sqlx::Type<MySql>,
{
    row.try_get(name).map_err(|e| map_error(&e, table))
}

/// Bytes from a `varbinary`/`blob` column as UTF-8.
pub(crate) fn utf8(bytes: Option<Vec<u8>>, what: &str) -> Result<Option<String>, StorageError> {
    bytes.map(|b| String::from_utf8(b).map_err(|_| bad_data(format!("{what}: not UTF-8")))).transpose()
}

/// Unix seconds (from `TIMESTAMPDIFF`) to the domain's `u64`. Negative values
/// (pre-1970 data) are bad data.
pub(crate) fn secs(v: Option<i64>, what: &str) -> Result<Option<u64>, StorageError> {
    v.map(|s| u64::try_from(s).map_err(|_| bad_data(format!("{what}: timestamp before 1970")))).transpose()
}

/// SQL expression reading a `DATETIME` column as Unix seconds (UTC).
pub(crate) fn ts(column: &str) -> String {
    format!("TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', {column})")
}

/// SQL placeholder writing Unix seconds as a UTC `DATETIME`.
pub(crate) const TS_PARAM: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// Starts a `REPEATABLE READ` transaction. `SET TRANSACTION` applies to the
/// next transaction on the connection only, so it is issued just before
/// `BEGIN` on the same connection. Dropping the transaction without `commit`
/// rolls it back.
pub(crate) async fn begin(
    pool: &MySqlPool,
    table: &'static str,
) -> Result<sqlx::Transaction<'static, MySql>, StorageError> {
    let mut conn = pool.acquire().await.map_err(se(table))?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ").execute(&mut *conn).await.map_err(se(table))?;
    sqlx::Transaction::begin(conn, None).await.map_err(se(table))
}

/// `IN (?, ?, ...)` placeholders for `n > 0` values.
pub(crate) fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

/// Current Unix seconds, for the suite recompute inside `save_run`.
pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secs_rejects_negative() {
        assert_eq!(secs(Some(5), "x").unwrap(), Some(5));
        assert_eq!(secs(None, "x").unwrap(), None);
        assert!(secs(Some(-1), "x").is_err());
    }

    #[test]
    fn utf8_rejects_invalid() {
        assert_eq!(utf8(Some(b"ok".to_vec()), "x").unwrap().as_deref(), Some("ok"));
        assert!(utf8(Some(vec![0xff]), "x").is_err());
    }

    #[test]
    fn placeholders_join() {
        assert_eq!(placeholders(3), "?, ?, ?");
    }
}
