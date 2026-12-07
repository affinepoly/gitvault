//! The Pages build engine in the assembled application
//! (`gitvault_pages::engine`): the build queue, deployment statuses and
//! site store, the build worker, the push consumer of the in-process
//! relay, the site reader and its development-only route.
//!
//! In production `gitvault-worker` runs the push consumer and the build
//! worker (once the Pages stores have MySQL adapters); here they are a
//! development option ([`PagesEngineSettings::in_process`],
//! `GITVAULT_PAGES_IN_PROCESS_BUILDS`): pushes queue builds from the
//! in-process relay and `gitvault-server` runs a build worker. Build
//! requests through the API are always queued.
//!
//! Serving published sites belongs on the Pages hosts (roadmap item 7).
//! [`PagesDevRoute`] serves them on the application's own origin for
//! development only, when [`PagesEngineSettings::dev_serve`] is on
//! (`GITVAULT_PAGES_DEV_SERVE`), at `/_pages/{host}/{path}`, with the
//! stored content type, `nosniff` and a sandboxing CSP (an opaque origin:
//! site scripts cannot read the application's cookies or pages).

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxRecord};
use gitvault_jobs::SystemClock;
use gitvault_pages::engine::consumer::{PushTrigger, QueueingBuilder};
use gitvault_pages::engine::limits::BuildLimits;
use gitvault_pages::engine::manifest::{Activation, Digest, SiteManifest};
use gitvault_pages::engine::reader::{PagesSiteReader, SiteDirectory, SiteReader, SiteRef};
use gitvault_pages::engine::runner::BuildRunner;
use gitvault_pages::engine::source::GitSourceTree;
use gitvault_pages::engine::statuses::EngineDeployer;
use gitvault_pages::engine::store::{FsSiteStore, MemSiteStore, SiteStore};
use gitvault_pages::engine::worker::{BuildWorker, BuildWorkerConfig};
use sqlx::MySqlPool;

use crate::stores::{AnyBuildQueue, AnyDeploymentStatuses, AnyPagesStore};
use gitvault_pages::policy::RepoPagesFacts;
use gitvault_pages::ports::{PagesRepoFacts, PagesStore};
use gitvault_repos::model::Visibility;
use gitvault_repos::store::{AccountLookup, RepoStore};

use crate::state::{Full, Git};

/// How the Pages engine runs in this process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PagesEngineSettings {
    /// Where built sites are stored (`GITVAULT_PAGES_ROOT`); `None` keeps
    /// them in memory.
    pub root: Option<PathBuf>,
    /// Queue builds for pushes from the in-process relay, and let the
    /// server run a build worker (development).
    pub in_process: bool,
    /// Serve built sites at `/_pages/{host}/{path}` on this origin
    /// (development only).
    pub dev_serve: bool,
    /// Build limits.
    pub limits: BuildLimits,
}

/// The site store: in memory, or on disk under `GITVAULT_PAGES_ROOT`.
pub enum AppSiteStore {
    /// In memory (no `GITVAULT_PAGES_ROOT`).
    Memory(MemSiteStore),
    /// Files under `GITVAULT_PAGES_ROOT`.
    Disk(FsSiteStore),
}

impl AppSiteStore {
    /// The store for the settings.
    ///
    /// # Parameters:
    /// - `root`: [`PagesEngineSettings::root`].
    ///
    /// # Returns
    /// The store.
    pub fn new(root: Option<&std::path::Path>) -> Self {
        match root {
            Some(r) => AppSiteStore::Disk(FsSiteStore::new(r)),
            None => AppSiteStore::Memory(MemSiteStore::default()),
        }
    }
}

impl SiteStore for AppSiteStore {
    async fn put_file(&self, data: Vec<u8>) -> Result<Digest, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.put_file(data).await,
            AppSiteStore::Disk(s) => s.put_file(data).await,
        }
    }
    async fn read_file(&self, digest: &Digest, max: u64) -> Result<Option<Vec<u8>>, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.read_file(digest, max).await,
            AppSiteStore::Disk(s) => s.read_file(digest, max).await,
        }
    }
    async fn put_manifest(&self, manifest: &SiteManifest) -> Result<Digest, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.put_manifest(manifest).await,
            AppSiteStore::Disk(s) => s.put_manifest(manifest).await,
        }
    }
    async fn manifest(&self, digest: &Digest) -> Result<Option<SiteManifest>, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.manifest(digest).await,
            AppSiteStore::Disk(s) => s.manifest(digest).await,
        }
    }
    async fn activate(&self, page_id: u64, activation: &Activation) -> Result<bool, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.activate(page_id, activation).await,
            AppSiteStore::Disk(s) => s.activate(page_id, activation).await,
        }
    }
    async fn active(&self, page_id: u64) -> Result<Option<Activation>, StorageError> {
        match self {
            AppSiteStore::Memory(s) => s.active(page_id).await,
            AppSiteStore::Disk(s) => s.active(page_id).await,
        }
    }
}

/// The engine's stores.
pub struct EngineStores {
    /// Queued builds.
    pub queue: Arc<AnyBuildQueue>,
    /// Deployment statuses, by repository and deployment id.
    pub statuses: Arc<AnyDeploymentStatuses>,
    /// Built sites and which one is active per site.
    pub sites: Arc<AppSiteStore>,
    /// The API's `PagesBuilder`: queues builds.
    pub builder: QueueingBuilder<Arc<AnyBuildQueue>>,
    /// The API's `PagesDeployer`: reads and writes `statuses`.
    pub deployer: EngineDeployer<Arc<AnyDeploymentStatuses>>,
    /// The settings.
    pub settings: PagesEngineSettings,
}

impl Default for EngineStores {
    fn default() -> Self {
        Self::new(PagesEngineSettings::default())
    }
}

impl EngineStores {
    /// Empty stores for the settings.
    ///
    /// # Parameters:
    /// - `settings`: the engine settings.
    ///
    /// # Returns
    /// The stores.
    pub fn new(settings: PagesEngineSettings) -> Self {
        Self::with_pool(settings, None)
    }

    /// Stores for the settings: the queue and statuses in MySQL with a
    /// pool, in memory without.
    ///
    /// # Parameters:
    /// - `settings`: the engine settings.
    /// - `pool`: the database, if any.
    ///
    /// # Returns
    /// The stores.
    pub fn with_pool(settings: PagesEngineSettings, pool: Option<&MySqlPool>) -> Self {
        let (queue, statuses) = match pool {
            Some(p) => (
                AnyBuildQueue::Mysql(gitvault_store_mysql::pages::MysqlBuildQueue::new(p.clone())),
                AnyDeploymentStatuses::Mysql(gitvault_store_mysql::pages::MysqlDeploymentStatuses::new(p.clone())),
            ),
            None => (AnyBuildQueue::default(), AnyDeploymentStatuses::default()),
        };
        let (queue, statuses) = (Arc::new(queue), Arc::new(statuses));
        Self {
            builder: QueueingBuilder { queue: queue.clone() },
            deployer: EngineDeployer { statuses: statuses.clone() },
            sites: Arc::new(AppSiteStore::new(settings.root.as_deref())),
            queue,
            statuses,
            settings,
        }
    }
}

/// The application's [`PagesRepoFacts`] (implemented for [`Full`] in
/// `mount::repo::pages`) as a port value: over `Arc<Full>` for the worker,
/// `&Full` for the in-process relay.
pub struct AppFacts<T>(pub T);

impl<T: std::ops::Deref<Target = Full> + Send + Sync> PagesRepoFacts for AppFacts<T> {
    fn facts(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoPagesFacts>, StorageError>> + Send + '_ {
        PagesRepoFacts::facts(&*self.0, repo)
    }
}

/// The build runner of the application.
pub type AppBuildRunner =
    BuildRunner<Arc<AnyPagesStore>, AppFacts<Arc<Full>>, GitSourceTree<Git>, Arc<AppSiteStore>, Arc<AnyDeploymentStatuses>, SystemClock>;
/// The build worker of the application.
pub type AppBuildWorker = BuildWorker<Arc<AnyBuildQueue>, AppBuildRunner, SystemClock>;

impl Full {
    /// `self` with Pages engine settings (a fresh engine store).
    ///
    /// # Parameters:
    /// - `settings`: the settings.
    ///
    /// # Returns
    /// The application.
    pub fn with_pages(mut self, settings: PagesEngineSettings) -> Self {
        // The queue and statuses stay where they are (memory or MySQL).
        let e = &mut self.repo.pages.engine;
        e.sites = Arc::new(AppSiteStore::new(settings.root.as_deref()));
        e.settings = settings;
        self
    }

    /// A build worker over this application's queue, stores and git.
    ///
    /// # Parameters:
    /// - `owner`: the lease owner.
    ///
    /// # Returns
    /// The worker; run it with `BuildWorker::run` or `drain`.
    pub fn pages_build_worker(self: &Arc<Self>, owner: &str) -> Arc<AppBuildWorker> {
        let e = &self.repo.pages.engine;
        let runner = BuildRunner {
            pages: self.repo.pages.store.clone(),
            facts: AppFacts(self.clone()),
            source: GitSourceTree { objects: Git::new(self.core.git.locator().clone()) },
            sites: e.sites.clone(),
            statuses: e.statuses.clone(),
            clock: SystemClock,
            limits: e.settings.limits.clone(),
            build_types_enabled: self.repo.pages.settings.build_types_enabled(),
        };
        Arc::new(BuildWorker {
            queue: e.queue.clone(),
            runner,
            clock: SystemClock,
            config: BuildWorkerConfig::new(owner, e.settings.limits.timeout),
        })
    }

    /// The published sites, for serving hosts.
    ///
    /// # Returns
    /// A reader over this application's sites.
    pub fn pages_reader(&self) -> SiteReader<AppSiteDirectory<'_>, Arc<AppSiteStore>> {
        SiteReader {
            directory: AppSiteDirectory { full: self },
            sites: self.repo.pages.engine.sites.clone(),
            pages_host: self.repo.pages.settings.host_name_v2.clone(),
            max_file_bytes: self.repo.pages.engine.settings.limits.max_file_bytes,
        }
    }
}

/// The in-process relay's Pages consumer: queues builds for pushes when
/// [`PagesEngineSettings::in_process`] is on, and does nothing otherwise
/// (production runs it in `gitvault-worker`).
pub struct InProcessPages<'a> {
    /// The application.
    pub full: &'a Full,
}

impl OutboxHandler for InProcessPages<'_> {
    fn name(&self) -> &'static str {
        "pages"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        let pages = &self.full.repo.pages;
        if !pages.engine.settings.in_process {
            return Ok(());
        }
        let trigger = PushTrigger {
            pages: pages.store.clone(),
            facts: AppFacts(self.full),
            queue: pages.engine.queue.clone(),
            build_types_enabled: pages.settings.build_types_enabled(),
        };
        trigger.handle(record).await
    }
}

/// Which site a host names, from the repositories and the Pages store.
pub struct AppSiteDirectory<'a> {
    /// The application.
    pub full: &'a Full,
}

impl AppSiteDirectory<'_> {
    async fn site_of(&self, owner: &str, name: &str) -> Result<Option<SiteRef>, StorageError> {
        let full = self.full;
        let Some(account) = full.core.accounts.by_login(owner) else { return Ok(None) };
        let repo = full.core.repos.find_by_name(account.id, name).await.map_err(|e| StorageError::Other(format!("{e:?}")))?;
        let Some(repo) = repo.filter(|r| r.active) else { return Ok(None) };
        let page = full.repo.pages.store.page_for_repo(repo.id).await?;
        Ok(page.filter(|p| p.deleted_at.is_none()).map(|p| SiteRef {
            page_id: p.id,
            public: p.public && repo.visibility == Visibility::Public,
        }))
    }

    async fn user(&self, login: &str) -> Result<Option<SiteRef>, StorageError> {
        let s = &self.full.repo.pages.settings;
        for host in [&s.host_name_v2, &s.host_name_v1] {
            if let Some(site) = self.site_of(login, &format!("{login}.{host}")).await? {
                return Ok(Some(site));
            }
        }
        Ok(None)
    }

    async fn domain(&self, host: &str) -> Result<Option<SiteRef>, StorageError> {
        let Some(page) = self.full.repo.pages.store.page_by_cname(host).await? else { return Ok(None) };
        if page.deleted_at.is_some() {
            return Ok(None);
        }
        let public_repo = super::repo_is_public(self.full, page.repo_id);
        Ok(Some(SiteRef { page_id: page.id, public: page.public && public_repo }))
    }
}

impl SiteDirectory for AppSiteDirectory<'_> {
    fn user_site<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        self.user(login)
    }
    fn project_site<'a>(&'a self, login: &'a str, repo: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        self.site_of(login, repo)
    }
    fn custom_domain<'a>(&'a self, host: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        self.domain(host)
    }
}

/// The development-only route serving built sites on this origin.
pub struct PagesDevRoute;

impl PagesDevRoute {
    /// The sandbox applied to every served file: scripts run, but in an
    /// opaque origin.
    pub const CSP: &'static str = "sandbox allow-scripts allow-forms allow-popups allow-modals allow-downloads";

    /// The routes (outside the API middleware).
    ///
    /// # Parameters:
    /// - `full`: the application.
    ///
    /// # Returns
    /// `GET /_pages/{host}/` and `GET /_pages/{host}/{*path}`.
    pub fn routes(full: Arc<Full>) -> Router {
        Router::new()
            .route("/_pages/{host}/", get(Self::root))
            .route("/_pages/{host}/{*path}", get(Self::file))
            .with_state(full)
    }

    async fn root(State(full): State<Arc<Full>>, Path(host): Path<String>) -> Response {
        Self::serve(&full, &host, "/").await
    }

    async fn file(State(full): State<Arc<Full>>, Path((host, path)): Path<(String, String)>, uri: axum::http::Uri) -> Response {
        // The raw (still percent-encoded) path: the reader decodes it once.
        let prefix = format!("/_pages/{host}/");
        let raw = uri.path().strip_prefix(prefix.as_str()).map_or_else(|| path.clone(), str::to_owned);
        Self::serve(&full, &host, &format!("/{raw}")).await
    }

    async fn serve(full: &Full, host: &str, path: &str) -> Response {
        if !full.repo.pages.engine.settings.dev_serve {
            return StatusCode::NOT_FOUND.into_response();
        }
        let file = match full.pages_reader().resolve(host, path).await {
            Ok(Some(f)) => f,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        let mut res = Response::new(Body::from(file.body));
        *res.status_mut() = StatusCode::from_u16(file.status).unwrap_or(StatusCode::OK);
        let h = res.headers_mut();
        h.insert(CONTENT_TYPE, HeaderValue::from_str(&file.content_type).unwrap_or(HeaderValue::from_static("application/octet-stream")));
        h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        h.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(Self::CSP));
        h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        res
    }
}
