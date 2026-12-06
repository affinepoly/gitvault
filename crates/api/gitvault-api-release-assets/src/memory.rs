//! An in-memory backend for tests and development.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_api::releases::{MemReleases, Release};
use gitvault_blobs::{BlobStore, MemBlobStore};
use gitvault_core::ids::RepoId;
use gitvault_release_assets::MemAssets;

use crate::ReleaseAssetsBackend;

/// Any API backend plus in-memory releases and assets and a blob store
/// (`MemBlobStore` by default; `LocalFsBlobStore` works too).
pub struct MemReleaseAssets<A, S = MemBlobStore> {
    pub api: A,
    pub releases: MemReleases,
    pub assets: MemAssets,
    pub blobs: S,
    pub now: AtomicI64,
    /// Releases treated as immutable.
    pub immutable: Mutex<HashSet<u64>>,
    /// Repositories with anonymous downloads disabled.
    pub no_anonymous_downloads: Mutex<HashSet<RepoId>>,
}

impl<A, S> MemReleaseAssets<A, S> {
    pub fn new(api: A, blobs: S, now: i64) -> Self {
        Self {
            api,
            releases: MemReleases::default(),
            assets: MemAssets::default(),
            blobs,
            now: AtomicI64::new(now),
            immutable: Mutex::default(),
            no_anonymous_downloads: Mutex::default(),
        }
    }
}

impl<A: gitvault_api::Backend, S: BlobStore> ReleaseAssetsBackend for MemReleaseAssets<A, S> {
    type Api = A;
    type Releases = MemReleases;
    type Assets = MemAssets;
    type Blobs = S;

    fn api(&self) -> &A {
        &self.api
    }
    fn releases(&self) -> &MemReleases {
        &self.releases
    }
    fn assets(&self) -> &MemAssets {
        &self.assets
    }
    fn blobs(&self) -> &S {
        &self.blobs
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
    fn release_immutable(&self, release: &Release) -> bool {
        self.immutable.lock().unwrap().contains(&release.id)
    }
    fn anonymous_release_download_disabled(&self, repo: RepoId) -> bool {
        self.no_anonymous_downloads.lock().unwrap().contains(&repo)
    }
}
