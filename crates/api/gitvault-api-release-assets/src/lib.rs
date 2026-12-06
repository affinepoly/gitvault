//! Release asset endpoints.
//!
//! | Method | Path (legacy internal) | Legacy |
//! |---|---|---|
//! | POST | `/repositories/{id}/releases/{release_id}/assets?name=&label=` (uploads host) | `policies.rb:34` + `ReleaseAsset.storage_create` (`release_asset.rb:126`) |
//! | GET | `/repositories/{id}/releases/{release_id}/assets` | `repository_releases.rb:303` |
//! | GET | `/repositories/{id}/releases/assets/{asset_id}` (JSON, or `Accept: application/octet-stream` to download) | `repository_releases.rb:321` |
//! | PATCH | `/repositories/{id}/releases/assets/{asset_id}` | `repository_releases.rb:348` |
//! | DELETE | `/repositories/{id}/releases/assets/{asset_id}` | `repository_releases.rb:401` |
//!
//! Legacy never receives asset bytes: the uploads host (alambic) asks
//! `POST .../assets/policies` for a signed storage policy, the client
//! uploads to S3/Azure, and the asset moves from `starter` to `uploaded`
//! (`PATCH state=uploaded`, or `storage_create` on the storage cluster).
//! Here the uploads route does all of it in one request: the policy
//! validation, a `starter` row, the body streamed into the
//! [`BlobStore`](gitvault_blobs::BlobStore) (hashing it for `digest`), then
//! `uploaded`. A failed upload removes its `starter` row.
//!
//! Downloads redirect (302) to the store's presigned URL when it has one;
//! the in-memory and local filesystem stores have none, so the API streams
//! the bytes with the headers the storage URL would have carried
//! (`storage_download_content_type`, `served_content_disposition`).
//!
//! JSON is `release_asset_hash` (`app/api/serializer/repositories_dependency.rb:1188`).
//! Mount with `.merge(gitvault_api_release_assets::routes::<B>().with_state(backend))`
//! next to `gitvault_api::releases::routes`.

mod body;
mod handlers;
pub mod memory;
pub mod serial;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;
use serde_json::Value;

use gitvault_api::releases::{Release, ReleaseStore};
use gitvault_blobs::BlobStore;
use gitvault_core::ids::RepoId;
use gitvault_release_assets::AssetStore;

pub use body::BodySource;
/// The domain and blob crates, for embedders that name their store types.
pub use gitvault_blobs;
pub use gitvault_release_assets;

/// What the asset handlers need: the API backend (repositories, authz,
/// authentication, config), the release store of `gitvault_api::releases`,
/// the asset store and the blob store.
pub trait ReleaseAssetsBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Releases: ReleaseStore;
    type Assets: AssetStore;
    type Blobs: BlobStore;

    fn api(&self) -> &Self::Api;
    fn releases(&self) -> &Self::Releases;
    fn assets(&self) -> &Self::Assets;
    fn blobs(&self) -> &Self::Blobs;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// `simple_user_hash(asset.uploader)`. Users are not modelled here.
    fn user_json(&self, _user_id: u64) -> Value {
        Value::Null
    }

    /// `release.immutable?`. The release model of `gitvault_api` has no
    /// immutability yet.
    fn release_immutable(&self, _release: &Release) -> bool {
        false
    }

    /// `repo.anonymous_release_download_disabled?`
    /// (`packages/releases/app/models/repository/downloads_dependency.rb:21`).
    fn anonymous_release_download_disabled(&self, _repo: RepoId) -> bool {
        false
    }
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: ReleaseAssetsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // repos/list-release-assets (GET), repos/upload-release-asset (POST, uploads host)
        .route(
            "/repositories/{id}/releases/{release_id}/assets",
            get(list::<B>).post(upload::<B>),
        )
        // repos/get-release-asset, repos/update-release-asset, repos/delete-release-asset
        .route(
            "/repositories/{id}/releases/assets/{asset_id}",
            get(get_one::<B>).patch(update::<B>).delete(delete::<B>),
        )
}
