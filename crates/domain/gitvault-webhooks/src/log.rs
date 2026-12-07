//! An in-memory delivery log, for the development server and tests.

use std::future::Future;
use std::sync::Mutex;

use crate::consumer::DeliveryLog;
use crate::delivery::DeliveryRecord;
use crate::payload::Envelope;

/// One logged attempt.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedDelivery {
    /// Log id (ascending).
    pub id: u64,
    /// Unix seconds when it was recorded.
    pub delivered_at: i64,
    /// The envelope, for redelivery.
    pub envelope: Envelope,
    /// The request and response.
    pub record: DeliveryRecord,
}

/// In-memory [`DeliveryLog`]; one row per attempt, appended.
#[derive(Default)]
pub struct MemDeliveryLog {
    rows: Mutex<Vec<LoggedDelivery>>,
}

impl MemDeliveryLog {
    /// Every row of a hook, newest first.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook.
    ///
    /// # Returns
    /// The rows.
    pub fn for_hook(&self, hook_id: u64) -> Vec<LoggedDelivery> {
        let mut v: Vec<_> = self.rows.lock().unwrap().iter().filter(|r| r.record.hook_id == hook_id).cloned().collect();
        v.reverse();
        v
    }

    /// One row, only if it belongs to the hook.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook.
    /// - `id`: the log id.
    ///
    /// # Returns
    /// The row.
    pub fn get(&self, hook_id: u64, id: u64) -> Option<LoggedDelivery> {
        self.rows.lock().unwrap().iter().find(|r| r.id == id && r.record.hook_id == hook_id).cloned()
    }

    /// Every row, oldest first.
    ///
    /// # Returns
    /// The rows.
    pub fn all(&self) -> Vec<LoggedDelivery> {
        self.rows.lock().unwrap().clone()
    }
}

impl DeliveryLog for MemDeliveryLog {
    fn record<'a>(&'a self, envelope: &'a Envelope, record: &'a DeliveryRecord) -> impl Future<Output = Result<(), String>> + Send + 'a {
        let mut rows = self.rows.lock().unwrap();
        let id = rows.last().map_or(1, |r| r.id + 1);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        rows.push(LoggedDelivery { id, delivered_at: now, envelope: envelope.clone(), record: record.clone() });
        std::future::ready(Ok(()))
    }
}

impl<T: DeliveryLog + Sync> DeliveryLog for std::sync::Arc<T> {
    fn record<'a>(&'a self, envelope: &'a Envelope, record: &'a DeliveryRecord) -> impl Future<Output = Result<(), String>> + Send + 'a {
        (**self).record(envelope, record)
    }
}
