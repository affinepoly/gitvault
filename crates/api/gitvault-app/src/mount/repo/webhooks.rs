//! `gitvault-api-webhooks`: repository and organization webhooks, and their
//! deliveries.
//!
//! Hooks ([`AppHookStore`]), the delivery queue ([`AppQueue`]) and the
//! delivery log ([`AppLog`]) are in memory, or on MySQL when the
//! persistence selection has a pool (`hooks`, `hook_config_attributes`,
//! `hook_event_subscriptions`, `hook_delivery_jobs`, `hook_deliveries`;
//! hook config encrypted with the deployment's codec). Pings (also on
//! create), test pushes and redeliveries are queued by the API
//! ([`QueueDispatcher`]), pushes by the webhooks consumer of the in-process
//! relay ([`AppWebhooks`], when [`DeliverySettings::in_process`] is on).
//! The delivery worker ([`Full::delivery_worker`], or `gitvault-worker` on
//! the same MySQL tables) sends them and records every attempt in the log,
//! which the delivery endpoints read.
//!
//! In production `gitvault-worker` relays and delivers from MySQL; the
//! in-process consumer and worker are a development option
//! (`GITVAULT_IN_PROCESS_DELIVERY`).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_api::stores::AnyOrgs;
use gitvault_api_webhooks::memory::MemHookStore;
use gitvault_api_webhooks::queued::{LogDeliveries, PushHistory, QueueDispatcher};
use gitvault_api_webhooks::{
    Delivery, DeliveryError, DeliveryPage, DeliveryQuery, DeliveryStore, StoredHook, WebhookSettings, WebhooksBackend,
};
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxRecord, UnixMillis};
use gitvault_core::{RepoId, StorageError};
use gitvault_secrets::AeadCodec;
use gitvault_store_mysql::webhooks::deliveries::Outcome;
use gitvault_store_mysql::webhooks::{MysqlDeliveryLog, MysqlDeliveryQueue, MysqlHookStore};
use gitvault_jobs::SystemClock;
use gitvault_outbound::{HttpsSender, SystemResolver};
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::AccountLookup;
use gitvault_webhooks::consumer::{DeliveryLog, DerivedGuids, HookStore, OutboxConsumer, ProcessedEvents, RepoContext};
use gitvault_webhooks::delivery::{DeliveryPolicy, DeliveryRecord};
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{Hook, HookTarget};
use gitvault_webhooks::log::MemDeliveryLog;
use gitvault_webhooks::payload::{Envelope, Pusher, RepoInfo};
use gitvault_webhooks::queue::{DeliveryJob, DeliveryQueue, MemDeliveryQueue, NewDelivery};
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

/// Hooks: in memory, or the MySQL hook tables plus the delivery log (for
/// each hook's last response).
#[derive(Clone)]
pub enum AppHookStore {
    Memory(Arc<MemHookStore>),
    Mysql { hooks: MysqlHookStore<Arc<AeadCodec>>, log: MysqlDeliveryLog },
}

impl AppHookStore {
    /// Hooks in the API's `StoredHook` shape, with times and last
    /// responses.
    async fn stored(
        hooks: &MysqlHookStore<Arc<AeadCodec>>,
        log: &MysqlDeliveryLog,
        rows: Vec<Hook>,
    ) -> Result<Vec<StoredHook>, StorageError> {
        let ids: Vec<u64> = rows.iter().filter_map(|h| h.id).collect();
        let times = hooks.timestamps(&ids).await?;
        let statuses = log.last_statuses(&ids).await?;
        Ok(rows
            .into_iter()
            .map(|hook| {
                let id = hook.id.unwrap_or(0);
                let (created_at, updated_at) = times.get(&id).copied().unwrap_or((0, 0));
                let last = statuses.get(&id).cloned();
                StoredHook {
                    hook,
                    created_at,
                    updated_at,
                    last_status: last.as_ref().map(|l| l.0),
                    last_status_message: last.map(|l| l.1),
                }
            })
            .collect())
    }

    /// Saves a hook (validation is the API's: nothing is checked here).
    async fn save(hooks: &MysqlHookStore<Arc<AeadCodec>>, hook: &mut Hook) -> Result<u64, StorageError> {
        hooks
            .save(hook, |_, _| Vec::new())
            .await?
            .map_err(|errors| StorageError::Other(format!("hook rejected by the store: {errors:?}")))
    }

    /// Every hook that fires for a repository: its own and, when its owner
    /// is an organization, the organization's.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `owner_org`: the owner organization's id, if the owner is one.
    ///
    /// # Returns
    /// Ok() and the hooks on success, Err() otherwise.
    ///
    /// # Errors
    /// When the hooks cannot be read.
    pub async fn for_repo(&self, repo: RepoId, owner_org: Option<u64>) -> Result<Vec<Hook>, StorageError> {
        match self {
            AppHookStore::Memory(m) => Ok(m
                .all()
                .into_iter()
                .map(|h| h.hook)
                .filter(|h| match h.target.kind {
                    TargetKind::Repository => h.target.id == repo.get(),
                    TargetKind::Organization => Some(h.target.id) == owner_org,
                    _ => false,
                })
                .collect()),
            AppHookStore::Mysql { hooks, .. } => {
                let mut out = hooks.hooks_for_target(HookTarget { kind: TargetKind::Repository, id: repo.get() }).await?;
                if let Some(org) = owner_org {
                    out.extend(hooks.hooks_for_target(HookTarget { kind: TargetKind::Organization, id: org }).await?);
                }
                Ok(out)
            }
        }
    }
}

impl gitvault_api_webhooks::HookStore for AppHookStore {
    async fn list(&self, target: HookTarget) -> Result<Vec<StoredHook>, StorageError> {
        match self {
            AppHookStore::Memory(m) => m.list(target).await,
            AppHookStore::Mysql { hooks, log } => Self::stored(hooks, log, hooks.hooks_for_target(target).await?).await,
        }
    }

    async fn get(&self, target: HookTarget, id: u64) -> Result<Option<StoredHook>, StorageError> {
        match self {
            AppHookStore::Memory(m) => m.get(target, id).await,
            AppHookStore::Mysql { .. } => Ok(self.list(target).await?.into_iter().find(|h| h.id() == id)),
        }
    }

    async fn insert(&self, mut hook: StoredHook) -> Result<StoredHook, StorageError> {
        match self {
            AppHookStore::Memory(m) => m.insert(hook).await,
            AppHookStore::Mysql { hooks, .. } => {
                hook.hook.id = None;
                Self::save(hooks, &mut hook.hook).await?;
                Ok(hook)
            }
        }
    }

    async fn update(&self, mut hook: StoredHook) -> Result<(), StorageError> {
        match self {
            AppHookStore::Memory(m) => m.update(hook).await,
            AppHookStore::Mysql { hooks, .. } => Self::save(hooks, &mut hook.hook).await.map(|_| ()),
        }
    }

    async fn delete(&self, target: HookTarget, id: u64) -> Result<bool, StorageError> {
        match self {
            AppHookStore::Memory(m) => m.delete(target, id).await,
            AppHookStore::Mysql { hooks, .. } => {
                // Only a hook of this target.
                if self.get(target, id).await?.is_none() {
                    return Ok(false);
                }
                hooks.delete(id).await
            }
        }
    }
}

/// The delivery queue: in memory, or `hook_delivery_jobs`.
#[derive(Clone)]
pub enum AppQueue {
    Memory(Arc<MemDeliveryQueue>),
    Mysql(Arc<MysqlDeliveryQueue>),
}

impl DeliveryQueue for AppQueue {
    async fn enqueue(&self, job: NewDelivery, now: UnixMillis) -> Result<u64, StorageError> {
        match self {
            AppQueue::Memory(q) => q.enqueue(job, now).await,
            AppQueue::Mysql(q) => q.enqueue(job, now).await,
        }
    }

    async fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize) -> Result<Vec<DeliveryJob>, StorageError> {
        match self {
            AppQueue::Memory(q) => q.claim(owner, now, lease, limit).await,
            AppQueue::Mysql(q) => q.claim(owner, now, lease, limit).await,
        }
    }

    async fn complete<'a>(&'a self, id: u64, owner: &'a str) -> Result<bool, StorageError> {
        match self {
            AppQueue::Memory(q) => q.complete(id, owner).await,
            AppQueue::Mysql(q) => q.complete(id, owner).await,
        }
    }

    async fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis) -> Result<bool, StorageError> {
        match self {
            AppQueue::Memory(q) => q.retry(id, owner, failures, due).await,
            AppQueue::Mysql(q) => q.retry(id, owner, failures, due).await,
        }
    }
}

/// The delivery log: in memory, or `hook_deliveries`. It records attempts
/// (worker), serves the delivery endpoints and finds pushes for test
/// pushes.
#[derive(Clone)]
pub enum AppLog {
    Memory(Arc<MemDeliveryLog>),
    Mysql(MysqlDeliveryLog),
}

impl AppLog {
    /// `c<offset>` cursors, as the in-memory log uses.
    fn offset(cursor: Option<&str>) -> u64 {
        cursor.and_then(|c| c.strip_prefix('c')).and_then(|c| c.parse().ok()).unwrap_or(0)
    }
}

impl DeliveryLog for AppLog {
    async fn record<'a>(&'a self, envelope: &'a Envelope, record: &'a DeliveryRecord) -> Result<(), String> {
        match self {
            AppLog::Memory(l) => l.record(envelope, record).await,
            AppLog::Mysql(l) => l.record(envelope, record).await,
        }
    }
}

impl PushHistory for AppLog {
    async fn latest_push(&self, repository_id: u64) -> Option<Envelope> {
        match self {
            AppLog::Memory(l) => l.latest_push(repository_id).await,
            AppLog::Mysql(l) => l.latest_push(repository_id).await.ok().flatten(),
        }
    }
}

impl DeliveryStore for AppLog {
    async fn list<'a>(&'a self, hook_id: u64, q: &'a DeliveryQuery) -> Result<DeliveryPage, DeliveryError> {
        match self {
            AppLog::Memory(l) => LogDeliveries { log: l.clone() }.list(hook_id, q).await,
            AppLog::Mysql(l) => {
                let outcome = match q.status.as_deref() {
                    Some("success") => Outcome::Success,
                    Some("failure") => Outcome::Failure,
                    _ => Outcome::Any,
                };
                let start = Self::offset(q.cursor.as_deref());
                let limit = q.limit.max(1);
                let (rows, more) = l.page(hook_id, outcome, start, limit).await.map_err(|_| DeliveryError::Unavailable)?;
                Ok(DeliveryPage {
                    deliveries: rows.iter().map(LogDeliveries::delivery).collect(),
                    next_cursor: more.then(|| format!("c{}", start + limit)),
                    prev_cursor: (start > 0).then(|| format!("c{}", start.saturating_sub(limit))),
                })
            }
        }
    }

    async fn get(&self, hook_id: u64, delivery_id: u64) -> Result<Option<Delivery>, DeliveryError> {
        match self {
            AppLog::Memory(l) => LogDeliveries { log: l.clone() }.get(hook_id, delivery_id).await,
            AppLog::Mysql(l) => Ok(l
                .find(hook_id, delivery_id)
                .await
                .map_err(|_| DeliveryError::Unavailable)?
                .as_ref()
                .map(LogDeliveries::delivery)),
        }
    }
}

/// The webhook stores.
pub struct Stores {
    pub hooks: AppHookStore,
    pub queue: AppQueue,
    pub log: AppLog,
    pub dispatcher: QueueDispatcher<AppQueue, AppLog>,
    pub settings: WebhookSettings,
    pub delivery: DeliverySettings,
    /// Outbox ids the in-process webhooks consumer handled.
    processed: std::sync::Mutex<std::collections::HashSet<u64>>,
}

impl Stores {
    /// Stores over a hook store, queue and log.
    fn over(hooks: AppHookStore, queue: AppQueue, log: AppLog) -> Self {
        Self {
            hooks,
            dispatcher: QueueDispatcher { queue: queue.clone(), log: log.clone() },
            queue,
            log,
            settings: WebhookSettings::default(),
            delivery: DeliverySettings::default(),
            processed: Default::default(),
        }
    }

    /// The stores on MySQL.
    ///
    /// # Parameters:
    /// - `pool`: the database holding the webhooks tables (and `users`,
    ///   to tell organizations from users).
    /// - `codec`: encrypts hook config at rest (the deployment's key ring).
    ///
    /// # Returns
    /// The stores.
    pub fn mysql(pool: &sqlx::MySqlPool, codec: Arc<AeadCodec>) -> Self {
        let log = MysqlDeliveryLog::new(pool.clone());
        Self::over(
            AppHookStore::Mysql {
                hooks: MysqlHookStore::with_codec(pool.clone(), codec).with_users(pool.clone()),
                log: log.clone(),
            },
            AppQueue::Mysql(Arc::new(MysqlDeliveryQueue::new(pool.clone()))),
            AppLog::Mysql(log),
        )
    }
}

impl Default for Stores {
    fn default() -> Self {
        Self::over(
            AppHookStore::Memory(Arc::new(MemHookStore::default())),
            AppQueue::Memory(Arc::new(MemDeliveryQueue::default())),
            AppLog::Memory(Arc::new(MemDeliveryLog::default())),
        )
    }
}

impl WebhooksBackend for Full {
    type Api = Full;
    type Orgs = AnyOrgs;
    type Hooks = AppHookStore;
    type Deliveries = AppLog;
    type Dispatcher = QueueDispatcher<AppQueue, AppLog>;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn hooks(&self) -> &AppHookStore {
        &self.repo.webhooks.hooks
    }
    fn deliveries(&self) -> &AppLog {
        &self.repo.webhooks.log
    }
    fn dispatcher(&self) -> &QueueDispatcher<AppQueue, AppLog> {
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
pub struct HooksById(pub AppHookStore);

impl HookLookup for HooksById {
    async fn hook(&self, id: u64) -> Result<Option<Hook>, StorageError> {
        match &self.0 {
            AppHookStore::Memory(m) => Ok(m.all().into_iter().find(|h| h.id() == id).map(|h| h.hook)),
            AppHookStore::Mysql { hooks, .. } => hooks.get(id).await,
        }
    }
}

/// The in-process delivery worker.
pub type AppDeliveryWorker = DeliveryWorker<AppQueue, HooksById, AppLog, HttpsSender, SystemResolver, SystemClock>;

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
        async move { self.full.repo.webhooks.hooks.for_repo(repo, owner_org).await.map_err(|e| format!("{e:?}")) }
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
