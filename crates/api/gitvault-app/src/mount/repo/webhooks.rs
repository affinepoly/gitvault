//! `gitvault-api-webhooks`: repository and organization webhooks, and their
//! deliveries.
//!
//! Hooks are in memory ([`MemHookStore`]); organizations are the core
//! `MemOrgStore`. Deliveries go through the delivery queue
//! ([`MemDeliveryQueue`]): pings (also on create), test pushes and
//! redeliveries are queued by the API ([`QueueDispatcher`]), pushes by the
//! webhooks consumer of the in-process relay ([`AppWebhooks`], when
//! [`DeliverySettings::in_process`] is on). The delivery worker
//! ([`Full::delivery_worker`]) sends them and records every attempt in the
//! log ([`MemDeliveryLog`]), which the delivery endpoints read
//! ([`LogDeliveries`]).
//!
//! In production `gitvault-worker` relays and delivers from MySQL; the
//! in-process consumer and worker are a development option
//! (`GITVAULT_IN_PROCESS_DELIVERY`).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_api::stores::AnyOrgs;
use gitvault_api_webhooks::memory::MemHookStore;
use gitvault_api_webhooks::queued::{LogDeliveries, QueueDispatcher};
use gitvault_api_webhooks::{WebhookSettings, WebhooksBackend};
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxRecord};
use gitvault_core::{RepoId, StorageError};
use gitvault_jobs::SystemClock;
use gitvault_outbound::{HttpsSender, SystemResolver};
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::AccountLookup;
use gitvault_webhooks::consumer::{DerivedGuids, HookStore, OutboxConsumer, ProcessedEvents, RepoContext};
use gitvault_webhooks::delivery::DeliveryPolicy;
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::Hook;
use gitvault_webhooks::log::MemDeliveryLog;
use gitvault_webhooks::payload::{Pusher, RepoInfo};
use gitvault_webhooks::queue::MemDeliveryQueue;
use gitvault_webhooks::worker::{DeliveryMetrics, DeliveryWorker, DeliveryWorkerConfig, HookLookup};

use crate::state::Full;

/// How the in-process delivery runs.
#[derive(Clone, Debug)]
pub struct DeliverySettings {
    /// Queue pushes from the in-process relay and run the delivery worker
    /// in this process (development); off, `gitvault-worker` delivers.
    pub in_process: bool,
    /// Allow loopback targets (`GITVAULT_WEBHOOKS_ALLOW_LOOPBACK`).
    pub allow_loopback: bool,
    /// Timeout of one attempt.
    pub timeout: Duration,
    /// Attempts per delivery.
    pub max_attempts: u32,
    /// Extra PEM roots for `https://` hooks.
    pub extra_roots_pem: Option<Vec<u8>>,
}

impl Default for DeliverySettings {
    fn default() -> Self {
        Self { in_process: false, allow_loopback: false, timeout: Duration::from_secs(10), max_attempts: 5, extra_roots_pem: None }
    }
}

/// The webhook stores.
pub struct Stores {
    pub hooks: Arc<MemHookStore>,
    pub queue: Arc<MemDeliveryQueue>,
    pub log: Arc<MemDeliveryLog>,
    pub deliveries: LogDeliveries,
    pub dispatcher: QueueDispatcher<Arc<MemDeliveryQueue>>,
    pub settings: WebhookSettings,
    pub delivery: DeliverySettings,
    /// Outbox ids the webhooks consumer handled.
    processed: std::sync::Mutex<std::collections::HashSet<u64>>,
}

impl Default for Stores {
    fn default() -> Self {
        let queue = Arc::new(MemDeliveryQueue::default());
        let log = Arc::new(MemDeliveryLog::default());
        Self {
            hooks: Arc::new(MemHookStore::default()),
            deliveries: LogDeliveries { log: log.clone() },
            dispatcher: QueueDispatcher { queue: queue.clone(), log: log.clone() },
            queue,
            log,
            settings: WebhookSettings::default(),
            delivery: DeliverySettings::default(),
            processed: Default::default(),
        }
    }
}

impl WebhooksBackend for Full {
    type Api = Full;
    type Orgs = AnyOrgs;
    type Hooks = MemHookStore;
    type Deliveries = LogDeliveries;
    type Dispatcher = QueueDispatcher<Arc<MemDeliveryQueue>>;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn hooks(&self) -> &MemHookStore {
        &self.repo.webhooks.hooks
    }
    fn deliveries(&self) -> &LogDeliveries {
        &self.repo.webhooks.deliveries
    }
    fn dispatcher(&self) -> &QueueDispatcher<Arc<MemDeliveryQueue>> {
        &self.repo.webhooks.dispatcher
    }
    fn settings(&self) -> &WebhookSettings {
        &self.repo.webhooks.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}

/// Hooks by id for the delivery worker, with their current config.
pub struct HooksById(pub Arc<MemHookStore>);

impl HookLookup for HooksById {
    fn hook(&self, id: u64) -> impl Future<Output = Result<Option<Hook>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.0.all().into_iter().find(|h| h.id() == id).map(|h| h.hook)))
    }
}

/// The delivery worker of the in-memory application.
pub type AppDeliveryWorker =
    DeliveryWorker<Arc<MemDeliveryQueue>, HooksById, Arc<MemDeliveryLog>, HttpsSender, SystemResolver, SystemClock>;

impl Full {
    /// A delivery worker over this application's queue, hooks and log.
    ///
    /// # Parameters:
    /// - `owner`: the worker id (lease owner).
    ///
    /// # Returns
    /// The worker; run it with `DeliveryWorker::run`.
    ///
    /// # Errors
    /// When the extra roots of [`DeliverySettings`] are not PEM
    /// certificates.
    pub fn delivery_worker(&self, owner: &str) -> Result<Arc<AppDeliveryWorker>, String> {
        let s = &self.repo.webhooks.delivery;
        let mut config = DeliveryWorkerConfig::new(owner);
        config.retry.max_attempts = s.max_attempts.max(1);
        config.lease = (s.timeout * 3).max(Duration::from_secs(30));
        Ok(Arc::new(DeliveryWorker {
            queue: self.repo.webhooks.queue.clone(),
            hooks: HooksById(self.repo.webhooks.hooks.clone()),
            log: self.repo.webhooks.log.clone(),
            sender: HttpsSender::new(s.extra_roots_pem.as_deref())?,
            resolver: SystemResolver,
            clock: SystemClock,
            policy: DeliveryPolicy { allow_loopback: s.allow_loopback, timeout: s.timeout, ..DeliveryPolicy::default() },
            config,
            metrics: DeliveryMetrics::default(),
        }))
    }

    /// `self` with delivery settings. `allow_loopback` also applies to the
    /// URL check when hooks are saved.
    ///
    /// # Parameters:
    /// - `settings`: the settings.
    ///
    /// # Returns
    /// The application.
    pub fn with_delivery(mut self, settings: DeliverySettings) -> Self {
        self.repo.webhooks.settings.url_policy.allow_loopback = settings.allow_loopback;
        self.repo.webhooks.delivery = settings;
        self
    }
}

/// The webhooks consumer's view of the application: hooks for a
/// repository (its own and its owner organization's), repository and
/// pusher facts, processed ids, and the queue.
pub struct AppWebhooks<'a> {
    pub full: &'a Full,
}

impl HookStore for AppWebhooks<'_> {
    fn hooks_for_repo<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a {
        let owner_org = super::repo_row(self.full, repo)
            .filter(|r| r.owner_kind == AccountKind::Organization)
            .map(|r| r.owner_id);
        let hooks = self
            .full
            .repo
            .webhooks
            .hooks
            .all()
            .into_iter()
            .map(|h| h.hook)
            .filter(|h| match h.target.kind {
                TargetKind::Repository => h.target.id == repo.get(),
                TargetKind::Organization => Some(h.target.id) == owner_org,
                _ => false,
            })
            .collect();
        std::future::ready(Ok(hooks))
    }
}

impl RepoContext for AppWebhooks<'_> {
    fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a {
        let info = super::repo_row(self.full, repo).map(|r| RepoInfo {
            id: r.id.get(),
            name: r.name,
            owner_login: r.owner_login,
            private: r.visibility != Visibility::Public,
            default_branch: r.default_branch,
            description: r.description,
            base_url: self.full.core.config.web_base.clone(),
        });
        std::future::ready(Ok(info))
    }

    fn pusher<'a>(&'a self, actor: u64) -> impl Future<Output = Result<Option<Pusher>, String>> + Send + 'a {
        let p = self.full.core.accounts.by_id(actor).map(|a| Pusher { login: a.login, email: None });
        std::future::ready(Ok(p))
    }
}

impl ProcessedEvents for AppWebhooks<'_> {
    fn is_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<bool, String>> + Send + 'a {
        std::future::ready(Ok(self.full.repo.webhooks.processed.lock().unwrap().contains(&event_id)))
    }
    fn mark_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<(), String>> + Send + 'a {
        self.full.repo.webhooks.processed.lock().unwrap().insert(event_id);
        std::future::ready(Ok(()))
    }
}

/// The in-process relay's webhooks handler: queues push deliveries when
/// [`DeliverySettings::in_process`] is on, and does nothing otherwise.
pub struct InProcessWebhooks<'a> {
    pub full: &'a Full,
}

impl OutboxHandler for InProcessWebhooks<'_> {
    fn name(&self) -> &'static str {
        "webhooks"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        if !self.full.repo.webhooks.delivery.in_process {
            return Ok(());
        }
        let consumer = OutboxConsumer {
            hooks: AppWebhooks { full: self.full },
            context: AppWebhooks { full: self.full },
            guids: DerivedGuids,
            queue: self.full.repo.webhooks.queue.clone(),
            processed: AppWebhooks { full: self.full },
        };
        consumer.handle(record).await.map(|_| ()).map_err(|gitvault_webhooks::consumer::ConsumerError::Port(e)| HandlerError::Retryable(e))
    }
}
