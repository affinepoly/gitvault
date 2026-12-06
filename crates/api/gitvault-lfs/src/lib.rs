//! Git LFS.
//!
//! Routes, under the legacy internal prefix `/lfs/{owner}/{repo}` (the git
//! host's `/{owner}/{repo}.git/info/lfs/...` maps there, see
//! [`rewrite_public_path`]):
//!
//! | Method | Path | Source |
//! |---|---|---|
//! | POST | `/lfs/{owner}/{repo}/objects/batch` | `app/api/lfs.rb:75` |
//! | GET | `/lfs/{owner}/{repo}/_ping` | `lfs.rb:304` |
//! | PUT | `/lfs/{owner}/{repo}/objects/{oid}` | basic transfer upload (new, see below) |
//! | GET | `/lfs/{owner}/{repo}/objects/{oid}` | basic transfer download (new) |
//! | POST | `/lfs/{owner}/{repo}/objects/{oid}/verify` | verify action (`lfs.rb:265` confirm) |
//! | GET, POST | `/lfs/{owner}/{repo}/locks` | locking API (new) |
//! | POST | `/lfs/{owner}/{repo}/locks/verify` | locking API (new) |
//! | POST | `/lfs/{owner}/{repo}/locks/{id}/unlock` | locking API (new) |
//!
//! Legacy hands out signed S3/Azure URLs (`Storage::LfsPolicy`,
//! `S3Policy#lfs_upload_link`) and a separate lfs-server confirms uploads
//! (`verify_url`, `confirm`). The rewrite stores objects in the
//! [`BlobStore`] port and serves the basic transfer adapter itself: batch
//! actions point at the transfer routes with a short-lived `RemoteAuth`
//! token scoped to the repository, the operation and the oid
//! ([`token`]). An upload is hashed while it streams and marked verified
//! only when it matches the oid and size.
//!
//! Legacy has no locking API (lfs-server owned it); [`locks`] implements the
//! Git LFS locking API specification over the [`LockStore`] port.
//!
//! Authentication: Basic with a token (the git host's
//! [`gitvault_git_http::access::parse_credentials`]), `token`/`Bearer`
//! headers, or a `RemoteAuth` transfer token. Bad credentials are a 403
//! "Bad credentials" (`reject_for_bad_credentials!`, `lfs.rb:388`), an
//! anonymous request that needs credentials a 401 with `LFS-Authenticate`.

mod body;
mod handlers;
pub mod locks;
pub mod memory;
pub mod schema;
pub mod store;
pub mod token;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_blobs::BlobStore;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;
use gitvault_git_http::GitRepo;

pub use store::{LfsObject, LfsObjectStore, Lock, LockStore, MemLfsObjects, MemLocks, ObjectState};

/// `MEDIA_MIME_TYPES` (`lfs.rb:45`).
pub const LFS_MEDIA_TYPE: &str = "application/vnd.git-lfs+json";
/// `Media::Blob::BATCH_LIMIT` (`packages/data/app/models/media/blob.rb:12`).
pub const BATCH_LIMIT: usize = 100;
/// `Storage::Uploadable::MAX_ASSET_SIZE` (`uploadable.rb:265`), the default
/// `max_blob_size` (`media/blob.rb:1042`).
pub const MAX_ASSET_SIZE: u64 = 5 * 1024 * 1024 * 1024;

/// A repository as LFS sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsRepo {
    pub repo: GitRepo,
    /// Objects belong to the repository network, so forks share them
    /// (`media_blobs.repository_network_id`).
    pub network_id: u64,
    /// `repository.git_lfs_enabled?`.
    pub lfs_enabled: bool,
    /// `repo.access.disabled?` (`lfs.rb:367`).
    pub disabled: bool,
}

impl LfsRepo {
    pub fn id(&self) -> RepoId {
        self.repo.info.id
    }
}

/// The billing SKU an operation counts against (`SKUS`, `lfs.rb:543`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sku {
    Bandwidth,
    Storage,
}

impl Sku {
    pub fn as_str(self) -> &'static str {
        match self {
            Sku::Bandwidth => "git_lfs_bandwidth",
            Sku::Storage => "git_lfs_storage",
        }
    }
}

/// Budgets and plan limits (`Media::Blob.budget_exceeded?`,
/// `plan_limit(:media_blob_max_size)`).
pub trait LfsQuota: Send + Sync {
    fn budget_exceeded(&self, sku: Sku, repo: RepoId, actor: Option<u64>) -> impl Future<Output = bool> + Send + '_;

    /// Largest object a new upload may have.
    fn max_blob_size(&self, _repo: RepoId) -> u64 {
        MAX_ASSET_SIZE
    }
}

/// No budgets and the default size limit.
pub struct NoQuota;

impl LfsQuota for NoQuota {
    fn budget_exceeded(&self, _: Sku, _: RepoId, _: Option<u64>) -> impl Future<Output = bool> + Send + '_ {
        std::future::ready(false)
    }
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct LfsSettings {
    /// Base of the action URLs: `GitVault.url` (`https://gitvault.com`);
    /// hrefs are `<base>/<owner>/<repo>.git/info/lfs/objects/<oid>`.
    pub server_url: String,
    /// `default_documentation_url` (`lfs.rb:610`): `GitVault.contact_support_url`.
    pub documentation_url: String,
    /// `GitVault.git_lfs_config_enabled?`.
    pub enabled: bool,
    /// Key for transfer tokens. Must be secret and stable across replicas.
    pub token_secret: Vec<u8>,
    /// Lifetime of transfer tokens and action links, in seconds.
    pub action_ttl: u64,
}

impl Default for LfsSettings {
    fn default() -> Self {
        Self {
            server_url: "https://gitvault.com".into(),
            documentation_url: "https://support.gitvault.com/contact".into(),
            enabled: true,
            token_secret: Vec::new(),
            action_ttl: 3600,
        }
    }
}

/// What the LFS handlers need.
pub trait LfsBackend: Send + Sync + 'static {
    type Authz: Authorizer;
    type Authn: Authenticator;
    type Objects: LfsObjectStore;
    type Locks: LockStore;
    type Blobs: BlobStore;
    type Quota: LfsQuota;

    fn authz(&self) -> &Self::Authz;
    fn authn(&self) -> &Self::Authn;
    fn objects(&self) -> &Self::Objects;
    fn locks(&self) -> &Self::Locks;
    fn blobs(&self) -> &Self::Blobs;
    fn quota(&self) -> &Self::Quota;
    fn settings(&self) -> &LfsSettings;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// The repository `owner/name` (without `.git`), or `None`.
    fn resolve<'a>(&'a self, owner: &'a str, name: &'a str) -> impl Future<Output = Option<LfsRepo>> + Send + 'a;

    /// Display login of a user, for lock owners.
    fn login(&self, actor_id: u64) -> impl Future<Output = Option<String>> + Send + '_;
}

/// The routes.
pub fn routes<B: LfsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        .route("/lfs/{owner}/{repo}/objects/batch", post(batch::<B>))
        .route("/lfs/{owner}/{repo}/_ping", get(ping))
        .route("/lfs/{owner}/{repo}/objects/{oid}", get(download::<B>).put(upload::<B>))
        .route("/lfs/{owner}/{repo}/objects/{oid}/verify", post(verify::<B>))
        .route("/lfs/{owner}/{repo}/locks", get(locks::list::<B>).post(locks::create::<B>))
        .route("/lfs/{owner}/{repo}/locks/verify", post(locks::verify::<B>))
        .route("/lfs/{owner}/{repo}/locks/{id}/unlock", post(locks::unlock::<B>))
}

/// Maps the git host's public LFS path to the internal one:
/// `/{owner}/{repo}.git/info/lfs/<rest>` (`.git` optional) to
/// `/lfs/{owner}/{repo}/<rest>` (`Api::Lfs#this_repo_redirection`,
/// `lfs.rb:381`, and the `^lfs/` route in `lib/github/routers/api.rb`).
pub fn rewrite_public_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    let mut parts = rest.splitn(3, '/');
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts.next().filter(|s| !s.is_empty())?;
    let tail = parts.next()?.strip_prefix("info/lfs")?;
    if !(tail.is_empty() || tail.starts_with('/')) {
        return None;
    }
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    Some(format!("/lfs/{owner}/{repo}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_paths() {
        assert_eq!(rewrite_public_path("/o/r.git/info/lfs/objects/batch").as_deref(), Some("/lfs/o/r/objects/batch"));
        assert_eq!(rewrite_public_path("/o/r/info/lfs/locks").as_deref(), Some("/lfs/o/r/locks"));
        assert_eq!(rewrite_public_path("/o/r.git/info/refs"), None);
        assert_eq!(rewrite_public_path("/o/r.git/info/lfsx"), None);
        assert_eq!(rewrite_public_path("/o"), None);
    }
}
