//! Git over HTTP and SSH, and Git LFS, on the web host.
//!
//! - Smart HTTP (`gitvault-git-http`): `/{owner}/{repo}.git/info/refs`,
//!   `.../git-upload-pack` and `.../git-receive-pack` (`.git` optional).
//! - LFS (`gitvault-lfs`): `/{owner}/{repo}.git/info/lfs/...`, rewritten to
//!   the crate's internal `/lfs/{owner}/{repo}/...` routes.
//! - SSH (`gitvault-git-ssh`): `Full` is its backend; `gitvault-server`
//!   runs the listener.
//!
//! [`GitHost::dispatch`] sends these paths to their routers before the API
//! middleware (they authenticate git clients themselves, with the same
//! tokens). Pushes over both transports go through `UpdateRefService` with
//! `Full`'s [`gitvault_api::Backend`] stores, and relay the outbox
//! afterwards (activity, search), as API writes do.
//!
//! LFS objects are stored by [`LocalFsBlobStore`] under
//! [`GitConfig::lfs_root`]; without a root LFS answers that it is disabled.
//! Object and lock rows are in memory.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use tower::ServiceExt;

use gitvault_blobs::LocalFsBlobStore;
use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::FailClosedStatusChecks;
use gitvault_git::runner::GitRunner;
use gitvault_git::FlatLocator;
use gitvault_git_http::access::DeployKeyGrant;
use gitvault_git_http::{GitGuards, GitHttpBackend, GitHttpSettings, GitRepo};
use gitvault_git_ssh::{KeyOwner, RegisteredKey, SshBackend};
use gitvault_git_transport::GitTransport;
use gitvault_keys::ports::PublicKeyStore;
use gitvault_lfs::token::SshSubject;
use gitvault_lfs::{LfsBackend, LfsQuota, LfsRepo, LfsSettings, SshAuthentication, Sku};

use crate::stores::{AnyLfsLocks, AnyLfsObjects};
use gitvault_repo_admin::deploy_key::DeployKeyStore;
use gitvault_repos::store::{AccountLookup as _, RepoStore as _};

use crate::state::{Core, Full, Git};

/// Deployment settings of the git host.
#[derive(Clone, Debug)]
pub struct GitConfig {
    /// Transport limits (the web and docs bases are filled from the core
    /// configuration).
    pub http: GitHttpSettings,
    /// Where LFS objects are stored; `None` disables LFS.
    pub lfs_root: Option<PathBuf>,
    /// Key for LFS transfer and SSH batch tokens.
    pub lfs_token_secret: Vec<u8>,
    /// The largest LFS object accepted.
    pub lfs_max_object_bytes: u64,
}

impl Default for GitConfig {
    fn default() -> Self {
        Self {
            http: GitHttpSettings::default(),
            lfs_root: None,
            lfs_token_secret: Vec::new(),
            lfs_max_object_bytes: gitvault_lfs::MAX_ASSET_SIZE,
        }
    }
}

/// The LFS stores.
pub struct LfsStores {
    /// Object rows (`media_blobs`), per repository network.
    pub objects: AnyLfsObjects,
    /// File locks (Git LFS locking API).
    pub locks: AnyLfsLocks,
    /// Object contents on disk.
    pub blobs: LocalFsBlobStore,
    /// URLs, the token key and the global switch.
    pub settings: LfsSettings,
    /// The object size limit.
    pub quota: SizeLimit,
}

/// No budgets; one size limit for every repository.
pub struct SizeLimit(pub u64);

impl LfsQuota for SizeLimit {
    fn budget_exceeded(&self, _: Sku, _: RepoId, _: Option<u64>) -> impl std::future::Future<Output = bool> + Send + '_ {
        std::future::ready(false)
    }

    fn max_blob_size(&self, _repo: RepoId) -> u64 {
        self.0
    }
}

/// The git host's stores.
pub struct Stores {
    /// git upload-pack and receive-pack over the repositories on disk.
    pub transport: GitTransport<FlatLocator>,
    /// Limits and the web and docs bases of the messages.
    pub settings: GitHttpSettings,
    /// Push locks and the concurrency slots shared by HTTP and SSH.
    pub guards: GitGuards,
    /// Git LFS.
    pub lfs: LfsStores,
}

impl Stores {
    /// Stores over the core's repositories.
    ///
    /// # Parameters:
    /// - `core`: the core state (git root, web and docs bases).
    /// - `cfg`: the git host's settings.
    pub fn new(core: &Arc<Core>, cfg: GitConfig) -> Self {
        let web_base = core.config.web_base.trim_end_matches('/').to_owned();
        let settings = GitHttpSettings { web_base: web_base.clone(), docs_base: core.config.docs_base.clone(), ..cfg.http };
        let locator: FlatLocator = core.git.locator().clone();
        let lfs = LfsSettings {
            server_url: web_base,
            documentation_url: format!("{}/contact", core.config.docs_base.trim_end_matches('/')),
            enabled: cfg.lfs_root.is_some() && !cfg.lfs_token_secret.is_empty(),
            token_secret: cfg.lfs_token_secret,
            action_ttl: 3600,
        };
        Self {
            transport: GitTransport::new(GitRunner::new("git"), locator),
            guards: GitGuards::new(settings.max_concurrent),
            settings,
            lfs: LfsStores {
                objects: AnyLfsObjects::default(),
                locks: AnyLfsLocks::default(),
                blobs: LocalFsBlobStore::new(cfg.lfs_root.unwrap_or_default()),
                settings: lfs,
                quota: SizeLimit(cfg.lfs_max_object_bytes),
            },
        }
    }
}

/// The git host's routers and the dispatch in front of the API.
#[derive(Clone)]
pub struct GitHost {
    smart: Router,
    lfs: Router,
}

/// Which router a request path belongs to.
#[derive(Debug, PartialEq, Eq)]
pub enum GitPath {
    /// Smart HTTP.
    Smart,
    /// LFS, with the internal path.
    Lfs(String),
}

impl GitPath {
    /// Classifies `path`.
    ///
    /// # Parameters:
    /// - `path`: the request path, without the query.
    ///
    /// # Returns
    /// The router, or `None` for every other path.
    pub fn of(path: &str) -> Option<Self> {
        let parts: Vec<&str> = path.strip_prefix('/')?.split('/').collect();
        match parts.as_slice() {
            [o, r, "info", "refs"] | [o, r, "git-upload-pack"] | [o, r, "git-receive-pack"]
                if !o.is_empty() && !r.is_empty() =>
            {
                Some(GitPath::Smart)
            }
            [_, _, "info", "lfs", ..] => gitvault_lfs::rewrite_public_path(path).map(GitPath::Lfs),
            _ => None,
        }
    }
}

impl GitHost {
    /// The routers over `full`.
    ///
    /// # Parameters:
    /// - `full`: the application state.
    pub fn new(full: Arc<Full>) -> Self {
        Self { smart: gitvault_git_http::routes(full.clone()), lfs: gitvault_lfs::routes::<Full>().with_state(full) }
    }

    /// Middleware: git and LFS paths go to their routers, everything else
    /// to the API.
    ///
    /// # Parameters:
    /// - `host`: the routers.
    /// - `req`: the request.
    /// - `next`: the API.
    pub async fn dispatch(State(host): State<GitHost>, mut req: Request, next: Next) -> Response {
        match GitPath::of(req.uri().path()) {
            Some(GitPath::Smart) => host.smart.oneshot(req).await.unwrap_or_else(|e| match e {}),
            Some(GitPath::Lfs(internal)) => {
                let target = match req.uri().query() {
                    Some(q) => format!("{internal}?{q}"),
                    None => internal,
                };
                match target.parse() {
                    Ok(uri) => *req.uri_mut() = uri,
                    Err(_) => return next.run(req).await,
                }
                host.lfs.oneshot(req).await.unwrap_or_else(|e| match e {})
            }
            None => next.run(req).await,
        }
    }
}

impl Full {
    /// A repository by `owner/name`, active rows only.
    async fn git_repo(&self, owner: &str, name: &str) -> Option<(GitRepo, u64)> {
        let account = self.core.accounts.by_login(owner)?;
        let r = self.core.repos.find_by_name(account.id, name).await.ok()??;
        if !r.active {
            return None;
        }
        let repo = GitRepo { info: r.repo_info(), owner_id: r.owner_id, public: r.visibility.is_public() };
        Some((repo, r.network_id.0))
    }

    /// The user's login.
    fn user_login(&self, id: u64) -> Option<String> {
        self.people.accounts.users.store.user_now(id).map(|u| u.login)
    }

    /// Whether the user is suspended; unknown users count as suspended.
    fn user_suspended(&self, id: u64) -> bool {
        self.people.accounts.users.store.user_now(id).is_none_or(|u| u.is_suspended())
    }
}

impl GitHttpBackend for Full {
    type Locator = FlatLocator;
    type Refs = Git;
    type Tx = gitvault_api::app::PushDb;
    type Reconcile = <Full as gitvault_api::Backend>::Reconcile;
    type Authz = gitvault_api::app::AppAuthz;
    type Authn = <Full as gitvault_api::Backend>::Authn;
    type Protections = <Full as gitvault_api::Backend>::Protections;
    type Hooks = crate::hooks::AnyHooks;
    type Rulesets = <Full as gitvault_api::Backend>::Rulesets;
    type StatusChecks = FailClosedStatusChecks;

    fn transport(&self) -> &GitTransport<FlatLocator> {
        &self.git.transport
    }
    fn refs(&self) -> &Git {
        gitvault_api::Backend::refs(self)
    }
    fn tx(&self) -> &Self::Tx {
        gitvault_api::Backend::tx(self)
    }
    fn reconcile(&self) -> &Self::Reconcile {
        gitvault_api::Backend::reconcile(self)
    }
    fn authz(&self) -> &Self::Authz {
        gitvault_api::Backend::authz(self)
    }
    fn authn(&self) -> &Self::Authn {
        gitvault_api::Backend::authn(self)
    }
    fn protections(&self) -> &Self::Protections {
        gitvault_api::Backend::protections(self)
    }
    fn hooks(&self) -> &Self::Hooks {
        gitvault_api::Backend::hooks(self)
    }
    fn rulesets(&self) -> &Self::Rulesets {
        gitvault_api::Backend::rulesets(self)
    }
    fn status_checks(&self) -> &FailClosedStatusChecks {
        &FailClosedStatusChecks
    }
    fn settings(&self) -> &GitHttpSettings {
        &self.git.settings
    }
    async fn resolve<'a>(&'a self, owner: &'a str, name: &'a str) -> Option<GitRepo> {
        self.git_repo(owner, name).await.map(|(r, _)| r)
    }
    fn login(&self, actor_id: u64) -> impl std::future::Future<Output = Option<String>> + Send + '_ {
        std::future::ready(self.user_login(actor_id))
    }
    fn suspended(&self, user_id: u64) -> impl std::future::Future<Output = bool> + Send + '_ {
        std::future::ready(self.user_suspended(user_id))
    }
    fn guards(&self) -> &GitGuards {
        &self.git.guards
    }
    /// Activity, search and the other outbox consumers see the push.
    fn after_push(&self) -> impl std::future::Future<Output = ()> + Send + '_ {
        crate::mount::collab::outbox::relay(self)
    }
}

impl SshBackend for Full {
    async fn find_key<'a>(&'a self, fingerprint_sha256: &'a str) -> Option<RegisteredKey> {
        let user_key = self.people.keys.ports.public_keys.find_by_fingerprint(fingerprint_sha256).await.ok()?;
        if let Some(k) = user_key {
            let gitvault_keys::public_key::KeyOwner::User(user) = k.owner else { return None };
            return Some(RegisteredKey { id: k.id, owner: KeyOwner::User(user), key: k.key, verified: k.verified_at.is_some() });
        }
        let k = self.repo.repo_admin.keys.find_by_fingerprint(fingerprint_sha256).await.ok()??;
        Some(RegisteredKey {
            id: k.id,
            owner: KeyOwner::Deploy { repo: k.repository_id, read_only: k.read_only },
            key: k.key,
            verified: k.verified,
        })
    }

    fn lfs_authenticate<'a>(
        &'a self,
        repo: &'a GitRepo,
        key: &'a RegisteredKey,
        upload: bool,
    ) -> impl std::future::Future<Output = Option<String>> + Send + 'a {
        let subject = match key.owner {
            KeyOwner::User(id) => SshSubject::User(id),
            KeyOwner::Deploy { .. } => SshSubject::DeployKey(key.id),
        };
        let info = &repo.info;
        std::future::ready(SshAuthentication::json(
            &self.git.lfs.settings,
            &info.owner_login,
            &info.name,
            info.id,
            subject,
            upload,
            self.now(),
        ))
    }
}

impl LfsBackend for Full {
    type Authz = gitvault_api::app::AppAuthz;
    type Authn = <Full as gitvault_api::Backend>::Authn;
    type Objects = AnyLfsObjects;
    type Locks = AnyLfsLocks;
    type Blobs = LocalFsBlobStore;
    type Quota = SizeLimit;

    fn authz(&self) -> &Self::Authz {
        gitvault_api::Backend::authz(self)
    }
    fn authn(&self) -> &Self::Authn {
        gitvault_api::Backend::authn(self)
    }
    fn objects(&self) -> &AnyLfsObjects {
        &self.git.lfs.objects
    }
    fn locks(&self) -> &AnyLfsLocks {
        &self.git.lfs.locks
    }
    fn blobs(&self) -> &LocalFsBlobStore {
        &self.git.lfs.blobs
    }
    fn quota(&self) -> &SizeLimit {
        &self.git.lfs.quota
    }
    fn settings(&self) -> &LfsSettings {
        &self.git.lfs.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    async fn resolve<'a>(&'a self, owner: &'a str, name: &'a str) -> Option<LfsRepo> {
        let (repo, network_id) = self.git_repo(owner, name).await?;
        Some(LfsRepo { repo, network_id, lfs_enabled: true, disabled: false })
    }
    fn login(&self, actor_id: u64) -> impl std::future::Future<Output = Option<String>> + Send + '_ {
        std::future::ready(self.user_login(actor_id))
    }
    /// A user's key acts as the user unless suspended; a deploy key acts
    /// through its grant while it exists and is verified.
    async fn ssh_principal(&self, subject: SshSubject) -> Option<Principal> {
        match subject {
            SshSubject::User(id) => (!self.user_suspended(id)).then(|| Principal::actor(id)),
            SshSubject::DeployKey(id) => {
                let k = self.repo.repo_admin.keys.find(id).await.ok()??;
                k.verified.then(|| DeployKeyGrant { repo: k.repository_id, read_only: k.read_only }.principal())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_paths() {
        assert_eq!(GitPath::of("/octo/hello.git/info/refs"), Some(GitPath::Smart));
        assert_eq!(GitPath::of("/octo/hello/git-upload-pack"), Some(GitPath::Smart));
        assert_eq!(GitPath::of("/octo/hello.git/git-receive-pack"), Some(GitPath::Smart));
        assert_eq!(
            GitPath::of("/octo/hello.git/info/lfs/objects/batch"),
            Some(GitPath::Lfs("/lfs/octo/hello/objects/batch".into()))
        );
        for other in ["/users/octo", "/repos/octo/hello/git/refs", "/octo/hello", "//x/info/refs", "/octo/hello/info/refs/x"] {
            assert_eq!(GitPath::of(other), None, "{other}");
        }
    }
}
