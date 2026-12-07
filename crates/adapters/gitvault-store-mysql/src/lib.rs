//! MySQL adapters for the GitVault ports, one module per domain
//! ([`accounts`], [`checks`], [`commit_comments`], [`credentials`], [`issues`], [`jobs`],
//! [`notify`], [`pages`], [`pulls`], [`releases`], [`repo_admin`], [`lfs`], [`repos`], [`review_comments`], [`sso`], [`webhooks`]), over the tables in
//! `schemas/`. The crate root holds what they share: [`map_error`], the
//! `Transactional` and `OutboxSource` implementation ([`MysqlTransactional`])
//! and [`MysqlProtectionStore`].
//!
//! # Transactional
//!
//! One call = one transaction (fundamental 01, step 3): the history row and
//! every outbox row commit together or not at all. Errors are mapped to
//! `StorageError` (fundamental 04); MySQL error codes never leave this crate.
//!
//! Outbox rows hold the JSON envelope (`schema_version` and `payload`,
//! migration `0002_outbox_envelope.sql`). `MysqlTransactional` also
//! implements the relay's `OutboxSource`.

use gitvault_core::error::StorageError;
use gitvault_core::outbox::{DecodeError, EventId, OutboxPayload, OutboxRecord, OutboxSource, Undecodable, SCHEMA_VERSION};
use gitvault_core::ports::{OutboxEnvelope, PushRecord, Transactional};
use sqlx::MySqlPool;

pub use connect::MysqlConnection;

pub mod connect;
pub mod protection;
pub mod protection_rows;
pub use protection::{MysqlProtectionStore, ProtectedBranchRow, ProtectionChildren};

// One module per domain, each behind a default-on feature so a binary can
// leave out the domains (and their domain-crate dependencies) it does not use.
#[cfg(feature = "accounts")]
pub mod accounts;
#[cfg(feature = "checks")]
pub mod checks;
#[cfg(feature = "commit_comments")]
pub mod commit_comments;
#[cfg(feature = "credentials")]
pub mod credentials;
#[cfg(feature = "issues")]
pub mod issues;
#[cfg(feature = "jobs")]
pub mod jobs;
#[cfg(feature = "lfs")]
pub mod lfs;
#[cfg(feature = "notify")]
pub mod notify;
#[cfg(feature = "pages")]
pub mod pages;
#[cfg(feature = "pulls")]
pub mod pulls;
#[cfg(feature = "repos")]
pub mod repos;
#[cfg(feature = "releases")]
pub mod releases;
#[cfg(feature = "repo_admin")]
pub mod repo_admin;
#[cfg(feature = "review_comments")]
pub mod review_comments;
#[cfg(feature = "signin")]
pub mod signin;
#[cfg(feature = "signin")]
pub use signin::MysqlSignInStore;
#[cfg(feature = "sso")]
pub mod sso;
#[cfg(feature = "webhooks")]
pub mod webhooks;

/// MySQL error numbers that matter to the service
/// (`MySqlDatabaseError::number`; `DatabaseError::code` is the SQLSTATE).
mod code {
    pub const DUPLICATE_ENTRY: u16 = 1062;
    pub const DEADLOCK: u16 = 1213;
    pub const LOCK_WAIT_TIMEOUT: u16 = 1205;
}

/// Maps a sqlx error to the domain's storage error. The table name is fixed
/// per call site, so `Conflict` carries a static name.
pub fn map_error(err: &sqlx::Error, table: &'static str) -> StorageError {
    match err {
        sqlx::Error::Database(db) => {
            let number = db.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>().map(|e| e.number());
            match number {
                Some(code::DUPLICATE_ENTRY) => StorageError::Conflict { table },
                Some(code::DEADLOCK) | Some(code::LOCK_WAIT_TIMEOUT) => StorageError::Deadlock,
                _ => StorageError::Other(db.message().to_owned()),
            }
        }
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
    async fn commit(&self, record: &PushRecord, outbox: &[OutboxEnvelope]) -> Result<(), StorageError> {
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
            let (ref_name, new_oid) = match &event.payload {
                OutboxPayload::RefUpdated { ref_name, after, .. } => {
                    (Some(ref_name.as_str().as_bytes()), Some(after.as_str()))
                }
                _ => (None, None),
            };
            sqlx::query(
                "INSERT INTO outbox \
                 (repository_id, kind, schema_version, actor_id, occurred_at, payload, ref_name, new_oid, created_at) \
                 VALUES (?, ?, ?, ?, FROM_UNIXTIME(? / 1000.0), ?, ?, ?, UTC_TIMESTAMP(6))",
            )
            .bind(event.repo.get())
            .bind(event.payload.kind())
            .bind(SCHEMA_VERSION)
            .bind(event.actor)
            .bind(event.occurred_at.0)
            .bind(event.encode())
            .bind(ref_name)
            .bind(new_oid)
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
        outbox: &'a [OutboxEnvelope],
    ) -> impl std::future::Future<Output = Result<(), StorageError>> + Send + 'a {
        self.commit(record, outbox)
    }
}

/// Turns a fetched row into a record. A NULL payload is a row written
/// before migration 0002.
pub fn decode_row(id: u64, payload: Option<&str>) -> Result<OutboxRecord, Undecodable> {
    let id = EventId(id);
    let Some(json) = payload else {
        return Err(Undecodable { id, error: DecodeError::Malformed("row has no payload (pre-0002)".into()) });
    };
    OutboxEnvelope::decode(json).map(|envelope| OutboxRecord { id, envelope }).map_err(|error| Undecodable { id, error })
}

type Fetched = Vec<Result<OutboxRecord, Undecodable>>;

impl MysqlTransactional {
    async fn fetch(&self, limit: usize) -> Result<Fetched, StorageError> {
        use sqlx::Row;
        let rows = sqlx::query(
            "SELECT id, CAST(payload AS CHAR) AS payload FROM outbox \
             WHERE published_at IS NULL ORDER BY id LIMIT ?",
        )
        .bind(limit as u64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| map_error(&e, "outbox"))?;
        Ok(rows
            .iter()
            .map(|r| decode_row(r.get::<u64, _>("id"), r.get::<Option<String>, _>("payload").as_deref()))
            .collect())
    }

    async fn mark(&self, id: EventId) -> Result<(), StorageError> {
        sqlx::query("UPDATE outbox SET published_at = UTC_TIMESTAMP(6) WHERE id = ? AND published_at IS NULL")
            .bind(id.0)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "outbox"))?;
        Ok(())
    }
}

impl OutboxSource for MysqlTransactional {
    fn fetch_unpublished(
        &self,
        limit: usize,
    ) -> impl std::future::Future<Output = Result<Fetched, StorageError>> + Send + '_ {
        self.fetch(limit)
    }

    fn mark_published(&self, id: EventId) -> impl std::future::Future<Output = Result<(), StorageError>> + Send + '_ {
        self.mark(id)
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
    fn pre_0002_rows_are_undecodable_not_dropped() {
        let err = decode_row(5, None).unwrap_err();
        assert_eq!(err.id, EventId(5));
        assert!(matches!(err.error, DecodeError::Malformed(_)));
    }

    #[test]
    fn pool_exhaustion_is_unavailable() {
        assert_eq!(map_error(&sqlx::Error::PoolTimedOut, "x"), StorageError::Unavailable);
    }
}
