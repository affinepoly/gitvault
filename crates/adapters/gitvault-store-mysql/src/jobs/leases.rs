//! `job_leases` and `job_attempts`.
//!
//! # Acquire
//!
//! 1. Create the missing lease rows (owner '', expiry 0). A plain read finds
//!    which rows exist, so existing rows, which another worker may hold
//!    locked, are not touched; two workers inserting the same new row
//!    serialize on its primary key for the length of one statement.
//! 2. In one transaction, `SELECT ... FOR UPDATE SKIP LOCKED` the rows (in
//!    key order). Rows locked by a concurrent acquire are skipped. Of the
//!    rows locked, take those that are expired or already ours, set owner and
//!    expiry, commit.
//!
//! A lease can only change hands inside step 2, under the row lock, so two
//! workers never both believe they hold a live lease.

use std::collections::HashSet;
use std::future::Future;
use std::time::Duration;

use gitvault_core::outbox::{EventId, UnixMillis};
use gitvault_core::StorageError;
use gitvault_jobs::clock::plus;
use gitvault_jobs::state::{AttemptStore, LeaseStore, PartitionKey, RetryState};
use sqlx::{MySqlPool, Row};

use crate::jobs::{check_owner, clip, placeholders, se};

#[derive(Clone)]
pub struct MysqlJobState {
    pool: MySqlPool,
}

impl MysqlJobState {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn acquire_now(
        &self,
        keys: &[PartitionKey],
        owner: &str,
        ttl: Duration,
        now: UnixMillis,
    ) -> Result<Vec<PartitionKey>, StorageError> {
        check_owner(owner)?;
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut sorted: Vec<&PartitionKey> = keys.iter().collect();
        sorted.sort();
        sorted.dedup();
        let list = placeholders(sorted.len());

        // 1. Missing rows.
        let sql = format!("SELECT partition_key FROM job_leases WHERE partition_key IN ({list})");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for k in &sorted {
            q = q.bind(k.as_str());
        }
        let existing: HashSet<String> =
            q.fetch_all(&self.pool).await.map_err(se("job_leases"))?.iter().map(|r| r.get("partition_key")).collect();
        for k in sorted.iter().filter(|k| !existing.contains(k.as_str())) {
            sqlx::query(
                "INSERT INTO job_leases (partition_key, owner, expires_at_ms, updated_at) \
                 VALUES (?, '', 0, UTC_TIMESTAMP(6)) ON DUPLICATE KEY UPDATE partition_key = partition_key",
            )
            .bind(k.as_str())
            .execute(&self.pool)
            .await
            .map_err(se("job_leases"))?;
        }

        // 2. Lock what nobody else is locking; take what is free.
        let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
        let sql = format!(
            "SELECT partition_key, owner, expires_at_ms FROM job_leases WHERE partition_key IN ({list}) \
             ORDER BY partition_key FOR UPDATE SKIP LOCKED"
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for k in &sorted {
            q = q.bind(k.as_str());
        }
        let rows = q.fetch_all(&mut *tx).await.map_err(se("job_leases"))?;
        let free: Vec<String> = rows
            .iter()
            .filter(|r| r.get::<String, _>("owner") == owner || r.get::<u64, _>("expires_at_ms") <= now.0)
            .map(|r| r.get("partition_key"))
            .collect();
        if !free.is_empty() {
            let sql = format!(
                "UPDATE job_leases SET owner = ?, expires_at_ms = ?, updated_at = UTC_TIMESTAMP(6) \
                 WHERE partition_key IN ({})",
                placeholders(free.len())
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(owner).bind(plus(now, ttl).0);
            for k in &free {
                q = q.bind(k.as_str());
            }
            q.execute(&mut *tx).await.map_err(se("job_leases"))?;
        }
        tx.commit().await.map_err(se("commit"))?;
        let free: HashSet<String> = free.into_iter().collect();
        Ok(keys.iter().filter(|k| free.contains(k.as_str())).cloned().collect())
    }

    async fn renew_now(&self, key: &PartitionKey, owner: &str, ttl: Duration, now: UnixMillis) -> Result<bool, StorageError> {
        let n = sqlx::query(
            "UPDATE job_leases SET expires_at_ms = ?, updated_at = UTC_TIMESTAMP(6) WHERE partition_key = ? AND owner = ?",
        )
        .bind(plus(now, ttl).0)
        .bind(key.as_str())
        .bind(owner)
        .execute(&self.pool)
        .await
        .map_err(se("job_leases"))?
        .rows_affected();
        // MySQL reports 0 affected rows when the values did not change (a
        // renew within the same millisecond); confirm by reading.
        if n == 1 {
            return Ok(true);
        }
        let held: Option<String> = sqlx::query_scalar("SELECT owner FROM job_leases WHERE partition_key = ?")
            .bind(key.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(se("job_leases"))?;
        Ok(held.as_deref() == Some(owner))
    }

    async fn release_now(&self, key: &PartitionKey, owner: &str) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE job_leases SET owner = '', expires_at_ms = 0, updated_at = UTC_TIMESTAMP(6) \
             WHERE partition_key = ? AND owner = ?",
        )
        .bind(key.as_str())
        .bind(owner)
        .execute(&self.pool)
        .await
        .map_err(se("job_leases"))?;
        Ok(())
    }

    /// Deletes free lease rows that expired before `before`. Returns the
    /// number deleted. Safe to run concurrently with workers: held rows are
    /// skipped.
    pub async fn prune(&self, before: UnixMillis) -> Result<u64, StorageError> {
        let n = sqlx::query("DELETE FROM job_leases WHERE expires_at_ms < ? AND owner = '' LIMIT 10000")
            .bind(before.0)
            .execute(&self.pool)
            .await
            .map_err(se("job_leases"))?
            .rows_affected();
        Ok(n)
    }

    async fn get_now(&self, id: EventId) -> Result<Option<RetryState>, StorageError> {
        let row = sqlx::query("SELECT attempts, next_attempt_at_ms, last_error FROM job_attempts WHERE event_id = ?")
            .bind(id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(se("job_attempts"))?;
        Ok(row.map(|r| RetryState {
            attempts: r.get("attempts"),
            next_attempt_at: UnixMillis(r.get("next_attempt_at_ms")),
            last_error: r.get("last_error"),
        }))
    }

    async fn record_now(&self, id: EventId, key: &PartitionKey, state: &RetryState) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO job_attempts (event_id, partition_key, attempts, next_attempt_at_ms, last_error, updated_at) \
             VALUES (?, ?, ?, ?, ?, UTC_TIMESTAMP(6)) \
             ON DUPLICATE KEY UPDATE attempts = VALUES(attempts), next_attempt_at_ms = VALUES(next_attempt_at_ms), \
             last_error = VALUES(last_error), updated_at = VALUES(updated_at)",
        )
        .bind(id.0)
        .bind(key.as_str())
        .bind(state.attempts)
        .bind(state.next_attempt_at.0)
        .bind(clip(&state.last_error))
        .execute(&self.pool)
        .await
        .map_err(se("job_attempts"))?;
        Ok(())
    }

    async fn clear_now(&self, id: EventId) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM job_attempts WHERE event_id = ?")
            .bind(id.0)
            .execute(&self.pool)
            .await
            .map_err(se("job_attempts"))?;
        Ok(())
    }
}

impl LeaseStore for MysqlJobState {
    fn acquire<'a>(
        &'a self,
        keys: &'a [PartitionKey],
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<PartitionKey>, StorageError>> + Send + 'a {
        self.acquire_now(keys, owner, ttl, now)
    }

    fn renew<'a>(
        &'a self,
        key: &'a PartitionKey,
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.renew_now(key, owner, ttl, now)
    }

    fn release<'a>(&'a self, key: &'a PartitionKey, owner: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.release_now(key, owner)
    }
}

impl AttemptStore for MysqlJobState {
    fn get(&self, id: EventId) -> impl Future<Output = Result<Option<RetryState>, StorageError>> + Send + '_ {
        self.get_now(id)
    }

    fn record_failure<'a>(
        &'a self,
        id: EventId,
        key: &'a PartitionKey,
        state: &'a RetryState,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.record_now(id, key, state)
    }

    fn clear(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.clear_now(id)
    }
}
