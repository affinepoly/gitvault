//! Git smart HTTP: `git clone`, `git fetch` and `git push` against GitVault.
//!
//! Routes (under the git host, see [`routes`]):
//!
//! | Method | Path | Legacy |
//! |---|---|---|
//! | GET | `/{owner}/{repo}.git/info/refs?service=git-upload-pack` | babeld + gitauth `read` |
//! | GET | `/{owner}/{repo}.git/info/refs?service=git-receive-pack` | babeld + gitauth `write` |
//! | POST | `/{owner}/{repo}.git/git-upload-pack` | babeld + gitauth `read` |
//! | POST | `/{owner}/{repo}.git/git-receive-pack` | babeld + gitauth `write`, then `/_commit_refs` |
//!
//! The `.git` suffix is optional, as on the legacy host.
//!
//! - [`access`]: credentials (Basic, the token as password or as login with
//!   an empty / `x-oauth-basic` password) and the gitauth access check
//!   (`GitAuth::Authorization#check`) with its messages
//!   (`GitAuth::Failure#message`) and status codes.
//! - [`policy`]: the push policy that runs before the write path
//!   (`RefUpdatesPolicy#check_normal_repo`) and the per-ref rejection
//!   reasons and `remote:` messages (`RefUpdatesPolicy#check_rules`,
//!   `GitAuth::CommitRefs`).
//! - `push`: a push is received into an object quarantine, every ref update
//!   is dry-run through `UpdateRefService` against the quarantine, objects
//!   are migrated only when at least one update can succeed, and then each
//!   update is applied through the real `UpdateRefService` (authorize, rules,
//!   rulesets, workflow files, hooks, CAS, history + outbox). The client gets
//!   `ok` / `ng <reason>` per ref.
//!
//! Transport: `git upload-pack` / `git receive-pack --stateless-rpc
//! --advertise-refs` and `git upload-pack --stateless-rpc`, all through
//! `gitvault-git-transport` (and so `gitvault-git`'s runner, with an empty
//! environment). `git receive-pack` itself never runs for a push, so it can
//! never move a ref.
//!
//! Limits ([`GitHttpSettings`], [`GitGuards`]): responses stream from git
//! and push packfiles stream into the quarantine, so neither is held in
//! memory; the negotiation request, the command list and the packfile are
//! size-limited; every fetch and push has a deadline and takes one of a
//! fixed number of slots (more are refused with 503).
//!
//! [`RepoGate`] (account and repository checks) and [`PushReceiver`] (a
//! push through the write path) are shared with the SSH transport
//! (`gitvault-git-ssh`).

pub mod access;
mod body;
pub mod gate;
pub mod policy;
pub mod push;
mod routes;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RepoInfo, RulesetStore,
    StatusCheckOracle, Transactional,
};
use gitvault_git::RepoLocator;
use gitvault_git_transport::GitTransport;

pub use gate::RepoGate;
pub use push::PushReceiver;
pub use routes::routes;

/// A repository as the git host sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepo {
    pub info: RepoInfo,
    /// The owning account (for the "Your repository is disabled" message).
    pub owner_id: u64,
    pub public: bool,
}

impl GitRepo {
    /// `owner/name.git`, legacy `GitAuth::Target#path` for HTTP remotes.
    pub fn path(&self) -> String {
        format!("{}/{}.git", self.info.owner_login, self.info.name)
    }
}

/// Deployment settings, shared by the HTTP and SSH transports.
#[derive(Clone, Debug)]
pub struct GitHttpSettings {
    /// `GitVault.url`, such as `https://gitvault.com` (rulesets URL, the
    /// locked-repository message).
    pub web_base: String,
    /// Docs base, such as `https://docs.gitvault.com` (links in rule messages).
    pub docs_base: String,
    /// Largest upload-pack request (fetch negotiation) accepted, after
    /// decompression. These are the only request bodies held in memory.
    pub max_negotiation_bytes: usize,
    /// Largest packfile a push may send (legacy `receive.maxsize`, 2 GiB).
    /// Packs are streamed into the quarantine, never held in memory.
    pub max_pack_bytes: u64,
    /// Largest command list (ref updates and push options) of a push.
    pub max_command_bytes: usize,
    /// How long one git operation may take: a fetch's whole response, or a
    /// push until its objects are unpacked. Once a push starts writing refs
    /// it runs to completion.
    pub timeout: Duration,
    /// How many fetches and pushes may run at once, over HTTP and SSH
    /// together; more are refused (HTTP 503) instead of queued.
    pub max_concurrent: usize,
}

impl Default for GitHttpSettings {
    fn default() -> Self {
        Self {
            web_base: "https://gitvault.com".into(),
            docs_base: "https://docs.gitvault.com".into(),
            max_negotiation_bytes: 16 * 1024 * 1024,
            max_pack_bytes: 2 * 1024 * 1024 * 1024,
            max_command_bytes: 1024 * 1024,
            timeout: Duration::from_secs(600),
            max_concurrent: 32,
        }
    }
}

/// Per-process state the transports share: one push at a time per
/// repository, and the cap on concurrent git operations.
pub struct GitGuards {
    locks: push::RepoLocks,
    slots: Arc<Semaphore>,
}

impl GitGuards {
    /// Guards allowing `max_concurrent` operations at once.
    ///
    /// # Parameters:
    /// - `max_concurrent`: [`GitHttpSettings::max_concurrent`] (at least 1).
    pub fn new(max_concurrent: usize) -> Self {
        Self { locks: push::RepoLocks::default(), slots: Arc::new(Semaphore::new(max_concurrent.max(1))) }
    }

    /// A slot for one fetch or push, released when dropped.
    ///
    /// # Returns
    /// `None` when every slot is taken: the caller refuses the operation.
    pub fn slot(&self) -> Option<OwnedSemaphorePermit> {
        self.slots.clone().try_acquire_owned().ok()
    }

    /// The push lock of a repository (fundamental 05, decision 5).
    ///
    /// # Parameters:
    /// - `repo`: the repository pushed to.
    pub fn push_lock(&self, repo: gitvault_core::ids::RepoId) -> Arc<tokio::sync::Mutex<()>> {
        self.locks.get(repo)
    }
}

/// Everything the git host needs. The write-path types are the ones the API
/// uses, so a push and an API ref update are checked by the same code.
pub trait GitHttpBackend: Send + Sync + 'static {
    type Locator: RepoLocator + Send + Sync;
    type Refs: RefStore + RefReader + Send + Sync;
    type Tx: Transactional + Send + Sync;
    type Reconcile: ReconcileQueue + Send + Sync;
    type Authz: Authorizer;
    type Authn: Authenticator;
    type Protections: ProtectionStore + Send + Sync;
    type Hooks: PreReceiveHooks + Send + Sync;
    type Rulesets: RulesetStore + Send + Sync;
    type StatusChecks: StatusCheckOracle + Send + Sync;

    fn transport(&self) -> &GitTransport<Self::Locator>;
    fn refs(&self) -> &Self::Refs;
    fn tx(&self) -> &Self::Tx;
    fn reconcile(&self) -> &Self::Reconcile;
    fn authz(&self) -> &Self::Authz;
    fn authn(&self) -> &Self::Authn;
    fn protections(&self) -> &Self::Protections;
    fn hooks(&self) -> &Self::Hooks;
    fn rulesets(&self) -> &Self::Rulesets;
    fn status_checks(&self) -> &Self::StatusChecks;
    fn settings(&self) -> &GitHttpSettings;

    /// The active repository `owner/name` (case-insensitive, without `.git`),
    /// or `None` if there is none.
    fn resolve<'a>(&'a self, owner: &'a str, name: &'a str) -> impl Future<Output = Option<GitRepo>> + Send + 'a;

    /// The display login of a user or bot, for "Permission to ... denied to
    /// <login>.".
    fn login(&self, actor_id: u64) -> impl Future<Output = Option<String>> + Send + '_;

    /// Whether the user is suspended (or disabled): such accounts may not
    /// use git at all (legacy `:suspended`).
    ///
    /// # Parameters:
    /// - `user_id`: the signed-in person behind the credential.
    ///
    /// # Note
    /// An account the store cannot find counts as suspended (fail closed).
    fn suspended(&self, user_id: u64) -> impl Future<Output = bool> + Send + '_;

    /// The transports' shared guards (push locks, concurrency slots).
    fn guards(&self) -> &GitGuards;

    /// Runs after a push wrote at least one ref, before the client gets its
    /// report: the in-memory application relays its outbox here.
    fn after_push(&self) -> impl Future<Output = ()> + Send + '_ {
        std::future::ready(())
    }
}
