//! `gitvault-api-webhooks`: repository and organization webhooks.
//!
//! Hooks are in memory ([`MemHookStore`]); organizations are the core
//! `MemOrgStore`. Legacy asks Hookshot for the delivery log and enqueues
//! pings, test pushes and redeliveries there; here the delivery log
//! ([`MemDeliveries`]) is empty until something records a delivery, and the
//! dispatcher ([`RecordingDispatcher`]) records what would be sent (the API
//! answers before anything is sent in legacy too).

use gitvault_api_webhooks::memory::{MemDeliveries, MemHookStore, RecordingDispatcher};
use gitvault_api_webhooks::{WebhookSettings, WebhooksBackend};
use gitvault_orgs::MemOrgStore;

use crate::state::Full;

#[derive(Default)]
pub struct Stores {
    pub hooks: MemHookStore,
    pub deliveries: MemDeliveries,
    pub dispatcher: RecordingDispatcher,
    pub settings: WebhookSettings,
}

impl WebhooksBackend for Full {
    type Api = Full;
    type Orgs = MemOrgStore;
    type Hooks = MemHookStore;
    type Deliveries = MemDeliveries;
    type Dispatcher = RecordingDispatcher;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.core.orgs
    }
    fn hooks(&self) -> &MemHookStore {
        &self.repo.webhooks.hooks
    }
    fn deliveries(&self) -> &MemDeliveries {
        &self.repo.webhooks.deliveries
    }
    fn dispatcher(&self) -> &RecordingDispatcher {
        &self.repo.webhooks.dispatcher
    }
    fn settings(&self) -> &WebhookSettings {
        &self.repo.webhooks.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}
