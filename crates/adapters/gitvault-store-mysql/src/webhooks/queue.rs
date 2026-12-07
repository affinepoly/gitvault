//! MySQL adapters for the delivery worker: the queue over
//! `hook_delivery_jobs` (`schemas/webhooks/0002_delivery_jobs.sql`) and
//! hook lookup over `MysqlHookStore`. Used by `gitvault-worker` and by the
//! server, whose API queues pings, test pushes and redeliveries.

use std::future::Future;
use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::StorageError;
use crate::webhooks::{ConfigCodec, MysqlHookStore};
use gitvault_webhooks::hook::Hook;
use gitvault_webhooks::payload::Envelope;
use gitvault_webhooks::queue::{DeliveryJob, DeliveryQueue, NewDelivery};
use gitvault_webhooks::worker::HookLookup;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

/// Hooks by id, with config decrypted by the store's codec.
pub struct MysqlHooks<C>(pub MysqlHookStore<C>);

impl<C: ConfigCodec> HookLookup for MysqlHooks<C> {
    fn hook(&self, id: u64) -> impl Future<Output = Result<Option<Hook>, StorageError>> + Send + '_ {
        self.0.get(id)
    }
}

/// [`DeliveryQueue`] over `hook_delivery_jobs`.
#[derive(Clone)]
pub struct MysqlDeliveryQueue {
    pool: MySqlPool,
}

impl MysqlDeliveryQueue {
    /// A queue on the `hooks` keyspace pool.
    ///
    /// # Parameters:
    /// - `pool`: the pool.
    ///
    /// # Returns
    /// The queue.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    fn err(e: sqlx::Error) -> StorageError {
        match e {
            sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) => StorageError::Unavailable,
            sqlx::Error::Database(d) if d.code().as_deref() == Some("40001") => StorageError::Deadlock,
            other => StorageError::Other(format!("hook_delivery_jobs: {other}")),
        }
    }

    fn now_ms() -> u64 {
        UnixMillis::now().0
    }

    fn job(r: &MySqlRow) -> Result<DeliveryJob, StorageError> {
        let get = |e: sqlx::Error| StorageError::Other(format!("hook_delivery_jobs row: {e}"));
        let payload: String = r.try_get("payload").map_err(get)?;
        let payload = serde_json::from_str(&payload).map_err(|_| StorageError::Other("hook_delivery_jobs.payload is not JSON".into()))?;
        let failures: u32 = r.try_get("failures").map_err(get)?;
        Ok(DeliveryJob {
            id: r.try_get("id").map_err(get)?,
            hook_id: r.try_get("hook_id").map_err(get)?,
            envelope: Envelope {
                event: r.try_get("event").map_err(get)?,
                action: r.try_get("action").map_err(get)?,
                guid: r.try_get("guid").map_err(get)?,
                payload,
            },
            redelivery: r.try_get::<bool, _>("redelivery").map_err(get)?,
            failures,
        })
    }

    async fn insert(&self, job: NewDelivery, now: UnixMillis) -> Result<u64, StorageError> {
        let dedupe = (!job.redelivery).then(|| format!("{}:{}", job.hook_id, job.envelope.guid));
        // On a duplicate first delivery, LAST_INSERT_ID(id) hands back the
        // existing row's id and nothing changes.
        let res = sqlx::query(
            "INSERT INTO hook_delivery_jobs (hook_id, guid, event, action, payload, redelivery, dedupe_key, due_at_ms, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(6)) \
             ON DUPLICATE KEY UPDATE id = LAST_INSERT_ID(id)",
        )
        .bind(job.hook_id)
        .bind(&job.envelope.guid)
        .bind(&job.envelope.event)
        .bind(&job.envelope.action)
        .bind(job.envelope.payload.to_string())
        .bind(job.redelivery)
        .bind(dedupe)
        .bind(now.0)
        .execute(&self.pool)
        .await
        .map_err(Self::err)?;
        Ok(res.last_insert_id())
    }

    async fn take(&self, owner: &str, now: UnixMillis, lease: Duration, limit: usize) -> Result<Vec<DeliveryJob>, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::err)?;
        let ids: Vec<u64> = sqlx::query_scalar(
            "SELECT id FROM hook_delivery_jobs \
             WHERE finished_at_ms = 0 AND due_at_ms <= ? AND lease_expires_at_ms <= ? \
             ORDER BY due_at_ms, id LIMIT ? FOR UPDATE SKIP LOCKED",
        )
        .bind(now.0)
        .bind(now.0)
        .bind(limit as u64)
        .fetch_all(&mut *tx)
        .await
        .map_err(Self::err)?;
        let until = now.0.saturating_add(lease.as_millis() as u64);
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            sqlx::query("UPDATE hook_delivery_jobs SET lease_owner = ?, lease_expires_at_ms = ? WHERE id = ?")
                .bind(owner)
                .bind(until)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(Self::err)?;
            let row = sqlx::query(
                "SELECT id, hook_id, guid, event, action, CAST(payload AS CHAR) AS payload, redelivery, failures \
                 FROM hook_delivery_jobs WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(Self::err)?;
            out.push(Self::job(&row)?);
        }
        tx.commit().await.map_err(Self::err)?;
        Ok(out)
    }

    async fn finish(&self, id: u64, owner: &str) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE hook_delivery_jobs SET finished_at_ms = ?, lease_owner = '', lease_expires_at_ms = 0 \
             WHERE id = ? AND lease_owner = ? AND finished_at_ms = 0",
        )
        .bind(Self::now_ms().max(1))
        .bind(id)
        .bind(owner)
        .execute(&self.pool)
        .await
        .map_err(Self::err)?;
        Ok(res.rows_affected() == 1)
    }

    async fn release(&self, id: u64, owner: &str, failures: u32, due: UnixMillis) -> Result<bool, StorageError> {
        let res = sqlx::query(
            "UPDATE hook_delivery_jobs SET failures = ?, due_at_ms = ?, lease_owner = '', lease_expires_at_ms = 0 \
             WHERE id = ? AND lease_owner = ? AND finished_at_ms = 0",
        )
        .bind(failures)
        .bind(due.0)
        .bind(id)
        .bind(owner)
        .execute(&self.pool)
        .await
        .map_err(Self::err)?;
        Ok(res.rows_affected() == 1)
    }
}

impl DeliveryQueue for MysqlDeliveryQueue {
    fn enqueue(&self, job: NewDelivery, now: UnixMillis) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        self.insert(job, now)
    }

    fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize)
        -> impl Future<Output = Result<Vec<DeliveryJob>, StorageError>> + Send + 'a {
        self.take(owner, now, lease, limit)
    }

    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.finish(id, owner)
    }

    fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.release(id, owner, failures, due)
    }
}
