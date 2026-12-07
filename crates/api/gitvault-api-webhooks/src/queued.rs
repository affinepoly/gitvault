//! Adapters from the API ports to the delivery queue and log of
//! `gitvault_webhooks`: [`QueueDispatcher`] puts pings, test pushes and
//! redeliveries on a [`DeliveryQueue`] for the delivery worker, and
//! [`LogDeliveries`] serves the delivery endpoints from a
//! [`MemDeliveryLog`].

use std::future::Future;
use std::sync::Arc;

use gitvault_core::outbox::UnixMillis;
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::log::{LoggedDelivery, MemDeliveryLog};
use gitvault_webhooks::payload::Envelope;
use gitvault_webhooks::queue::{DeliveryQueue, NewDelivery};

use crate::{Delivery, DeliveryError, DeliveryPage, DeliveryQuery, DeliveryStore, HookDispatcher, StoredHook};

/// The delivery log's record of pushes, for test pushes.
pub trait PushHistory: Send + Sync {
    /// The envelope of the latest push delivered for a repository.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository (`payload.repository.id`).
    ///
    /// # Returns
    /// The envelope, or `None` when no push was delivered or the log
    /// cannot be read (a test push then sends nothing).
    fn latest_push(&self, repository_id: u64) -> impl Future<Output = Option<Envelope>> + Send + '_;
}

impl PushHistory for Arc<MemDeliveryLog> {
    fn latest_push(&self, repository_id: u64) -> impl Future<Output = Option<Envelope>> + Send + '_ {
        let latest = self
            .all()
            .into_iter()
            .rev()
            .find(|d| d.envelope.event == "push" && d.envelope.payload["repository"]["id"] == repository_id)
            .map(|d| d.envelope);
        std::future::ready(latest)
    }
}

/// Queues hook events for the delivery worker.
pub struct QueueDispatcher<Q, L = Arc<MemDeliveryLog>> {
    /// The queue.
    pub queue: Q,
    /// The log, to find the latest push for test pushes.
    pub log: L,
}

impl<Q: DeliveryQueue, L: PushHistory> QueueDispatcher<Q, L> {
    /// A fresh delivery GUID (UUID v4 shape, from the OS random source).
    fn guid() -> String {
        let mut b = [0u8; 16];
        if getrandom::fill(&mut b).is_err() {
            let n = UnixMillis::now().0.to_be_bytes();
            b[..8].copy_from_slice(&n);
        }
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let h = |r: std::ops::Range<usize>| b[r].iter().map(|x| format!("{x:02x}")).collect::<String>();
        format!("{}-{}-{}-{}-{}", h(0..4), h(4..6), h(6..8), h(8..10), h(10..16))
    }

    async fn queue(&self, hook: &StoredHook, envelope: Envelope, redelivery: bool) {
        // Legacy answers before anything is sent and ignores enqueue
        // failures the same way (the API result does not depend on it).
        let _ = self.queue.enqueue(NewDelivery { hook_id: hook.id(), envelope, redelivery }, UnixMillis::now()).await;
    }
}

impl<Q: DeliveryQueue, L: PushHistory> HookDispatcher for QueueDispatcher<Q, L> {
    fn ping<'a>(&'a self, hook: &'a StoredHook, payload: serde_json::Value) -> impl Future<Output = ()> + Send + 'a {
        let envelope = Envelope { event: "ping".into(), action: None, guid: Self::guid(), payload };
        self.queue(hook, envelope, false)
    }

    #[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
    fn test_push<'a>(&'a self, hook: &'a StoredHook) -> impl Future<Output = ()> + Send + 'a {
        async move {
            // `send_test_webhook`: the latest push of the repository, to this
            // hook only. The log is the record of pushes here; with none, there
            // is nothing to send.
            if hook.hook.target.kind != TargetKind::Repository {
                return;
            }
            if let Some(latest) = self.log.latest_push(hook.hook.target.id).await {
                let envelope = Envelope { guid: Self::guid(), ..latest };
                self.queue(hook, envelope, false).await;
            }
        }
    }

    fn redeliver<'a>(&'a self, hook: &'a StoredHook, delivery: &'a Delivery) -> impl Future<Output = ()> + Send + 'a {
        let envelope = Envelope {
            event: delivery.event.clone(),
            action: delivery.action.clone(),
            guid: delivery.guid.clone(),
            payload: delivery.request_payload.clone(),
        };
        self.queue(hook, envelope, true)
    }
}

/// The delivery endpoints over the in-memory log. Cursors are `c<offset>`.
pub struct LogDeliveries {
    /// The log.
    pub log: Arc<MemDeliveryLog>,
}

impl LogDeliveries {
    /// The API delivery for a log row (Hookshot's delivery body).
    ///
    /// # Parameters:
    /// - `row`: the logged attempt.
    ///
    /// # Returns
    /// The delivery.
    pub fn delivery(row: &LoggedDelivery) -> Delivery {
        let r = &row.record;
        let repository_id = row.envelope.payload["repository"]["id"].as_u64();
        Delivery {
            id: row.id,
            guid: r.guid.clone(),
            delivered_at: row.delivered_at,
            redelivery: r.redelivery,
            duration: r.duration.as_secs_f64(),
            status: r.status.clone(),
            status_code: r.status_code,
            event: r.event.clone(),
            action: r.action.clone(),
            installation_id: None,
            repository_id,
            throttled_at: None,
            url: r.url.clone(),
            request_headers: r.request_headers.clone(),
            request_payload: row.envelope.payload.clone(),
            response_headers: r.response_headers.clone(),
            response_payload: (r.status_code != 0).then(|| String::from_utf8_lossy(&r.response_body).into_owned()),
        }
    }
}

impl DeliveryStore for LogDeliveries {
    fn list<'a>(&'a self, hook_id: u64, q: &'a DeliveryQuery) -> impl Future<Output = Result<DeliveryPage, DeliveryError>> + Send + 'a {
        let all: Vec<Delivery> = self
            .log
            .for_hook(hook_id)
            .iter()
            .map(Self::delivery)
            .filter(|d| match q.status.as_deref() {
                Some("success") => (200..300).contains(&d.status_code),
                Some("failure") => !(200..300).contains(&d.status_code),
                _ => true,
            })
            .collect();
        let start: usize = q.cursor.as_deref().and_then(|c| c.strip_prefix('c')).and_then(|c| c.parse().ok()).unwrap_or(0);
        let limit = q.limit.max(1) as usize;
        let page = all.iter().skip(start).take(limit).cloned().collect();
        let next = (start + limit < all.len()).then(|| format!("c{}", start + limit));
        let prev = (start > 0).then(|| format!("c{}", start.saturating_sub(limit)));
        std::future::ready(Ok(DeliveryPage { deliveries: page, next_cursor: next, prev_cursor: prev }))
    }

    fn get(&self, hook_id: u64, delivery_id: u64) -> impl Future<Output = Result<Option<Delivery>, DeliveryError>> + Send + '_ {
        std::future::ready(Ok(self.log.get(hook_id, delivery_id).as_ref().map(Self::delivery)))
    }
}
