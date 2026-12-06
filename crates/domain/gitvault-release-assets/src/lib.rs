//! Release assets.
//!
//! Ported from `packages/releases/app/models/release_asset.rb` (the model and
//! its validations) and `packages/data/app/models/storage/uploadable.rb`
//! (file name sanitization, the upload states). Citations below are to those
//! two files unless stated otherwise.
//!
//! - [`ReleaseAsset`], [`AssetState`]: the `release_assets` row.
//! - [`rules`]: name sanitization, content type rules, download headers and
//!   the validation pass in the legacy order.
//! - [`AssetStore`]: persistence port; [`MemAssets`] is the in-memory adapter.
//!
//! The bytes are not stored here: an asset points at a blob through
//! `blob_oid` (its SHA-256), kept in the `gitvault-blobs` port.

pub mod rules;
mod store;

pub use store::{AssetStore, MemAssets};

use gitvault_core::ids::RepoId;

/// `Release::UPLOADED_ASSET_LIMIT` (`packages/releases/app/models/release.rb:42`).
pub const UPLOADED_ASSET_LIMIT: usize = 1000;
/// `validates_numericality_of :size, less_than: 2.gigabytes` (`release_asset.rb:39`).
pub const MAX_SIZE_EXCLUSIVE: u64 = 2 * 1024 * 1024 * 1024;
/// `validates :name/:label, length: { maximum: 255 }` (`release_asset.rb:31-32`).
pub const MAX_NAME_CHARS: usize = 255;
/// `DOWNLOAD_CONTENT_TYPE` (`release_asset.rb:416`).
pub const DOWNLOAD_CONTENT_TYPE: &str = "application/octet-stream";
/// `BAD_CONTENT_TYPE` (`release_asset.rb:417`).
pub const BAD_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";
/// `storage_download_expiration` (`release_asset.rb:139`): 30 minutes.
pub const DOWNLOAD_EXPIRATION_SECS: u64 = 30 * 60;

/// `Storage::Uploadable::STATES` (`uploadable.rb:398`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetState {
    Starter,
    Uploaded,
    Deleted,
    MultipartUploadStarted,
    MultipartUploadListParts,
    MultipartUploadCompleted,
}

impl AssetState {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetState::Starter => "starter",
            AssetState::Uploaded => "uploaded",
            AssetState::Deleted => "deleted",
            AssetState::MultipartUploadStarted => "multipart_upload_started",
            AssetState::MultipartUploadListParts => "multipart_upload_list_parts",
            AssetState::MultipartUploadCompleted => "multipart_upload_completed",
        }
    }

    /// The legacy enum value.
    pub fn code(self) -> u8 {
        match self {
            AssetState::Starter => 0,
            AssetState::Uploaded => 1,
            AssetState::Deleted => 2,
            AssetState::MultipartUploadStarted => 3,
            AssetState::MultipartUploadListParts => 4,
            AssetState::MultipartUploadCompleted => 5,
        }
    }
}

/// A `release_assets` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// Assigned by the store on insert.
    pub id: u64,
    /// Denormalized from the release (`denormalize_release`, `release_asset.rb:304`).
    pub repo: RepoId,
    pub release_id: u64,
    /// Always sanitized (`Uploadable#name=`, `uploadable.rb:171`).
    pub name: String,
    pub label: Option<String>,
    /// As given by the uploader; normalized by validation.
    pub content_type: String,
    pub size: u64,
    pub state: AssetState,
    /// `sha256:<hex>` once the content is known (`release_asset.rb:383`).
    pub digest: Option<String>,
    /// The blob holding the content (lowercase hex SHA-256), once uploaded.
    pub blob_oid: Option<String>,
    pub uploader_id: u64,
    /// `downloads` column plus slotted counters (`release_asset.rb:286`).
    pub downloads: u64,
    /// Seconds since the epoch.
    pub created_at: i64,
    pub updated_at: i64,
}

impl ReleaseAsset {
    pub fn uploaded(&self) -> bool {
        self.state == AssetState::Uploaded
    }

    /// `display_name` (`release_asset.rb:224`).
    pub fn display_name(&self) -> &str {
        match self.label.as_deref() {
            Some(l) if !l.is_empty() => l,
            _ => &self.name,
        }
    }
}

/// One ActiveModel error: attribute and message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelError {
    pub field: &'static str,
    pub message: String,
}

impl ModelError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self { field, message: message.into() }
    }
}
