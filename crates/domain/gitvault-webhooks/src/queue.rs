//! The delivery queue: deliveries waiting to be sent, with leases and
//! retry times.
//!
//! The outbox consumer, pings and redeliveries put a [`NewDelivery`] on the
//! queue; the [`crate::worker::DeliveryWorker`] claims due jobs under a
//! lease, sends them and either completes them or schedules a retry. A
//! job carries the hook id and the envelope (event, guid, payload), never
//! the hook's secret or URL: the worker loads the hook's current config
//! when it sends, so a rotated secret or a changed URL applies, and a
//! deleted hook receives nothing.
//!
//! Leases: a claimed job is invisible to other workers until its lease
//! expires, so several worker processes can share one queue. A worker
//! that dies mid-send leaves the job to be claimed again after the lease
//! (at-least-once; receivers deduplicate by `X-GitVault-Delivery`).
//! `complete` and `retry` only succeed for the lease owner, so a worker
//! whose lease ran out cannot overwrite the job's newer state.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::StorageError;

use crate::payload::Envelope;

/// A delivery to queue.
#[derive(Clone, Debug, PartialEq)]
pub struct NewDelivery {
    /// The hook to deliver to.
    pub hook_id: u64,
    /// What to deliver.
    pub envelope: Envelope,
    /// A redelivery of a recorded delivery (`X-GitVault-Delivery` reused,
    /// flagged in the log).
    pub redelivery: bool,
}

/// A queued delivery as claimed by a worker.
#[derive(Clone, Debug, PartialEq)]
pub struct DeliveryJob {
    /// Queue id.
    pub id: u64,
    /// The hook to deliver to.
    pub hook_id: u64,
    /// What to deliver.
    pub envelope: Envelope,
    /// Whether this is a redelivery.
    pub redelivery: bool,
    /// Failed attempts so far.
    pub failures: u32,
}

/// Queue persistence.
pub trait DeliveryQueue: Send + Sync {
    /// Adds a delivery, due now.
    ///
    /// # Parameters:
    /// - `job`: the delivery.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The queue id. A first delivery (not a redelivery) of a `(hook,
    /// guid)` pair already queued returns the existing id and queues
    /// nothing, so a consumer that runs twice does not send twice.
    ///
    /// # Errors
    /// On storage failure.
    fn enqueue(&self, job: NewDelivery, now: UnixMillis) -> impl Future<Output = Result<u64, StorageError>> + Send + '_;

    /// Claims due jobs that no live lease holds.
    ///
    /// # Parameters:
    /// - `owner`: the claiming worker's id.
    /// - `now`: the current time.
    /// - `lease`: how long the claim lasts.
    /// - `limit`: at most this many jobs.
    ///
    /// # Returns
    /// The claimed jobs, oldest due first.
    ///
    /// # Errors
    /// On storage failure.
    fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize)
        -> impl Future<Output = Result<Vec<DeliveryJob>, StorageError>> + Send + 'a;

    /// Removes a job that is done (sent, or given up).
    ///
    /// # Parameters:
    /// - `id`: the queue id.
    /// - `owner`: the worker that claimed it.
    ///
    /// # Returns
    /// `false` when the lease is no longer this owner's.
    ///
    /// # Errors
    /// On storage failure.
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Releases a job for another attempt later.
    ///
    /// # Parameters:
    /// - `id`: the queue id.
    /// - `owner`: the worker that claimed it.
    /// - `failures`: failed attempts so far, including this one.
    /// - `due`: when it may be claimed again.
    ///
    /// # Returns
    /// `false` when the lease is no longer this owner's.
    ///
    /// # Errors
    /// On storage failure.
    fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

impl<T: DeliveryQueue> DeliveryQueue for std::sync::Arc<T> {
    fn enqueue(&self, job: NewDelivery, now: UnixMillis) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        (**self).enqueue(job, now)
    }
    fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize)
        -> impl Future<Output = Result<Vec<DeliveryJob>, StorageError>> + Send + 'a {
        (**self).claim(owner, now, lease, limit)
    }
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).complete(id, owner)
    }
    fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).retry(id, owner, failures, due)
    }
}

#[derive(Clone, Debug)]
struct Row {
    job: DeliveryJob,
    due: UnixMillis,
    lease: Option<(String, UnixMillis)>,
}

#[derive(Default)]
struct MemState {
    next: u64,
    rows: BTreeMap<u64, Row>,
    /// `(hook, guid)` of first deliveries ever queued.
    seen: HashSet<(u64, String)>,
}

/// In-memory [`DeliveryQueue`].
#[derive(Default)]
pub struct MemDeliveryQueue {
    state: Mutex<MemState>,
}

impl MemDeliveryQueue {
    /// Jobs not completed yet.
    ///
    /// # Returns
    /// Their number.
    pub fn len(&self) -> usize {
        self.state.lock().unwrap().rows.len()
    }

    /// Whether no job is queued.
    ///
    /// # Returns
    /// `true` when empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The earliest due time of an unleased job, for schedulers.
    ///
    /// # Returns
    /// The time, or `None` when nothing waits.
    pub fn next_due(&self) -> Option<UnixMillis> {
        self.state.lock().unwrap().rows.values().filter(|r| r.lease.is_none()).map(|r| r.due).min()
    }
}

impl DeliveryQueue for MemDeliveryQueue {
    fn enqueue(&self, job: NewDelivery, now: UnixMillis) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if !job.redelivery {
            let key = (job.hook_id, job.envelope.guid.clone());
            if !s.seen.insert(key) {
                let existing = s
                    .rows
                    .values()
                    .find(|r| !r.job.redelivery && r.job.hook_id == job.hook_id && r.job.envelope.guid == job.envelope.guid)
                    .map(|r| r.job.id)
                    .unwrap_or(0);
                return std::future::ready(Ok(existing));
            }
        }
        s.next += 1;
        let id = s.next;
        let row = Row {
            job: DeliveryJob { id, hook_id: job.hook_id, envelope: job.envelope, redelivery: job.redelivery, failures: 0 },
            due: now,
            lease: None,
        };
        s.rows.insert(id, row);
        std::future::ready(Ok(id))
    }

    fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize)
        -> impl Future<Output = Result<Vec<DeliveryJob>, StorageError>> + Send + 'a {
        let mut s = self.state.lock().unwrap();
        let mut due: Vec<(UnixMillis, u64)> = s
            .rows
            .values()
            .filter(|r| r.due <= now && r.lease.as_ref().is_none_or(|(_, until)| *until <= now))
            .map(|r| (r.due, r.job.id))
            .collect();
        due.sort();
        let until = UnixMillis(now.0.saturating_add(lease.as_millis() as u64));
        let mut out = Vec::new();
        for (_, id) in due.into_iter().take(limit) {
            let row = s.rows.get_mut(&id).expect("listed above");
            row.lease = Some((owner.to_owned(), until));
            out.push(row.job.clone());
        }
        std::future::ready(Ok(out))
    }

    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let mut s = self.state.lock().unwrap();
        let mine = s.rows.get(&id).is_some_and(|r| r.lease.as_ref().is_some_and(|(o, _)| o == owner));
        if mine {
            s.rows.remove(&id);
        }
        std::future::ready(Ok(mine))
    }

    fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let mut s = self.state.lock().unwrap();
        let ok = match s.rows.get_mut(&id) {
            Some(r) if r.lease.as_ref().is_some_and(|(o, _)| o == owner) => {
                r.lease = None;
                r.due = due;
                r.job.failures = failures;
                true
            }
            _ => false,
        };
        std::future::ready(Ok(ok))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job(hook: u64, guid: &str, redelivery: bool) -> NewDelivery {
        NewDelivery {
            hook_id: hook,
            envelope: Envelope { event: "push".into(), action: None, guid: guid.into(), payload: json!({}) },
            redelivery,
        }
    }

    #[tokio::test]
    async fn leases_keep_two_workers_apart_and_expire() {
        let q = MemDeliveryQueue::default();
        let t = UnixMillis(1_000);
        q.enqueue(job(1, "g1", false), t).await.unwrap();
        q.enqueue(job(2, "g1", false), t).await.unwrap();
        let lease = Duration::from_secs(30);
        let w1 = q.claim("w1", t, lease, 1).await.unwrap();
        let w2 = q.claim("w2", t, lease, 10).await.unwrap();
        assert_eq!(w1.len() + w2.len(), 2);
        assert_ne!(w1[0].id, w2[0].id);
        assert!(q.claim("w3", t, lease, 10).await.unwrap().is_empty());
        assert!(q.complete(w2[0].id, "w2").await.unwrap());
        // w1 dies; after the lease w3 takes its job, and w1 can no longer finish it.
        let later = UnixMillis(t.0 + 30_000);
        let w3 = q.claim("w3", later, lease, 10).await.unwrap();
        assert_eq!(w3.iter().map(|j| j.id).collect::<Vec<_>>(), [w1[0].id]);
        assert!(!q.complete(w1[0].id, "w1").await.unwrap());
        assert!(q.complete(w3[0].id, "w3").await.unwrap());
        assert!(q.is_empty());
    }

    #[tokio::test]
    async fn retries_wait_and_first_deliveries_dedupe() {
        let q = MemDeliveryQueue::default();
        let t = UnixMillis(0);
        let id = q.enqueue(job(1, "g", false), t).await.unwrap();
        assert_eq!(q.enqueue(job(1, "g", false), t).await.unwrap(), id);
        let r = q.enqueue(job(1, "g", true), t).await.unwrap();
        assert_ne!(r, id, "redeliveries always queue");
        let claimed = q.claim("w", t, Duration::from_secs(5), 10).await.unwrap();
        assert_eq!(claimed.len(), 2);
        assert!(q.complete(r, "w").await.unwrap());
        assert!(q.retry(id, "w", 1, UnixMillis(10_000)).await.unwrap());
        assert!(!q.retry(id, "other", 2, UnixMillis(0)).await.unwrap());
        assert!(q.claim("w", UnixMillis(9_999), Duration::from_secs(5), 10).await.unwrap().is_empty());
        let again = q.claim("w", UnixMillis(10_000), Duration::from_secs(5), 10).await.unwrap();
        assert_eq!((again[0].id, again[0].failures), (id, 1));
        // Completed first deliveries stay deduplicated.
        assert!(q.complete(id, "w").await.unwrap());
        q.enqueue(job(1, "g", false), t).await.unwrap();
        assert!(q.is_empty());
    }
}
