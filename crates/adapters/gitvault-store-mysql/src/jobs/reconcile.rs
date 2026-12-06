//! `reconcile_queue`: the core `ReconcileQueue` (written by
//! `UpdateRefService` after a failed commit) and the jobs `ReconcileStore`
//! (worked off by the reconciler).
//!
//! `ReconcileQueue::enqueue` cannot report failure (the port returns `()`).
//! The insert is retried a few times on transient errors; if it still fails
//! the gap is logged to stderr with the repository id (no ref name, no oids:
//! fundamental 09 keeps private data out of logs) and counted in
//! `ReconcileMetrics::enqueue_failures`. The caller already returns an error
//! to the client, so the write is never reported as a success.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::ports::ReconcileQueue;
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::{RepoId, StorageError};
use gitvault_jobs::clock::plus;
use gitvault_jobs::metrics::ReconcileMetrics;
use gitvault_jobs::reconcile::{ReconcileItem, ReconcileStore};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::jobs::{check_owner, clip, placeholders, se};

const PENDING: u8 = 0;
const DONE: u8 = 1;
const DEAD: u8 = 2;

/// Inserts tried by `enqueue` before giving up.
pub const ENQUEUE_TRIES: u32 = 3;

#[derive(Clone)]
pub struct MysqlReconcileQueue {
    pool: MySqlPool,
    pub metrics: Arc<ReconcileMetrics>,
}

fn decode(row: &MySqlRow) -> Result<ReconcileItem, String> {
    let name = String::from_utf8(row.get::<Vec<u8>, _>("ref_name")).map_err(|_| "ref_name is not UTF-8".to_string())?;
    let name = RefName::new(&name).map_err(|e| format!("bad ref_name: {e}"))?;
    let oid = |col: &str| {
        let raw: String = row.get(col);
        Oid::new(&raw).ok_or_else(|| format!("bad {col}"))
    };
    let repo = RepoId::new(row.get("repository_id")).ok_or("repository_id is 0")?;
    let cmd = UpdateRef::new(repo, name, oid("expected_old_oid")?, oid("new_oid")?).map_err(|e| format!("bad update: {e}"))?;
    Ok(ReconcileItem {
        id: row.get("id"),
        cmd,
        attempts: row.get("attempts"),
        enqueued_at: UnixMillis(row.get("enqueued_at_ms")),
    })
}

impl MysqlReconcileQueue {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool, metrics: Arc::new(ReconcileMetrics::default()) }
    }

    /// Shares counters with the reconciler.
    pub fn with_metrics(pool: MySqlPool, metrics: Arc<ReconcileMetrics>) -> Self {
        Self { pool, metrics }
    }

    /// The insert behind `enqueue`, with its error. Returns the row id.
    pub async fn insert(&self, cmd: &UpdateRef, now: UnixMillis) -> Result<u64, StorageError> {
        let res = sqlx::query(
            "INSERT INTO reconcile_queue \
             (repository_id, ref_name, expected_old_oid, new_oid, enqueued_at_ms, status, attempts, next_attempt_at_ms, \
              created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, 0, 0, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
        )
        .bind(cmd.repo.get())
        .bind(cmd.name.as_str().as_bytes())
        .bind(cmd.expected_old.as_str())
        .bind(cmd.new.as_str())
        .bind(now.0)
        .bind(now.0)
        .execute(&self.pool)
        .await
        .map_err(se("reconcile_queue"))?;
        Ok(res.last_insert_id())
    }

    async fn enqueue_now(&self, cmd: &UpdateRef) {
        let mut last = None;
        for attempt in 0..ENQUEUE_TRIES {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(50 << attempt)).await;
            }
            match self.insert(cmd, UnixMillis::now()).await {
                Ok(_) => {
                    gitvault_jobs::metrics::bump(&self.metrics.enqueued);
                    return;
                }
                Err(e @ (StorageError::Unavailable | StorageError::Deadlock)) => last = Some(e),
                Err(e) => {
                    last = Some(e);
                    break;
                }
            }
        }
        gitvault_jobs::metrics::bump(&self.metrics.enqueue_failures);
        let kind = match last {
            Some(StorageError::Unavailable) => "unavailable",
            Some(StorageError::Deadlock) => "deadlock",
            Some(StorageError::Conflict { .. }) => "conflict",
            _ => "other",
        };
        eprintln!(
            "gitvault reconcile: could not queue a ref history repair for repository {} ({kind}); \
             the git write stands without a history row",
            cmd.repo.get()
        );
    }

    async fn claim_now(&self, owner: &str, limit: usize, ttl: Duration, now: UnixMillis) -> Result<Vec<ReconcileItem>, StorageError> {
        check_owner(owner)?;
        let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
        let rows = sqlx::query(
            "SELECT id, repository_id, ref_name, expected_old_oid, new_oid, attempts, enqueued_at_ms \
             FROM reconcile_queue \
             WHERE status = 0 AND next_attempt_at_ms <= ? \
               AND (lease_expires_at_ms IS NULL OR lease_expires_at_ms <= ?) \
             ORDER BY id LIMIT ? FOR UPDATE SKIP LOCKED",
        )
        .bind(now.0)
        .bind(now.0)
        .bind(limit as u64)
        .fetch_all(&mut *tx)
        .await
        .map_err(se("reconcile_queue"))?;
        let mut items = Vec::new();
        for row in &rows {
            match decode(row) {
                Ok(item) => items.push(item),
                Err(why) => {
                    // A row that cannot be read would block nobody (others
                    // skip it) but would be retried forever; park it.
                    sqlx::query(
                        "UPDATE reconcile_queue SET status = 2, last_error = ?, updated_at = UTC_TIMESTAMP(6) WHERE id = ?",
                    )
                    .bind(format!("undecodable row: {why}"))
                    .bind(row.get::<u64, _>("id"))
                    .execute(&mut *tx)
                    .await
                    .map_err(se("reconcile_queue"))?;
                }
            }
        }
        if !items.is_empty() {
            let sql = format!(
                "UPDATE reconcile_queue SET lease_owner = ?, lease_expires_at_ms = ?, updated_at = UTC_TIMESTAMP(6) \
                 WHERE id IN ({})",
                placeholders(items.len())
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(owner).bind(plus(now, ttl).0);
            for item in &items {
                q = q.bind(item.id);
            }
            q.execute(&mut *tx).await.map_err(se("reconcile_queue"))?;
        }
        tx.commit().await.map_err(se("commit"))?;
        Ok(items)
    }

    /// Runs an update guarded by the lease; `Conflict` if `owner` lost it.
    async fn owned_update(&self, sql: &'static str, binds: Binds<'_>, id: u64, owner: &str) -> Result<(), StorageError> {
        let mut q = sqlx::query(sql);
        q = match binds {
            Binds::Finish(status, text) => q.bind(status).bind(clip(text)),
            Binds::Retry(attempts, next, err) => q.bind(attempts).bind(next.0).bind(clip(err)),
        };
        let n = q.bind(id).bind(owner).execute(&self.pool).await.map_err(se("reconcile_queue"))?.rows_affected();
        if n == 0 {
            return Err(StorageError::Conflict { table: "reconcile_queue" });
        }
        Ok(())
    }
}

enum Binds<'a> {
    Finish(u8, &'a str),
    Retry(u32, UnixMillis, &'a str),
}

const FINISH_OUTCOME: &str = "UPDATE reconcile_queue SET status = ?, outcome = ?, lease_owner = NULL, lease_expires_at_ms = NULL, \
     updated_at = UTC_TIMESTAMP(6) WHERE id = ? AND lease_owner = ? AND status = 0";
const FINISH_ERROR: &str = "UPDATE reconcile_queue SET status = ?, last_error = ?, lease_owner = NULL, lease_expires_at_ms = NULL, \
     updated_at = UTC_TIMESTAMP(6) WHERE id = ? AND lease_owner = ? AND status = 0";
const RETRY: &str = "UPDATE reconcile_queue SET attempts = ?, next_attempt_at_ms = ?, last_error = ?, lease_owner = NULL, \
     lease_expires_at_ms = NULL, updated_at = UTC_TIMESTAMP(6) WHERE id = ? AND lease_owner = ? AND status = 0";

const _: () = assert!(PENDING == 0 && DONE == 1 && DEAD == 2);

impl ReconcileQueue for MysqlReconcileQueue {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        self.enqueue_now(cmd)
    }
}

impl ReconcileStore for MysqlReconcileQueue {
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        limit: usize,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<ReconcileItem>, StorageError>> + Send + 'a {
        self.claim_now(owner, limit, ttl, now)
    }

    fn complete<'a>(&'a self, id: u64, owner: &'a str, outcome: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.owned_update(FINISH_OUTCOME, Binds::Finish(DONE, outcome), id, owner)
    }

    fn retry_later<'a>(
        &'a self,
        id: u64,
        owner: &'a str,
        attempts: u32,
        next_attempt_at: UnixMillis,
        error: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.owned_update(RETRY, Binds::Retry(attempts, next_attempt_at, error), id, owner)
    }

    fn dead<'a>(&'a self, id: u64, owner: &'a str, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.owned_update(FINISH_ERROR, Binds::Finish(DEAD, reason), id, owner)
    }
}
