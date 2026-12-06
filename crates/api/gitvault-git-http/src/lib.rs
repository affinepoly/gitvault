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
//! `gitvault-git-transport` (and so `gitvault-git`'s runner). `git
//! receive-pack` itself never runs for a push, so it can never move a ref.

pub mod access;
pub mod policy;
mod push;
mod routes;

use std::future::Future;

use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RepoInfo, RulesetStore,
    StatusCheckOracle, Transactional,
};
use gitvault_git::RepoLocator;
use gitvault_git_transport::GitTransport;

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

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct GitHttpSettings {
    /// `GitVault.url`, such as `https://gitvault.com` (rulesets URL, the
    /// locked-repository message).
    pub web_base: String,
    /// Docs base, such as `https://docs.gitvault.com` (links in rule messages).
    pub docs_base: String,
    /// Largest request body accepted, after decompression. Requests and
    /// responses are buffered in memory (see the crate's parity notes).
    pub max_request_bytes: usize,
}

impl Default for GitHttpSettings {
    fn default() -> Self {
        Self {
            web_base: "https://gitvault.com".into(),
            docs_base: "https://docs.gitvault.com".into(),
            max_request_bytes: 512 * 1024 * 1024,
        }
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
}
