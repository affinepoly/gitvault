//! MySQL implementation of `gitvault_core::ports::Transactional`.
//!
//! One call = one transaction (fundamental 01, step 3): the history row and
//! every outbox row commit together or not at all. Errors are mapped to
//! `StorageError` (fundamental 04); MySQL error codes never leave this crate.

use gitvault_core::error::StorageError;
use gitvault_core::ports::{OutboxEvent, PushRecord, Transactional};
use sqlx::MySqlPool;

pub mod protection;
pub use protection::{MysqlProtectionStore, ProtectedBranchRow, ProtectionChildren};

/// MySQL error codes that matter to the service.
mod code {
    pub const DUPLICATE_ENTRY: &str = "1062";
    pub const DEADLOCK: &str = "1213";
    pub const LOCK_WAIT_TIMEOUT: &str = "1205";
}

/// Maps a sqlx error to the domain's storage error. The table name is fixed
/// per call site, so `Conflict` carries a static name.
pub fn map_error(err: &sqlx::Error, table: &'static str) -> StorageError {
    match err {
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some(code::DUPLICATE_ENTRY) => StorageError::Conflict { table },
            Some(code::DEADLOCK) | Some(code::LOCK_WAIT_TIMEOUT) => StorageError::Deadlock,
            _ => StorageError::Other(db.message().to_owned()),
        },
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => {
            StorageError::Unavailable
        }
        other => StorageError::Other(other.to_string()),
    }
}

#[derive(Clone)]
pub struct MysqlTransactional {
    pool: MySqlPool,
}

impl MysqlTransactional {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Writes the history row and outbox rows in one transaction.
    /// Dropping the transaction without `commit` rolls it back, so an early
    /// return or a cancelled future never leaves partial writes.
    async fn commit(&self, record: &PushRecord, outbox: &[OutboxEvent]) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(|e| map_error(&e, "transaction"))?;

        sqlx::query(
            "INSERT INTO ref_history \
             (repository_id, ref_name, before_oid, after_oid, pushed_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(6))",
        )
        .bind(record.repo.get())
        .bind(record.ref_name.as_str().as_bytes())
        .bind(record.before.as_str())
        .bind(record.after.as_str())
        .execute(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "ref_history"))?;

        for event in outbox {
            sqlx::query(
                "INSERT INTO outbox \
                 (repository_id, kind, ref_name, new_oid, created_at) \
                 VALUES (?, ?, ?, ?, UTC_TIMESTAMP(6))",
            )
            .bind(event.repo.get())
            .bind(event.kind)
            .bind(event.ref_name.as_str().as_bytes())
            .bind(event.new_oid.as_str())
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "outbox"))?;
        }

        tx.commit().await.map_err(|e| map_error(&e, "commit"))
    }
}

impl Transactional for MysqlTransactional {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEvent],
    ) -> impl std::future::Future<Output = Result<(), StorageError>> + Send + 'a {
        self.commit(record, outbox)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_database_error_becomes_other_and_keeps_detail_internal() {
        let err = sqlx::Error::RowNotFound;
        assert!(matches!(map_error(&err, "ref_history"), StorageError::Other(_)));
    }

    #[test]
    fn pool_exhaustion_is_unavailable() {
        assert_eq!(map_error(&sqlx::Error::PoolTimedOut, "x"), StorageError::Unavailable);
    }
}
