//! Content-addressed blob storage.
//!
//! Legacy keeps release assets and Git LFS objects in external object stores
//! (S3 / Azure through `Storage::S3Policy`, `Storage::LfsPolicy`, or the
//! Enterprise storage cluster, `packages/data/app/models/storage/`). Clients
//! upload and download there directly with signed URLs, and the monolith only
//! records metadata. The rewrite puts the bytes behind the [`BlobStore`] port:
//!
//! - [`MemBlobStore`]: in memory, for tests.
//! - [`LocalFsBlobStore`]: files under a configured root, named by their
//!   SHA-256 (`<root>/<namespace>/<aa>/<bb>/<oid>`), written through a
//!   temporary file and renamed into place, so a reader never sees a partial
//!   blob.
//!
//! Blobs are keyed by `(Namespace, sha256)`. Namespaces keep the release
//! asset and LFS reference counting apart: deleting the last release asset
//! that uses some content never removes an LFS object with the same bytes.
//!
//! Upload bodies arrive through [`ByteSource`] so a store can stream to disk
//! and hash on the way; nothing buffers a whole asset (up to 2 GB for release
//! assets, `release_asset.rb:39`) in memory except the in-memory adapter.

mod local;
mod memory;

use std::future::Future;
use std::io;
use std::pin::Pin;

use bytes::Bytes;
use futures_core::Stream;
use sha2::{Digest, Sha256};

pub use local::LocalFsBlobStore;
pub use memory::MemBlobStore;

/// Separate content-addressed spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Namespace {
    ReleaseAssets,
    Lfs,
    /// Pages site files and manifests (`gitvault_pages::engine`).
    Pages,
    /// Raw SARIF uploads (gzip), for code scanning processing and download.
    CodeScanning,
}

impl Namespace {
    pub fn as_str(self) -> &'static str {
        match self {
            Namespace::ReleaseAssets => "release-assets",
            Namespace::Lfs => "lfs",
            Namespace::Pages => "pages",
            Namespace::CodeScanning => "code-scanning",
        }
    }
}

/// `true` for 64 lowercase or uppercase hex digits (a SHA-256 in hex).
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A stored blob: its lowercase hex SHA-256 and its size in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredBlob {
    pub oid: String,
    pub size: u64,
}

/// Limits and expectations checked while a body is written. A failed check
/// removes the partial data and stores nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PutOptions {
    /// Largest accepted body.
    pub max_size: u64,
    /// The size the client announced (`Content-Length`, an LFS object size).
    pub expected_size: Option<u64>,
    /// The SHA-256 the client announced (an LFS oid).
    pub expected_oid: Option<String>,
}

#[derive(Debug)]
pub enum BlobError {
    /// The body passed `max_size`.
    TooLarge { limit: u64 },
    /// The body ended at a different size than announced.
    SizeMismatch { expected: u64, actual: u64 },
    /// The content does not hash to the announced oid.
    DigestMismatch { expected: String, actual: String },
    /// Reading the body failed (client disconnect, bad framing).
    Source(io::Error),
    /// The store itself failed.
    Storage(io::Error),
    /// An oid that is not 64 hex digits.
    InvalidOid,
}

impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BlobError::TooLarge { limit } => write!(f, "body larger than {limit} bytes"),
            BlobError::SizeMismatch { expected, actual } => write!(f, "expected {expected} bytes, got {actual}"),
            BlobError::DigestMismatch { expected, actual } => write!(f, "expected sha256 {expected}, got {actual}"),
            BlobError::Source(e) => write!(f, "reading body: {e}"),
            BlobError::Storage(e) => write!(f, "blob storage: {e}"),
            BlobError::InvalidOid => f.write_str("invalid oid"),
        }
    }
}

impl std::error::Error for BlobError {}

/// Where an upload body comes from. `Ok(None)` ends the body.
pub trait ByteSource: Send {
    fn next_chunk(&mut self) -> impl Future<Output = Result<Option<Bytes>, io::Error>> + Send + '_;
}

/// A whole body already in memory.
pub struct OneChunk(pub Option<Bytes>);

impl OneChunk {
    pub fn new(b: impl Into<Bytes>) -> Self {
        Self(Some(b.into()))
    }
}

impl ByteSource for OneChunk {
    fn next_chunk(&mut self) -> impl Future<Output = Result<Option<Bytes>, io::Error>> + Send + '_ {
        std::future::ready(Ok(self.0.take().filter(|b| !b.is_empty())))
    }
}

pub type ByteStream = Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>;

/// An opened blob.
pub struct BlobRead {
    pub size: u64,
    pub body: ByteStream,
}

/// Response hints for a presigned download URL (`storage_s3_download_query`,
/// `release_asset.rb:248`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadHints {
    pub content_type: String,
    pub content_disposition: String,
    /// Seconds the URL stays valid (`storage_download_expiration`, 30 minutes
    /// for release assets).
    pub expires_in: u64,
}

/// The blob storage port.
pub trait BlobStore: Send + Sync + 'static {
    /// Streams `src` into the store and returns its digest and size.
    /// Storing content that is already present is not an error.
    fn put<S: ByteSource>(
        &self,
        ns: Namespace,
        src: S,
        opts: PutOptions,
    ) -> impl Future<Output = Result<StoredBlob, BlobError>> + Send;

    /// The size of a stored blob, or `None`.
    fn stat<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<u64>, BlobError>> + Send + 'a;

    fn open<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<BlobRead>, BlobError>> + Send + 'a;

    /// `true` when something was removed.
    fn delete<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<bool, BlobError>> + Send + 'a;

    /// A URL the client can fetch the blob from directly (legacy: a signed
    /// S3/Azure/CDN URL). `None` means the API streams the bytes itself,
    /// which is what both adapters here do.
    fn presigned_url(&self, _ns: Namespace, _oid: &str, _hints: &DownloadHints) -> Option<String> {
        None
    }
}

/// Running SHA-256 and size checks shared by the adapters.
pub(crate) struct Hasher {
    sha: Sha256,
    size: u64,
    opts: PutOptions,
}

impl Hasher {
    pub(crate) fn new(opts: PutOptions) -> Result<Self, BlobError> {
        if let Some(oid) = &opts.expected_oid {
            if !is_sha256_hex(oid) {
                return Err(BlobError::InvalidOid);
            }
        }
        if let Some(n) = opts.expected_size {
            if n > opts.max_size {
                return Err(BlobError::TooLarge { limit: opts.max_size });
            }
        }
        Ok(Self { sha: Sha256::new(), size: 0, opts })
    }

    pub(crate) fn update(&mut self, chunk: &[u8]) -> Result<(), BlobError> {
        self.size += chunk.len() as u64;
        if self.size > self.opts.max_size {
            return Err(BlobError::TooLarge { limit: self.opts.max_size });
        }
        if let Some(n) = self.opts.expected_size {
            if self.size > n {
                return Err(BlobError::SizeMismatch { expected: n, actual: self.size });
            }
        }
        self.sha.update(chunk);
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<StoredBlob, BlobError> {
        if let Some(n) = self.opts.expected_size {
            if self.size != n {
                return Err(BlobError::SizeMismatch { expected: n, actual: self.size });
            }
        }
        let oid = hex::encode(self.sha.finalize());
        if let Some(expected) = self.opts.expected_oid {
            if !expected.eq_ignore_ascii_case(&oid) {
                return Err(BlobError::DigestMismatch { expected, actual: oid });
            }
        }
        Ok(StoredBlob { oid, size: self.size })
    }
}

/// Lowercases a valid oid, or fails.
pub(crate) fn normalize(oid: &str) -> Result<String, BlobError> {
    if is_sha256_hex(oid) {
        Ok(oid.to_ascii_lowercase())
    } else {
        Err(BlobError::InvalidOid)
    }
}

#[cfg(test)]
mod tests;
