//! The reconciler's read of `ref_history` (`schemas/repositories_pushes`).
//!
//! `ref_history` belongs to `gitvault-store-mysql`, which writes it in
//! `MysqlTransactional`; that crate has no read API, so this query lives
//! here. It reads only, and the reconciler writes through
//! `MysqlTransactional` (core `Transactional`).

use std::future::Future;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::ports::PushRecord;
use gitvault_core::StorageError;
use gitvault_jobs::reconcile::HistoryLookup;
use sqlx::MySqlPool;

use crate::jobs::se;

#[derive(Clone)]
pub struct MysqlHistoryLookup {
    pool: MySqlPool,
}

impl MysqlHistoryLookup {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn lookup(&self, record: &PushRecord, since: UnixMillis) -> Result<bool, StorageError> {
        // `pushed_at` is written with UTC_TIMESTAMP(6); the bound is built in
        // UTC from epoch microseconds, independent of the session time zone.
        let row: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM ref_history \
             WHERE repository_id = ? AND ref_name = ? AND before_oid = ? AND after_oid = ? \
             AND pushed_at >= TIMESTAMPADD(MICROSECOND, ?, '1970-01-01 00:00:00') LIMIT 1",
        )
        .bind(record.repo.get())
        .bind(record.ref_name.as_str().as_bytes())
        .bind(record.before.as_str())
        .bind(record.after.as_str())
        .bind(since.0.saturating_mul(1000))
        .fetch_optional(&self.pool)
        .await
        .map_err(se("ref_history"))?;
        Ok(row.is_some())
    }
}

impl HistoryLookup for MysqlHistoryLookup {
    fn has_record<'a>(
        &'a self,
        record: &'a PushRecord,
        since: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.lookup(record, since)
    }
}
