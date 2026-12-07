//! Raw SARIF uploads in the blob store (namespace `code-scanning`), kept as
//! the gzip the client sent (legacy `upload/<repo>/<sarif_id>.sarif.gz`).

use futures_util::StreamExt;

use gitvault_blobs::{BlobError, BlobStore, Namespace, OneChunk, PutOptions};
use gitvault_core::StorageError;

/// Puts and reads raw uploads.
pub struct SarifArchive<'a, B> {
    /// The blob store.
    pub blobs: &'a B,
    /// The largest gzip accepted (the upload limit).
    pub max_bytes: u64,
}

impl<B: BlobStore> SarifArchive<'_, B> {
    /// Stores an upload's gzip.
    ///
    /// # Parameters:
    /// - `gzip`: the compressed document.
    ///
    /// # Returns
    /// The blob id (SHA-256 of the bytes).
    ///
    /// # Errors
    /// When the store fails or the bytes exceed the limit.
    pub async fn put(&self, gzip: Vec<u8>) -> Result<String, StorageError> {
        let opts = PutOptions { max_size: self.max_bytes, expected_size: None, expected_oid: None };
        let stored = self.blobs.put(Namespace::CodeScanning, OneChunk::new(gzip), opts).await.map_err(Self::storage)?;
        Ok(stored.oid)
    }

    /// Reads an upload's gzip back.
    ///
    /// # Parameters:
    /// - `oid`: the blob id.
    ///
    /// # Returns
    /// The bytes, or `None` when the blob is gone.
    ///
    /// # Errors
    /// When the store fails or the blob is larger than the limit.
    pub async fn get(&self, oid: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(read) = self.blobs.open(Namespace::CodeScanning, oid).await.map_err(Self::storage)? else {
            return Ok(None);
        };
        if read.size > self.max_bytes {
            return Err(StorageError::Other("stored SARIF is larger than the upload limit".into()));
        }
        let mut out = Vec::with_capacity(read.size as usize);
        let mut body = read.body;
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| StorageError::Other(format!("reading SARIF blob: {e}")))?;
            if (out.len() + chunk.len()) as u64 > self.max_bytes {
                return Err(StorageError::Other("stored SARIF is larger than the upload limit".into()));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(Some(out))
    }

    fn storage(e: BlobError) -> StorageError {
        match e {
            BlobError::Storage(_) => StorageError::Unavailable,
            other => StorageError::Other(other.to_string()),
        }
    }
}
