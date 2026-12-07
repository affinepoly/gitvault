//! `gitvault-api-release-assets`: upload, list, get/download, edit and
//! delete release assets, over `gitvault_api`'s release store.
//!
//! The release hooks of `state.rs` land here: a release's JSON lists its
//! uploaded assets ([`assets_json`]), and deleting a release deletes its
//! assets and the blobs no other asset uses ([`release_deleting`]).
//!
//! Asset rows are in memory or in MySQL (`release_assets`, [`AppAssets`]);
//! the content is in memory or under the LFS root on disk
//! (`<GITVAULT_LFS_ROOT>/release-assets`, [`AppBlobs`]).

use std::future::Future;

use serde_json::Value;

use gitvault_api::releases::Release;
use gitvault_api::stores::AnyReleases;
use gitvault_blobs::{BlobError, BlobRead, BlobStore, ByteSource, LocalFsBlobStore, MemBlobStore, Namespace, PutOptions, StoredBlob};
use gitvault_release_assets::{AssetStore, MemAssets, ReleaseAsset};
use gitvault_api_release_assets::serial::asset_body;
use gitvault_api_release_assets::ReleaseAssetsBackend;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_core::StorageError;
use gitvault_store_mysql::releases::MysqlAssetStore;

use crate::state::Full;

/// Asset rows: in memory, or `release_assets`.
pub enum AppAssets {
    Memory(MemAssets),
    Mysql(MysqlAssetStore),
}

impl Default for AppAssets {
    fn default() -> Self {
        Self::Memory(MemAssets::default())
    }
}

impl AssetStore for AppAssets {
    async fn list_for_release(&self, repo: RepoId, release_id: u64) -> Result<Vec<ReleaseAsset>, StorageError> {
        match self {
            Self::Memory(s) => s.list_for_release(repo, release_id).await,
            Self::Mysql(s) => s.list_for_release(repo, release_id).await,
        }
    }

    async fn get(&self, repo: RepoId, id: u64) -> Result<Option<ReleaseAsset>, StorageError> {
        match self {
            Self::Memory(s) => s.get(repo, id).await,
            Self::Mysql(s) => s.get(repo, id).await,
        }
    }

    async fn insert(&self, asset: ReleaseAsset, replacing: Option<u64>) -> Result<ReleaseAsset, StorageError> {
        match self {
            Self::Memory(s) => s.insert(asset, replacing).await,
            Self::Mysql(s) => s.insert(asset, replacing).await,
        }
    }

    async fn update(&self, asset: ReleaseAsset, replacing: Option<u64>) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => s.update(asset, replacing).await,
            Self::Mysql(s) => s.update(asset, replacing).await,
        }
    }

    async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        match self {
            Self::Memory(s) => s.delete(repo, id).await,
            Self::Mysql(s) => s.delete(repo, id).await,
        }
    }

    async fn delete_for_release(&self, repo: RepoId, release_id: u64) -> Result<Vec<ReleaseAsset>, StorageError> {
        match self {
            Self::Memory(s) => s.delete_for_release(repo, release_id).await,
            Self::Mysql(s) => s.delete_for_release(repo, release_id).await,
        }
    }

    async fn record_download(&self, repo: RepoId, id: u64) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => s.record_download(repo, id).await,
            Self::Mysql(s) => s.record_download(repo, id).await,
        }
    }

    async fn blob_in_use<'a>(&'a self, blob_oid: &'a str) -> Result<bool, StorageError> {
        match self {
            Self::Memory(s) => s.blob_in_use(blob_oid).await,
            Self::Mysql(s) => s.blob_in_use(blob_oid).await,
        }
    }
}

/// Asset content: in memory, or on disk.
pub enum AppBlobs {
    Memory(MemBlobStore),
    Local(LocalFsBlobStore),
}

impl Default for AppBlobs {
    fn default() -> Self {
        Self::Memory(MemBlobStore::default())
    }
}

impl BlobStore for AppBlobs {
    #[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
    fn put<S: ByteSource>(&self, ns: Namespace, src: S, opts: PutOptions) -> impl Future<Output = Result<StoredBlob, BlobError>> + Send {
        async move {
            match self {
                Self::Memory(b) => b.put(ns, src, opts).await,
                Self::Local(b) => b.put(ns, src, opts).await,
            }
        }
    }

    async fn stat<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<Option<u64>, BlobError> {
        match self {
            Self::Memory(b) => b.stat(ns, oid).await,
            Self::Local(b) => b.stat(ns, oid).await,
        }
    }

    async fn open<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<Option<BlobRead>, BlobError> {
        match self {
            Self::Memory(b) => b.open(ns, oid).await,
            Self::Local(b) => b.open(ns, oid).await,
        }
    }

    async fn delete<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<bool, BlobError> {
        match self {
            Self::Memory(b) => b.delete(ns, oid).await,
            Self::Local(b) => b.delete(ns, oid).await,
        }
    }
}

#[derive(Default)]
pub struct Stores {
    pub assets: AppAssets,
    pub blobs: AppBlobs,
}

impl ReleaseAssetsBackend for Full {
    type Api = Full;
    type Releases = AnyReleases;
    type Assets = AppAssets;
    type Blobs = AppBlobs;

    fn api(&self) -> &Full {
        self
    }
    fn releases(&self) -> &AnyReleases {
        &self.core.releases
    }
    fn assets(&self) -> &AppAssets {
        &self.repo.release_assets.assets
    }
    fn blobs(&self) -> &AppBlobs {
        &self.repo.release_assets.blobs
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn user_json(&self, user_id: u64) -> Value {
        crate::mount::people::simple_user_json(self, user_id)
    }
}

/// `release_hash`'s `assets`: `release.uploaded_assets`
/// (`repositories_dependency.rb:1100-1104`), as `release_asset_hash`.
pub async fn assets_json(full: &Full, repo: &RepoInfo, release: &Release) -> Vec<Value> {
    let Ok(rows) = full.repo.release_assets.assets.list_for_release(repo.id, release.id).await else {
        return Vec::new();
    };
    rows.iter()
        .filter(|a| a.uploaded())
        .map(|a| {
            let uploader = crate::mount::people::simple_user_json(full, a.uploader_id);
            serde_json::to_value(asset_body(full.api_config(), repo, release, a, uploader)).unwrap_or(Value::Null)
        })
        .collect()
}

/// `Release has_many :release_assets, dependent: :destroy`: the rows go,
/// then each blob no remaining asset points at.
pub async fn release_deleting(full: &Full, repo: &RepoInfo, release: &Release) -> Result<(), String> {
    let stores = &full.repo.release_assets;
    let removed = stores
        .assets
        .delete_for_release(repo.id, release.id)
        .await
        .map_err(|e| format!("release assets: {e:?}"))?;
    for oid in removed.iter().filter_map(|a| a.blob_oid.as_deref()) {
        if let Ok(false) = stores.assets.blob_in_use(oid).await {
            let _ = stores.blobs.delete(Namespace::ReleaseAssets, oid).await;
        }
    }
    Ok(())
}
