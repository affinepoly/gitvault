//! In-memory adapters and a test backend.

use std::future::Future;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_orgs::MemOrgStore;
use gitvault_webhooks::hook::HookTarget;

use crate::{
    Delivery, DeliveryError, DeliveryPage, DeliveryQuery, DeliveryStore, HookDispatcher, HookStore, StoredHook,
    WebhookSettings, WebhooksBackend,
};

#[derive(Default)]
pub struct MemHookStore {
    state: Mutex<(u64, Vec<StoredHook>)>,
}

impl MemHookStore {
    pub fn all(&self) -> Vec<StoredHook> {
        self.state.lock().unwrap().1.clone()
    }
}

impl HookStore for MemHookStore {
    fn list(&self, target: HookTarget) -> impl Future<Output = Result<Vec<StoredHook>, StorageError>> + Send + '_ {
        let rows = self.state.lock().unwrap().1.iter().filter(|h| h.hook.target == target).cloned().collect();
        std::future::ready(Ok(rows))
    }

    fn get(&self, target: HookTarget, id: u64) -> impl Future<Output = Result<Option<StoredHook>, StorageError>> + Send + '_ {
        let row = self.state.lock().unwrap().1.iter().find(|h| h.hook.target == target && h.id() == id).cloned();
        std::future::ready(Ok(row))
    }

    fn insert(&self, mut hook: StoredHook) -> impl Future<Output = Result<StoredHook, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        s.0 += 1;
        hook.hook.id = Some(s.0);
        s.1.push(hook.clone());
        std::future::ready(Ok(hook))
    }

    fn update(&self, hook: StoredHook) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = match s.1.iter_mut().find(|h| h.id() == hook.id()) {
            Some(row) => {
                *row = hook;
                Ok(())
            }
            None => Err(StorageError::Other("hook not found".into())),
        };
        std::future::ready(res)
    }

    fn delete(&self, target: HookTarget, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|h| !(h.hook.target == target && h.id() == id));
        std::future::ready(Ok(s.1.len() != before))
    }
}

/// Deliveries per hook, newest first. Cursors are decimal offsets.
#[derive(Default)]
pub struct MemDeliveries {
    rows: Mutex<Vec<(u64, Delivery)>>,
    /// Makes every call fail with this error.
    pub fail: Mutex<Option<DeliveryError>>,
}

impl MemDeliveries {
    pub fn insert(&self, hook_id: u64, d: Delivery) {
        self.rows.lock().unwrap().push((hook_id, d));
    }
}

impl DeliveryStore for MemDeliveries {
    fn list<'a>(&'a self, hook_id: u64, q: &'a DeliveryQuery) -> impl Future<Output = Result<DeliveryPage, DeliveryError>> + Send + 'a {
        if let Some(e) = self.fail.lock().unwrap().clone() {
            return std::future::ready(Err(e));
        }
        let mut all: Vec<Delivery> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(h, d)| {
                *h == hook_id
                    && match q.status.as_deref() {
                        Some("success") => (200..300).contains(&d.status_code),
                        Some("failure") => !(200..300).contains(&d.status_code),
                        _ => true,
                    }
            })
            .map(|(_, d)| d.clone())
            .collect();
        all.sort_by_key(|d| std::cmp::Reverse(d.id));
        let start: usize = q.cursor.as_deref().and_then(|c| c.strip_prefix('c')).and_then(|c| c.parse().ok()).unwrap_or(0);
        let limit = q.limit as usize;
        let page: Vec<Delivery> = all.iter().skip(start).take(limit).cloned().collect();
        let next = (start + limit < all.len()).then(|| format!("c{}", start + limit));
        let prev = (start > 0).then(|| format!("c{}", start.saturating_sub(limit)));
        std::future::ready(Ok(DeliveryPage { deliveries: page, next_cursor: next, prev_cursor: prev }))
    }

    fn get(&self, hook_id: u64, delivery_id: u64) -> impl Future<Output = Result<Option<Delivery>, DeliveryError>> + Send + '_ {
        if let Some(e) = self.fail.lock().unwrap().clone() {
            return std::future::ready(Err(e));
        }
        let d = self.rows.lock().unwrap().iter().find(|(h, d)| *h == hook_id && d.id == delivery_id).map(|(_, d)| d.clone());
        std::future::ready(Ok(d))
    }
}

/// What was dispatched, for tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dispatched {
    Ping(u64),
    TestPush(u64),
    Redeliver { hook: u64, delivery: u64 },
}

#[derive(Default)]
pub struct RecordingDispatcher {
    pub sent: Mutex<Vec<Dispatched>>,
}

impl HookDispatcher for RecordingDispatcher {
    fn ping<'a>(&'a self, hook: &'a StoredHook, _payload: serde_json::Value) -> impl Future<Output = ()> + Send + 'a {
        self.sent.lock().unwrap().push(Dispatched::Ping(hook.id()));
        std::future::ready(())
    }
    fn test_push<'a>(&'a self, hook: &'a StoredHook) -> impl Future<Output = ()> + Send + 'a {
        self.sent.lock().unwrap().push(Dispatched::TestPush(hook.id()));
        std::future::ready(())
    }
    fn redeliver<'a>(&'a self, hook: &'a StoredHook, delivery: &'a Delivery) -> impl Future<Output = ()> + Send + 'a {
        self.sent.lock().unwrap().push(Dispatched::Redeliver { hook: hook.id(), delivery: delivery.id });
        std::future::ready(())
    }
}

/// A [`WebhooksBackend`] over any API backend with in-memory webhook stores.
pub struct MemWebhooks<A> {
    pub api: A,
    pub orgs: MemOrgStore,
    pub hooks: MemHookStore,
    pub deliveries: MemDeliveries,
    pub dispatcher: RecordingDispatcher,
    pub settings: WebhookSettings,
    pub clock: AtomicI64,
}

impl<A> MemWebhooks<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            orgs: MemOrgStore::default(),
            hooks: MemHookStore::default(),
            deliveries: MemDeliveries::default(),
            dispatcher: RecordingDispatcher::default(),
            settings: WebhookSettings::default(),
            clock: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> WebhooksBackend for MemWebhooks<A> {
    type Api = A;
    type Orgs = MemOrgStore;
    type Hooks = MemHookStore;
    type Deliveries = MemDeliveries;
    type Dispatcher = RecordingDispatcher;

    fn api(&self) -> &A {
        &self.api
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn hooks(&self) -> &MemHookStore {
        &self.hooks
    }
    fn deliveries(&self) -> &MemDeliveries {
        &self.deliveries
    }
    fn dispatcher(&self) -> &RecordingDispatcher {
        &self.dispatcher
    }
    fn settings(&self) -> &WebhookSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
