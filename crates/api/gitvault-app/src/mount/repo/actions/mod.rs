//! `gitvault-api-actions` over the Actions run engine
//! (`gitvault_actions_engine::Engine`): workflows, runs, jobs, logs,
//! deployment reviews, repository secrets and variables, runners, runner
//! tokens and Actions settings (every route of
//! [`gitvault_api_actions::routes`]), and the endpoints the self-hosted
//! runner calls (`gitvault_actions_service`, dispatched in front of the API
//! by [`RunnerEndpoints`]).
//!
//! - [`host`]: the application side of the engine (`EngineHost`) and of the
//!   runner endpoints (`ActionsService`): repository facts, settings,
//!   secrets, variables, job tokens, environments, branch protection and
//!   reviewers.
//! - [`runs`]: the REST ports over the engine's rows (runs, jobs,
//!   workflows, logs, deployment reviews, cancel / re-run / approve,
//!   workflow dispatch).
//! - [`triggers`]: pushes and pull requests start runs (an outbox
//!   consumer of the in-process relay).
//!
//! Authorization is the core's: `ReadActions` / `WriteActions`,
//! `ReadSecrets` / `WriteSecrets`, `ReadVariables` / `WriteVariables`,
//! `ReadEnvironments` / `WriteEnvironments` (environment credentials), and
//! `AdminRepo` for runners and settings, through [`Full`]'s `AppAuthz`
//! (credentials narrow; a granular denial answers with its 403 message).
//!
//! Secrets: the public key is the engine's per-owner X25519 key; values
//! are stored as received (the sealed box, packed with the key id) and no
//! response carries them. The engine keeps the private keys sealed with
//! the secrets keyring and opens values only for a job that may receive
//! them (never for fork pull request runs unless the settings allow it).
//!
//! Job logs (`GET .../actions/jobs/{id}/logs`) are served as `200
//! text/plain` and run logs (`GET .../actions/runs/{id}/logs`) as `200
//! application/zip`; legacy answers both with a 302 to a signed URL of its
//! results service.
//!
//! The engine's rows live in memory ([`MemEngineStore`]); logs go to files
//! under [`ActionsConfig::root`] when it is set. Artifacts are not stored
//! (the list is empty).

pub mod host;
pub mod runs;
pub mod triggers;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_actions::memory::{MemActionsConfig, MemCaches, MemCredentials};
use gitvault_actions::run::RunFlags;
use gitvault_actions_engine::logs::AnyLogStore;
use gitvault_actions_engine::planner::WorkflowConditions;
use gitvault_actions_engine::store::MemEngineStore;
use gitvault_actions_engine::{Engine, EngineConfig};
use gitvault_actions_service::{Service, ServicePath};
use gitvault_api::app::{AppAuthz, StoreDirectory};
use gitvault_api::stores::{AnyOrgs, AnyRepos, AnyTokens};
use gitvault_api::ApiConfig;
use gitvault_api_actions::{ActionsBackend, MemActionsStore, OrgRepo};
use gitvault_audit::MemAuditLog;
use gitvault_auth::TokenAuthenticator;
use gitvault_core::ids::RepoId;
use gitvault_core::StorageError;
use gitvault_secrets::{AeadCodec, SecretCodec};

use crate::state::Full;

/// The engine as the application holds it.
pub type ActionsEngine = Engine<MemEngineStore, AnyLogStore>;

/// Deployment settings of the Actions engine.
#[derive(Clone, Debug, Default)]
pub struct ActionsConfig {
    /// The base URL runners reach the server at; `None` uses the web base.
    pub service_url: Option<String>,
    /// An existing directory for job logs; `None` keeps them in memory.
    pub root: Option<PathBuf>,
    /// The secrets keyring codec that seals the engine's keys; `None` uses
    /// a random key per process (sealed secrets then do not survive a
    /// restart).
    pub codec: Option<Arc<AeadCodec>>,
}

/// Job tokens issued for running jobs: handle → token hash, so a job's
/// token is revoked at its end.
#[derive(Default)]
pub struct JobTokens {
    next: AtomicU64,
    by_handle: Mutex<HashMap<u64, String>>,
}

impl JobTokens {
    /// Token ids of job tokens start here, away from other tokens' ids.
    pub const ID_BASE: u64 = 1 << 52;

    /// A new handle.
    ///
    /// # Returns
    /// The handle (from 1).
    pub fn allocate(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Remembers the token hash of a handle.
    ///
    /// # Parameters:
    /// - `handle`: from [`JobTokens::allocate`].
    /// - `hash`: the stored token's hash.
    pub fn remember(&self, handle: u64, hash: String) {
        self.by_handle.lock().unwrap_or_else(|e| e.into_inner()).insert(handle, hash);
    }

    /// Forgets a handle.
    ///
    /// # Parameters:
    /// - `handle`: the handle.
    ///
    /// # Returns
    /// The token hash, when the handle was known.
    pub fn take(&self, handle: u64) -> Option<String> {
        self.by_handle.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle)
    }
}

pub struct Stores {
    /// Workflow enable / disable states (the engine keeps workflow rows,
    /// not their states); no artifacts.
    pub store: MemActionsStore,
    /// The run engine.
    pub engine: ActionsEngine,
    /// Secrets and variables of repositories, organizations and
    /// environments.
    pub credentials: MemCredentials,
    /// Organization and repository Actions settings.
    pub settings: MemActionsConfig,
    /// The cache service: nothing writes caches yet, so it stays empty.
    pub caches: MemCaches,
    /// Job tokens to revoke.
    pub job_tokens: JobTokens,
}

impl Stores {
    /// Empty stores and an engine configured by `cfg`.
    ///
    /// # Parameters:
    /// - `web_base`: the web base (the default service URL).
    /// - `cfg`: the engine's settings.
    ///
    /// # Returns
    /// The stores.
    pub fn new(web_base: &str, cfg: ActionsConfig) -> Self {
        Stores {
            store: MemActionsStore::default(),
            engine: Self::engine(web_base, cfg),
            credentials: MemCredentials::per_owner(),
            settings: MemActionsConfig::default(),
            caches: MemCaches::default(),
            job_tokens: JobTokens::default(),
        }
    }

    /// A new engine.
    ///
    /// # Parameters:
    /// - `web_base`: the web base (the default service URL).
    /// - `cfg`: the engine's settings.
    ///
    /// # Returns
    /// The engine, with the workflow expression evaluator for job
    /// conditions.
    ///
    /// # Note
    /// Panics when the system has no randomness (the server cannot run
    /// safely without it).
    pub fn engine(web_base: &str, cfg: ActionsConfig) -> ActionsEngine {
        let url = cfg.service_url.unwrap_or_else(|| web_base.to_owned());
        let codec: Arc<dyn SecretCodec> = match cfg.codec {
            Some(c) => c,
            None => Arc::new(AeadCodec::ephemeral()),
        };
        Engine::new(
            MemEngineStore::default(),
            AnyLogStore::for_root(cfg.root),
            EngineConfig::new(&url),
            codec,
            Box::new(WorkflowConditions::default()),
        )
        .expect("system randomness")
    }
}

impl Full {
    /// `self` with the Actions engine configured by `cfg` (runs, runners
    /// and logs recorded before are dropped).
    ///
    /// # Parameters:
    /// - `cfg`: service URL, log root and secrets codec.
    ///
    /// # Returns
    /// The application.
    pub fn with_actions(mut self, cfg: ActionsConfig) -> Self {
        self.repo.actions.engine = Stores::engine(&self.core.config.web_base, cfg);
        self
    }
}

/// The runner endpoints and the dispatch in front of the API.
#[derive(Clone)]
pub struct RunnerEndpoints {
    service: Router,
}

impl RunnerEndpoints {
    /// The runner endpoints over `full`.
    ///
    /// # Parameters:
    /// - `full`: the application state.
    ///
    /// # Returns
    /// The dispatcher.
    pub fn new(full: Arc<Full>) -> Self {
        Self { service: Service::<Full>::routes().with_state(full) }
    }

    /// Middleware: requests [`ServicePath::matches`] classifies as the
    /// runner's go to the runner endpoints, everything else to the API.
    ///
    /// # Parameters:
    /// - `host`: the runner endpoints.
    /// - `req`: the request.
    /// - `next`: the API.
    ///
    /// # Returns
    /// The response.
    pub async fn dispatch(State(host): State<RunnerEndpoints>, req: Request, next: Next) -> Response {
        if ServicePath::matches(req.method(), req.uri().path(), req.headers()) {
            return host.service.oneshot(req).await.unwrap_or_else(|e| match e {});
        }
        next.run(req).await
    }
}

impl ActionsBackend for Full {
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = AppAuthz;
    type Dir = StoreDirectory<AnyRepos>;
    type Store = Full;
    type Runs = Full;
    type RunSvc = Full;
    type Runners = ActionsEngine;
    type Signer = ActionsEngine;
    type Keys = ActionsEngine;
    type Creds = MemCredentials;
    type Dispatch = Full;
    type Settings = MemActionsConfig;
    type Caches = MemCaches;
    type Orgs = AnyOrgs;
    type Audit = MemAuditLog;

    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn directory(&self) -> &Self::Dir {
        &self.core.directory
    }
    fn store(&self) -> &Full {
        self
    }
    fn runs(&self) -> &Full {
        self
    }
    fn run_service(&self) -> &Full {
        self
    }
    fn runners(&self) -> &ActionsEngine {
        &self.repo.actions.engine
    }
    fn signer(&self) -> &ActionsEngine {
        &self.repo.actions.engine
    }
    fn keys(&self) -> &ActionsEngine {
        &self.repo.actions.engine
    }
    fn credentials(&self) -> &MemCredentials {
        &self.repo.actions.credentials
    }
    fn dispatcher(&self) -> &Full {
        self
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn settings(&self) -> &MemActionsConfig {
        &self.repo.actions.settings
    }
    fn caches(&self) -> &MemCaches {
        &self.repo.actions.caches
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn audit(&self) -> &MemAuditLog {
        &self.people.audit_log
    }
    fn repo_org(&self, repo: RepoId) -> Option<u64> {
        let row = super::repo_row(self, repo)?;
        (row.owner_kind == gitvault_repos::model::AccountKind::Organization).then_some(row.owner_id)
    }
    fn org_repositories(&self, org: u64) -> Vec<OrgRepo> {
        use gitvault_repos::RepoStore;
        let rows = gitvault_api::stores::wait_now(self.core.repos.list_by_owner(org)).and_then(Result::ok).unwrap_or_default();
        rows.into_iter()
            .filter(|r| r.active)
            .map(|r| OrgRepo {
                id: r.id.get(),
                full_name: format!("{}/{}", r.owner_login, r.name),
                public: r.visibility == gitvault_repos::model::Visibility::Public,
                json: self.repository_json(r.id),
            })
            .collect()
    }
    fn user_login(&self, user_id: u64) -> Option<String> {
        self.people.accounts.users.store.user_now(user_id).map(|u| u.login)
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn repo_public(&self, repo: RepoId) -> bool {
        super::repo_is_public(self, repo)
    }
    /// Runs held for a fork pull request approval are released only by
    /// `POST .../approve`, never by a re-run.
    fn run_flags(&self, _repo: RepoId) -> RunFlags {
        RunFlags { hold_untrusted_workflows: true, ..RunFlags::default() }
    }
    fn user_json(&self, user_id: u64) -> Value {
        crate::mount::people::simple_user_json(self, user_id)
    }
    fn repository_json(&self, repo: RepoId) -> Value {
        super::simple_repository_json(self, repo).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
    }
    fn team_json(&self, team: u64) -> Value {
        super::environments::EnvironmentLookups::team_json(self, team)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null)
    }
    /// The environments of `gitvault-api-environments`.
    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        use gitvault_environments::EnvironmentStore;
        let found = self.repo.environments.environments.find(repo, name);
        async move { Ok(found.await?.map(|e| e.id)) }
    }
}
