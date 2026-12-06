//! Processed-event markers and dead letters (fundamental 08).
//!
//! `processed_events` (NEW table) holds `(consumer, event_id)`. It implements
//! the core [`ProcessedLog`] and the webhooks [`ProcessedEvents`] (consumer
//! name [`WEBHOOKS_CONSUMER`], the name `OutboxConsumer` reports).
//!
//! # Same-transaction markers
//!
//! When a consumer's effect lives in the same database, write the marker in
//! the effect's transaction:
//!
//! ```ignore
//! let mut tx = log.begin().await?;
//! if !MysqlProcessedLog::claim(&mut tx, "my-consumer", id).await? {
//!     return Ok(()); // already processed; dropping tx rolls back
//! }
//! /* effect statements on &mut *tx */
//! tx.commit().await?;
//! ```
//!
//! [`MysqlProcessedLog::claim`] inserts the marker first, so a concurrent
//! duplicate blocks on the primary key and then sees it as taken. The webhooks
//! consumer cannot use this: its effect is an HTTP request (see
//! `gitvault_webhooks::consumer`), so it uses the non-transactional trait.
//!
//! `outbox_dead_letters` (NEW table) implements [`DeadLetters`]. The relay
//! writes it in the outbox keyspace's flow but it lives here, in `hooks`; see
//! the crate report: a deployment with the outbox elsewhere should host the
//! same DDL next to the outbox.

use std::future::Future;

use gitvault_core::outbox::{DeadLetters, EventId, ProcessedLog};
use gitvault_core::StorageError;
use gitvault_webhooks::consumer::ProcessedEvents;
use sqlx::{MySql, MySqlConnection, MySqlPool, Transaction};

use crate::webhooks::{bad_data, map_error, port_error};

/// `OutboxConsumer::name` (gitvault-webhooks/src/consumer.rs).
pub const WEBHOOKS_CONSUMER: &str = "webhooks";

/// `processed_events.consumer` is `varchar(64)`.
pub const MAX_CONSUMER_LEN: usize = 64;

/// `outbox_dead_letters.reason` is `text` (65 535 bytes).
pub const MAX_REASON_BYTES: usize = 65_535;

/// Rejects consumer names the column cannot hold (no silent truncation).
pub fn check_consumer(consumer: &str) -> Result<(), StorageError> {
    if consumer.is_empty() || consumer.chars().count() > MAX_CONSUMER_LEN {
        return Err(bad_data(format!("consumer name must be 1..={MAX_CONSUMER_LEN} characters: {consumer:?}")));
    }
    Ok(())
}

/// Truncates a reason to the column size on a char boundary.
pub fn clip_reason(reason: &str) -> &str {
    if reason.len() <= MAX_REASON_BYTES {
        return reason;
    }
    let mut end = MAX_REASON_BYTES;
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}

#[derive(Clone)]
pub struct MysqlProcessedLog {
    pool: MySqlPool,
}

impl MysqlProcessedLog {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Starts a transaction on this log's database, for [`Self::claim`] plus an effect.
    pub async fn begin(&self) -> Result<Transaction<'static, MySql>, StorageError> {
        self.pool.begin().await.map_err(se("transaction"))
    }

    /// Inserts the marker on `conn` (normally `&mut *tx`). Returns `true` if
    /// this call created it, `false` if it already existed; on `false` the
    /// caller should roll back its effect.
    pub async fn claim(conn: &mut MySqlConnection, consumer: &str, id: EventId) -> Result<bool, StorageError> {
        check_consumer(consumer)?;
        // Affected rows: 1 inserted, 0 duplicate. Not ON DUPLICATE KEY
        // UPDATE: sqlx sets CLIENT_FOUND_ROWS, under which a no-op update
        // also counts 1. IGNORE only skips the duplicate key here: the
        // consumer is checked above and the other columns are fixed.
        let n = sqlx::query(
            "INSERT IGNORE INTO processed_events (consumer, event_id, processed_at) VALUES (?, ?, UTC_TIMESTAMP(6))",
        )
        .bind(consumer)
        .bind(id.0)
        .execute(&mut *conn)
        .await
        .map_err(se("processed_events"))?
        .rows_affected();
        Ok(n == 1)
    }

    /// Reads the marker on `conn`. Inside a transaction this is a locking
    /// read (`FOR SHARE`), so the answer holds until commit.
    pub async fn is_processed_on(conn: &mut MySqlConnection, consumer: &str, id: EventId, lock: bool) -> Result<bool, StorageError> {
        check_consumer(consumer)?;
        let sql = if lock {
            "SELECT 1 FROM processed_events WHERE consumer = ? AND event_id = ? FOR SHARE"
        } else {
            "SELECT 1 FROM processed_events WHERE consumer = ? AND event_id = ?"
        };
        let row: Option<i32> = sqlx::query_scalar(sql)
            .bind(consumer)
            .bind(id.0)
            .fetch_optional(&mut *conn)
            .await
            .map_err(se("processed_events"))?;
        Ok(row.is_some())
    }

    async fn check(&self, consumer: &str, id: EventId) -> Result<bool, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se("processed_events"))?;
        Self::is_processed_on(&mut conn, consumer, id, false).await
    }

    async fn mark_now(&self, consumer: &str, id: EventId) -> Result<(), StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se("processed_events"))?;
        Self::claim(&mut conn, consumer, id).await.map(|_| ())
    }
}

#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl ProcessedLog for MysqlProcessedLog {
    fn is_processed<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.check(consumer, id)
    }

    /// Idempotent: marking twice is not an error.
    fn mark<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.mark_now(consumer, id)
    }
}

#[allow(clippy::manual_async_fn)]
impl ProcessedEvents for MysqlProcessedLog {
    fn is_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<bool, String>> + Send + 'a {
        async move { self.check(WEBHOOKS_CONSUMER, EventId(event_id)).await.map_err(port_error) }
    }

    fn mark_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<(), String>> + Send + 'a {
        async move { self.mark_now(WEBHOOKS_CONSUMER, EventId(event_id)).await.map_err(port_error) }
    }
}

#[derive(Clone)]
pub struct MysqlDeadLetters {
    pool: MySqlPool,
}

impl MysqlDeadLetters {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Writes a dead letter on `conn`, e.g. inside the transaction that marks
    /// the outbox row published when both tables share a database.
    pub async fn dead_letter_on(conn: &mut MySqlConnection, id: EventId, reason: &str) -> Result<(), StorageError> {
        sqlx::query("INSERT INTO outbox_dead_letters (event_id, reason, created_at) VALUES (?, ?, UTC_TIMESTAMP(6))")
            .bind(id.0)
            .bind(clip_reason(reason))
            .execute(&mut *conn)
            .await
            .map_err(se("outbox_dead_letters"))?;
        Ok(())
    }

    async fn insert(&self, id: EventId, reason: &str) -> Result<(), StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se("outbox_dead_letters"))?;
        Self::dead_letter_on(&mut conn, id, reason).await
    }
}

#[allow(clippy::manual_async_fn)]
impl DeadLetters for MysqlDeadLetters {
    fn dead_letter<'a>(&'a self, id: EventId, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.insert(id, reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumer_names() {
        assert!(check_consumer("webhooks").is_ok());
        assert!(check_consumer("").is_err());
        assert!(check_consumer(&"x".repeat(64)).is_ok());
        assert!(check_consumer(&"x".repeat(65)).is_err());
    }

    #[test]
    fn reasons_are_clipped_on_char_boundaries() {
        assert_eq!(clip_reason("short"), "short");
        let long = "é".repeat(40_000); // 80 000 bytes
        let clipped = clip_reason(&long);
        assert!(clipped.len() <= MAX_REASON_BYTES);
        assert_eq!(clipped.len(), MAX_REASON_BYTES - 1);
    }
}
