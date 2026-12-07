//! `DeliveryLog` over `hook_deliveries`.
//!
//! NEW table, not legacy: Hookshot, an external service, owned delivery
//! records (`Hookshot::Delivery`, hookshot/delivery.rb:53-124). One row per
//! attempt, appended; nothing is updated. A re-send after a crash (see
//! `gitvault_webhooks::consumer`) appends a second row with the same guid.
//!
//! | `DeliveryRecord` / `Envelope` | Column |
//! |---|---|
//! | `guid`, `hook_id`, `event`, `action`, `redelivery`, `url`, `status_code`, `status` | same names |
//! | `request_headers`, `response_headers` | JSON array of `[name, value]` |
//! | `request_body`, `response_body`, `response_truncated` | same names (mediumblob) |
//! | `duration` | `duration_us` (microseconds) |
//! | `Envelope.payload` | `payload` (JSON), for redelivery |

use std::future::Future;
use std::time::Duration;

use gitvault_core::StorageError;
use gitvault_webhooks::consumer::DeliveryLog;
use gitvault_webhooks::delivery::DeliveryRecord;
use gitvault_webhooks::log::LoggedDelivery;
use gitvault_webhooks::payload::Envelope;
use serde_json::Value;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::webhooks::{bad_data, map_error, port_error};

/// The `hook_deliveries` row for one attempt (without `id`, `delivered_at`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryRow {
    pub hook_id: u64,
    pub guid: String,
    pub event: String,
    pub action: Option<String>,
    pub redelivery: bool,
    pub url: String,
    pub status_code: u16,
    pub status: String,
    pub payload: String,
    pub request_headers: String,
    pub request_body: Vec<u8>,
    pub response_headers: String,
    pub response_body: Vec<u8>,
    pub response_truncated: bool,
    pub duration_us: u64,
}

fn headers_json(h: &[(String, String)]) -> String {
    Value::Array(h.iter().map(|(k, v)| Value::Array(vec![Value::from(k.as_str()), Value::from(v.as_str())])).collect())
        .to_string()
}

fn headers_from_json(raw: &str) -> Result<Vec<(String, String)>, StorageError> {
    let bad = || bad_data(format!("hook_deliveries headers are not [[name, value], ...]: {raw:.80}"));
    let v: Value = serde_json::from_str(raw).map_err(|_| bad())?;
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|pair| match pair.as_array().map(Vec::as_slice) {
            Some([Value::String(k), Value::String(v)]) => Ok((k.clone(), v.clone())),
            _ => Err(bad()),
        })
        .collect()
}

/// Record + envelope -> row.
pub fn delivery_row(envelope: &Envelope, r: &DeliveryRecord) -> DeliveryRow {
    DeliveryRow {
        hook_id: r.hook_id,
        guid: r.guid.clone(),
        event: r.event.clone(),
        action: r.action.clone(),
        redelivery: r.redelivery,
        url: r.url.clone(),
        status_code: r.status_code,
        status: r.status.clone(),
        payload: envelope.payload.to_string(),
        request_headers: headers_json(&r.request_headers),
        request_body: r.request_body.clone(),
        response_headers: headers_json(&r.response_headers),
        response_body: r.response_body.clone(),
        response_truncated: r.response_truncated,
        duration_us: u64::try_from(r.duration.as_micros()).unwrap_or(u64::MAX),
    }
}

/// Row -> envelope + record.
pub fn delivery_from_row(row: DeliveryRow) -> Result<(Envelope, DeliveryRecord), StorageError> {
    let payload: Value = serde_json::from_str(&row.payload).map_err(|e| bad_data(format!("hook_deliveries.payload: {e}")))?;
    let envelope = Envelope { event: row.event.clone(), action: row.action.clone(), guid: row.guid.clone(), payload };
    let record = DeliveryRecord {
        guid: row.guid,
        hook_id: row.hook_id,
        event: row.event,
        action: row.action,
        redelivery: row.redelivery,
        url: row.url,
        status_code: row.status_code,
        status: row.status,
        request_headers: headers_from_json(&row.request_headers)?,
        request_body: row.request_body,
        response_headers: headers_from_json(&row.response_headers)?,
        response_body: row.response_body,
        response_truncated: row.response_truncated,
        duration: Duration::from_micros(row.duration_us),
    };
    Ok((envelope, record))
}

fn read_row(r: &MySqlRow) -> Result<DeliveryRow, sqlx::Error> {
    Ok(DeliveryRow {
        hook_id: r.try_get("hook_id")?,
        guid: r.try_get("guid")?,
        event: r.try_get("event")?,
        action: r.try_get("action")?,
        redelivery: r.try_get("redelivery")?,
        url: r.try_get("url")?,
        status_code: r.try_get("status_code")?,
        status: r.try_get("status")?,
        payload: r.try_get("payload")?,
        request_headers: r.try_get("request_headers")?,
        request_body: r.try_get("request_body")?,
        response_headers: r.try_get("response_headers")?,
        response_body: r.try_get("response_body")?,
        response_truncated: r.try_get("response_truncated")?,
        duration_us: r.try_get("duration_us")?,
    })
}

const COLUMNS: &str = "hook_id, guid, event, action, redelivery, url, status_code, status, \
    CAST(payload AS CHAR) AS payload, CAST(request_headers AS CHAR) AS request_headers, request_body, \
    CAST(response_headers AS CHAR) AS response_headers, response_body, response_truncated, duration_us";

/// `delivered_at` in Unix seconds (the column holds UTC).
const DELIVERED_AT: &str = "TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', delivered_at) AS delivered_s";

/// Which attempts a page lists, by HTTP status (`?status=` of the
/// deliveries endpoint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every attempt.
    Any,
    /// A 2xx response.
    Success,
    /// Anything else, including no response (status 0).
    Failure,
}

impl Outcome {
    /// The SQL condition (constants only).
    fn condition(self) -> &'static str {
        match self {
            Outcome::Any => "",
            Outcome::Success => " AND status_code BETWEEN 200 AND 299",
            Outcome::Failure => " AND NOT (status_code BETWEEN 200 AND 299)",
        }
    }
}

#[derive(Clone)]
pub struct MysqlDeliveryLog {
    pool: MySqlPool,
}

impl MysqlDeliveryLog {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn insert(&self, envelope: &Envelope, record: &DeliveryRecord) -> Result<u64, StorageError> {
        let r = delivery_row(envelope, record);
        let res = sqlx::query(
            "INSERT INTO hook_deliveries (hook_id, guid, event, action, redelivery, url, status_code, status, payload, \
             request_headers, request_body, response_headers, response_body, response_truncated, duration_us, delivered_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(6))",
        )
        .bind(r.hook_id)
        .bind(&r.guid)
        .bind(&r.event)
        .bind(&r.action)
        .bind(r.redelivery)
        .bind(&r.url)
        .bind(r.status_code)
        .bind(&r.status)
        .bind(&r.payload)
        .bind(&r.request_headers)
        .bind(&r.request_body)
        .bind(&r.response_headers)
        .bind(&r.response_body)
        .bind(r.response_truncated)
        .bind(r.duration_us)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "hook_deliveries"))?;
        Ok(res.last_insert_id())
    }

    /// Newest attempts first, for listing and redelivery.
    pub async fn for_hook(&self, hook_id: u64, limit: u32) -> Result<Vec<(Envelope, DeliveryRecord)>, StorageError> {
        let sql = format!("SELECT {COLUMNS} FROM hook_deliveries WHERE hook_id = ? ORDER BY id DESC LIMIT ?");
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(hook_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "hook_deliveries"))?;
        rows.iter()
            .map(|r| read_row(r).map_err(|e| map_error(&e, "hook_deliveries")).and_then(delivery_from_row))
            .collect()
    }
}

impl MysqlDeliveryLog {
    /// Reads one row with its id and time.
    fn logged(r: &MySqlRow) -> Result<LoggedDelivery, StorageError> {
        let id: u64 = r.try_get("id").map_err(|e| map_error(&e, "hook_deliveries"))?;
        let delivered_at: i64 = r.try_get("delivered_s").map_err(|e| map_error(&e, "hook_deliveries"))?;
        let (envelope, record) = read_row(r).map_err(|e| map_error(&e, "hook_deliveries")).and_then(delivery_from_row)?;
        Ok(LoggedDelivery { id, delivered_at, envelope, record })
    }

    /// One page of a hook's attempts, newest first.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook.
    /// - `outcome`: which attempts.
    /// - `offset`: rows to skip.
    /// - `limit`: rows to return.
    ///
    /// # Returns
    /// Ok() and the page plus whether more rows follow on success, Err()
    /// otherwise.
    ///
    /// # Errors
    /// When the table cannot be read or a row does not decode.
    pub async fn page(&self, hook_id: u64, outcome: Outcome, offset: u64, limit: u64) -> Result<(Vec<LoggedDelivery>, bool), StorageError> {
        // Built from constants only.
        let sql = format!(
            "SELECT id, {DELIVERED_AT}, {COLUMNS} FROM hook_deliveries WHERE hook_id = ?{} ORDER BY id DESC LIMIT ? OFFSET ?",
            outcome.condition()
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(hook_id)
            .bind(limit.saturating_add(1))
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "hook_deliveries"))?;
        let more = rows.len() as u64 > limit;
        let page = rows.iter().take(limit as usize).map(Self::logged).collect::<Result<_, _>>()?;
        Ok((page, more))
    }

    /// One attempt, only if it belongs to the hook.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook.
    /// - `id`: the attempt id.
    ///
    /// # Returns
    /// Ok() and the attempt, if any, on success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read or the row does not decode.
    pub async fn find(&self, hook_id: u64, id: u64) -> Result<Option<LoggedDelivery>, StorageError> {
        let sql = format!("SELECT id, {DELIVERED_AT}, {COLUMNS} FROM hook_deliveries WHERE id = ? AND hook_id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(hook_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "hook_deliveries"))?;
        row.as_ref().map(Self::logged).transpose()
    }

    /// The latest attempt's status code and message per hook
    /// (`Hook::StatusLoader`, hook/status_loader.rb:33).
    ///
    /// # Parameters:
    /// - `hook_ids`: the hooks.
    ///
    /// # Returns
    /// Ok() and `(status_code, status)` by hook id (hooks without an
    /// attempt are absent) on success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read.
    pub async fn last_statuses(&self, hook_ids: &[u64]) -> Result<std::collections::BTreeMap<u64, (u16, String)>, StorageError> {
        let mut out = std::collections::BTreeMap::new();
        for &hook_id in hook_ids {
            let row: Option<(u16, String)> =
                sqlx::query_as("SELECT status_code, status FROM hook_deliveries WHERE hook_id = ? ORDER BY id DESC LIMIT 1")
                    .bind(hook_id)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(|e| map_error(&e, "hook_deliveries"))?;
            if let Some(r) = row {
                out.insert(hook_id, r);
            }
        }
        Ok(out)
    }

    /// The envelope of the latest push delivered for a repository, for
    /// test pushes (`send_test_webhook`).
    ///
    /// # Parameters:
    /// - `repository_id`: the repository (`payload.repository.id`).
    ///
    /// # Note
    /// Scans the repository's push attempts: test pushes are rare.
    ///
    /// # Returns
    /// Ok() and the envelope, if any push was delivered, on success, Err()
    /// otherwise.
    ///
    /// # Errors
    /// When the table cannot be read or the row does not decode.
    pub async fn latest_push(&self, repository_id: u64) -> Result<Option<Envelope>, StorageError> {
        let sql = format!(
            "SELECT id, {DELIVERED_AT}, {COLUMNS} FROM hook_deliveries \
             WHERE event = 'push' AND JSON_EXTRACT(payload, '$.repository.id') = ? ORDER BY id DESC LIMIT 1"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repository_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "hook_deliveries"))?;
        Ok(row.as_ref().map(Self::logged).transpose()?.map(|d| d.envelope))
    }
}

#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl DeliveryLog for MysqlDeliveryLog {
    fn record<'a>(&'a self, envelope: &'a Envelope, record: &'a DeliveryRecord) -> impl Future<Output = Result<(), String>> + Send + 'a {
        async move { self.insert(envelope, record).await.map(|_| ()).map_err(port_error) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Envelope, DeliveryRecord) {
        let env = Envelope {
            event: "push".into(),
            action: None,
            guid: "g-1".into(),
            payload: serde_json::json!({"ref": "refs/heads/main"}),
        };
        let rec = DeliveryRecord {
            guid: "g-1".into(),
            hook_id: 9,
            event: "push".into(),
            action: None,
            redelivery: false,
            url: "https://x.test/h".into(),
            status_code: 202,
            status: "OK".into(),
            request_headers: vec![("X-GitVault-Event".into(), "push".into()), ("X-A".into(), "1".into())],
            request_body: b"{}".to_vec(),
            response_headers: vec![],
            response_body: b"ok".to_vec(),
            response_truncated: false,
            duration: Duration::from_micros(1234),
        };
        (env, rec)
    }

    #[test]
    fn round_trips() {
        let (env, rec) = sample();
        let row = delivery_row(&env, &rec);
        assert_eq!(row.request_headers, r#"[["X-GitVault-Event","push"],["X-A","1"]]"#);
        assert_eq!(row.duration_us, 1234);
        assert_eq!(delivery_from_row(row).unwrap(), (env, rec));
    }

    #[test]
    fn bad_headers_are_errors() {
        let (env, rec) = sample();
        let mut row = delivery_row(&env, &rec);
        row.response_headers = r#"{"a":"b"}"#.into();
        assert!(delivery_from_row(row).is_err());
    }
}
