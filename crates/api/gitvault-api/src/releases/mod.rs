//! Release endpoints, ported from `app/api/repository_releases.rb`: list,
//! get, get by tag, latest, create, update and delete. Assets, release notes
//! generation, discussions and reactions are not ported.
//!
//! The model follows `packages/releases/app/models/release.rb`; the JSON is
//! `release_hash` (`app/api/serializer/repositories_dependency.rb:1088`).
//! Releases are stored through the [`ReleaseStore`] port; [`MemReleases`] is
//! the in-memory adapter. Tags for published releases are created through the
//! `UpdateRefService` write path, so protections and hooks apply.
//!
//! [`ReleasesBackend`] adds the store, a clock and an author lookup to
//! `Backend`. [`WithReleases`] wraps any `Backend` with those. Mount with
//! `.merge(releases::routes::<B>().with_state(backend))`.

mod handlers;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::routing::get;
use axum::Router;
use serde_json::Value;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_git::compare::CompareReader;

use crate::branches::BranchesBackend;
use crate::platform::clock::Clock;
use crate::{ApiConfig, Backend};

/// Legacy `Release::UNTAGGED_PREFIX`.
pub const UNTAGGED_PREFIX: &str = "untagged-";
/// Legacy `Release::BODY_CHAR_LIMIT`.
pub const BODY_CHAR_LIMIT: usize = 125_000;
/// Legacy `validates :name, bytesize: { maximum: 1024 }`.
pub const NAME_MAX_BYTES: usize = 1024;

/// A release row (legacy `releases` table, without assets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Assigned by the store on insert.
    pub id: u64,
    pub repo: RepoId,
    /// For drafts, an `untagged-<hex>` placeholder; the requested tag is in
    /// `pending_tag`.
    pub tag_name: String,
    pub pending_tag: Option<String>,
    /// `None` means the repository's default branch.
    pub target_commitish: Option<String>,
    pub name: Option<String>,
    pub body: Option<String>,
    pub draft: bool,
    pub prerelease: bool,
    pub author_id: u64,
    /// Seconds since the epoch.
    pub created_at: u64,
    pub updated_at: u64,
    pub published_at: Option<u64>,
}

impl Release {
    pub fn published(&self) -> bool {
        !self.draft
    }

    /// Legacy `exposed_tag_name`.
    pub fn exposed_tag_name(&self) -> &str {
        if self.draft {
            self.pending_tag.as_deref().unwrap_or("")
        } else {
            &self.tag_name
        }
    }

    /// Legacy `RepositoryLatestRelease#release_allowed_as_latest`.
    pub fn allowed_as_latest(&self) -> bool {
        !self.draft && !self.prerelease
    }
}

/// Persistence for releases and the repository's explicit latest release
/// (legacy `repository_latest_releases`).
pub trait ReleaseStore: Send + Sync {
    /// Every release of the repository, in insertion order.
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Release>, StorageError>> + Send + '_;
    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Release>, StorageError>> + Send + '_;
    /// Stores a new release and returns it with its id. Fails with
    /// `StorageError::Conflict`-like errors when the tag is taken (legacy
    /// unique index on `(repository_id, tag_name)`).
    fn insert(&self, release: Release) -> impl Future<Output = Result<Release, StorageError>> + Send + '_;
    fn update(&self, release: Release) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// `true` when a row was removed.
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    fn latest_id(&self, repo: RepoId) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_;
    fn set_latest_id(
        &self,
        repo: RepoId,
        id: Option<u64>,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

#[derive(Default)]
struct MemState {
    next_id: u64,
    rows: Vec<Release>,
    latest: HashMap<RepoId, u64>,
}

/// In-memory `ReleaseStore`.
#[derive(Default)]
pub struct MemReleases {
    state: Mutex<MemState>,
}

impl MemReleases {
    pub fn all(&self) -> Vec<Release> {
        self.state.lock().unwrap().rows.clone()
    }
}

impl ReleaseStore for MemReleases {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Release>, StorageError>> + Send + '_ {
        let rows = self.state.lock().unwrap().rows.iter().filter(|r| r.repo == repo).cloned().collect();
        std::future::ready(Ok(rows))
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Release>, StorageError>> + Send + '_ {
        let row = self.state.lock().unwrap().rows.iter().find(|r| r.repo == repo && r.id == id).cloned();
        std::future::ready(Ok(row))
    }

    fn insert(&self, mut release: Release) -> impl Future<Output = Result<Release, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = if s.rows.iter().any(|r| r.repo == release.repo && r.tag_name == release.tag_name) {
            Err(StorageError::Conflict { table: "releases" })
        } else {
            s.next_id += 1;
            release.id = s.next_id;
            s.rows.push(release.clone());
            Ok(release)
        };
        std::future::ready(res)
    }

    fn update(&self, release: Release) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = match s.rows.iter_mut().find(|r| r.repo == release.repo && r.id == release.id) {
            Some(row) => {
                *row = release;
                Ok(())
            }
            None => Err(StorageError::Other("release not found".into())),
        };
        std::future::ready(res)
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.rows.len();
        s.rows.retain(|r| !(r.repo == repo && r.id == id));
        let removed = s.rows.len() != before;
        if s.latest.get(&repo) == Some(&id) {
            s.latest.remove(&repo);
        }
        std::future::ready(Ok(removed))
    }

    fn latest_id(&self, repo: RepoId) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.state.lock().unwrap().latest.get(&repo).copied()))
    }

    fn set_latest_id(
        &self,
        repo: RepoId,
        id: Option<u64>,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        match id {
            Some(id) => {
                s.latest.insert(repo, id);
            }
            None => {
                s.latest.remove(&repo);
            }
        }
        std::future::ready(Ok(()))
    }
}

/// What the release endpoints need beyond `Backend`. Commit resolution for
/// `target_commitish` uses the compare port.
pub trait ReleasesBackend: BranchesBackend {
    type Releases: ReleaseStore;
    type Clock: Clock;

    fn releases(&self) -> &Self::Releases;
    fn clock(&self) -> &Self::Clock;

    /// `simple_user_hash(release.author)`. Users are not modelled in this
    /// crate, so the default is `null`.
    fn author_json(&self, _author_id: u64) -> Value {
        Value::Null
    }

    /// `release_hash`'s `assets` (`release_asset_hash` of each uploaded
    /// asset). Release assets are another crate; the default is none.
    fn assets_json<'a>(
        &'a self,
        _repo: &'a RepoInfo,
        _release: &'a Release,
    ) -> impl std::future::Future<Output = Vec<Value>> + Send + 'a {
        std::future::ready(Vec::new())
    }

    /// Called before a release row is deleted, to delete what depends on it
    /// (legacy `has_many :release_assets, dependent: :destroy`). An error
    /// keeps the release and answers 500.
    fn release_deleting<'a>(
        &'a self,
        _repo: &'a RepoInfo,
        _release: &'a Release,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send + 'a {
        std::future::ready(Ok(()))
    }

    /// `GitVault.api_upload_prefix`. Defaults to the API base with `api.`
    /// replaced by `uploads.`.
    fn upload_base(&self) -> String {
        let api = &self.config().api_base;
        match api.split_once("://") {
            Some((scheme, rest)) => match rest.strip_prefix("api.") {
                Some(host) => format!("{scheme}://uploads.{host}"),
                None => api.clone(),
            },
            None => api.clone(),
        }
    }
}

/// A `Backend` plus a release store and a clock.
pub struct WithReleases<B, S, C> {
    pub base: B,
    pub releases: S,
    pub clock: C,
}

impl<B: Backend, S: Send + Sync + 'static, C: Send + Sync + 'static> Backend for WithReleases<B, S, C> {
    type Refs = B::Refs;
    type Tx = B::Tx;
    type Reconcile = B::Reconcile;
    type Authz = B::Authz;
    type Authn = B::Authn;
    type Dir = B::Dir;
    type Protections = B::Protections;
    type Hooks = B::Hooks;
    type Rulesets = B::Rulesets;

    fn refs(&self) -> &Self::Refs {
        self.base.refs()
    }
    fn tx(&self) -> &Self::Tx {
        self.base.tx()
    }
    fn reconcile(&self) -> &Self::Reconcile {
        self.base.reconcile()
    }
    fn authz(&self) -> &Self::Authz {
        self.base.authz()
    }
    fn authn(&self) -> &Self::Authn {
        self.base.authn()
    }
    fn directory(&self) -> &Self::Dir {
        self.base.directory()
    }
    fn protections(&self) -> &Self::Protections {
        self.base.protections()
    }
    fn hooks(&self) -> &Self::Hooks {
        self.base.hooks()
    }
    fn rulesets(&self) -> &Self::Rulesets {
        self.base.rulesets()
    }
    fn config(&self) -> &ApiConfig {
        self.base.config()
    }
}

impl<B, S, C> BranchesBackend for WithReleases<B, S, C>
where
    B: BranchesBackend,
    S: Send + Sync + 'static,
    C: Send + Sync + 'static,
{
    type Compare = B::Compare;
    fn compare(&self) -> &Self::Compare {
        self.base.compare()
    }
}

impl<B, S, C> ReleasesBackend for WithReleases<B, S, C>
where
    B: BranchesBackend,
    S: ReleaseStore + 'static,
    C: Clock + 'static,
    B::Compare: CompareReader,
{
    type Releases = S;
    type Clock = C;
    fn releases(&self) -> &S {
        &self.releases
    }
    fn clock(&self) -> &C {
        &self.clock
    }
}

/// The routes, without state.
pub fn routes<B: ReleasesBackend>() -> Router<Arc<B>> {
    Router::new()
        // repos/list-releases, repos/create-release
        .route(
            "/repositories/{id}/releases",
            get(handlers::list::<B>).post(handlers::create::<B>),
        )
        // repos/get-latest-release
        .route("/repositories/{id}/releases/latest", get(handlers::latest::<B>))
        // repos/get-release-by-tag
        .route("/repositories/{id}/releases/tags/{*tag}", get(handlers::by_tag::<B>))
        // repos/get-release, repos/update-release (PATCH, POST), repos/delete-release
        .route(
            "/repositories/{id}/releases/{release_id}",
            get(handlers::get_one::<B>)
                .patch(handlers::update::<B>)
                .post(handlers::update::<B>)
                .delete(handlers::delete::<B>),
        )
}
