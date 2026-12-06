//! `gitvault-api-release-assets`: upload, list, get/download, edit and
//! delete release assets, over `gitvault_api`'s release store.
//!
//! The release hooks of `state.rs` land here: a release's JSON lists its
//! uploaded assets ([`assets_json`]), and deleting a release deletes its
//! assets and the blobs no other asset uses ([`release_deleting`]).

use serde_json::Value;

use gitvault_api::releases::{MemReleases, Release};
use gitvault_api_release_assets::gitvault_blobs::{BlobStore, MemBlobStore, Namespace};
use gitvault_api_release_assets::gitvault_release_assets::{AssetStore, MemAssets};
use gitvault_api_release_assets::serial::asset_body;
use gitvault_api_release_assets::ReleaseAssetsBackend;
use gitvault_core::ports::RepoInfo;

use crate::state::Full;

#[derive(Default)]
pub struct Stores {
    pub assets: MemAssets,
    pub blobs: MemBlobStore,
}

impl ReleaseAssetsBackend for Full {
    type Api = Full;
    type Releases = MemReleases;
    type Assets = MemAssets;
    type Blobs = MemBlobStore;

    fn api(&self) -> &Full {
        self
    }
    fn releases(&self) -> &MemReleases {
        &self.core.releases
    }
    fn assets(&self) -> &MemAssets {
        &self.repo.release_assets.assets
    }
    fn blobs(&self) -> &MemBlobStore {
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
