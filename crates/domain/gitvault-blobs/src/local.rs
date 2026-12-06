//! [`BlobStore`] on the local filesystem.
//!
//! Layout: `<root>/<namespace>/<oid[0..2]>/<oid[2..4]>/<oid>` for blobs and
//! `<root>/<namespace>/tmp/` for uploads in progress. A blob is written to a
//! temporary file, hashed on the way, flushed, then renamed into place; when
//! the content already exists the temporary file is dropped. Oids are
//! checked to be 64 hex digits before any path is built, so a request can
//! never name a path outside the root.
//!
//! All file I/O goes through `tokio::fs` (fundamental 05: no blocking calls
//! in async code).

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::BytesMut;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{normalize, BlobError, BlobRead, BlobStore, ByteSource, Hasher, Namespace, PutOptions, StoredBlob};

const READ_CHUNK: usize = 64 * 1024;

pub struct LocalFsBlobStore {
    root: PathBuf,
    seq: AtomicU64,
}

impl LocalFsBlobStore {
    /// A store under `root`. Directories are created on first write.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), seq: AtomicU64::new(0) }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of a blob. `oid` must already be normalized.
    pub fn path_for(&self, ns: Namespace, oid: &str) -> PathBuf {
        self.root.join(ns.as_str()).join(&oid[0..2]).join(&oid[2..4]).join(oid)
    }

    fn temp_path(&self, ns: Namespace) -> PathBuf {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        self.root.join(ns.as_str()).join("tmp").join(format!("{}-{nanos}-{n}.part", std::process::id()))
    }

    async fn write_temp<S: ByteSource>(
        &self,
        tmp: &Path,
        mut src: S,
        opts: PutOptions,
    ) -> Result<StoredBlob, BlobError> {
        let mut h = Hasher::new(opts)?;
        if let Some(dir) = tmp.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(BlobError::Storage)?;
        }
        let mut file = tokio::fs::File::create(tmp).await.map_err(BlobError::Storage)?;
        while let Some(chunk) = src.next_chunk().await.map_err(BlobError::Source)? {
            h.update(&chunk)?;
            file.write_all(&chunk).await.map_err(BlobError::Storage)?;
        }
        file.flush().await.map_err(BlobError::Storage)?;
        file.sync_all().await.map_err(BlobError::Storage)?;
        h.finish()
    }
}

fn not_found_is_none<T>(r: io::Result<T>) -> Result<Option<T>, BlobError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(BlobError::Storage(e)),
    }
}

impl BlobStore for LocalFsBlobStore {
    fn put<S: ByteSource>(
        &self,
        ns: Namespace,
        src: S,
        opts: PutOptions,
    ) -> impl Future<Output = Result<StoredBlob, BlobError>> + Send {
        async move {
            let tmp = self.temp_path(ns);
            let stored = match self.write_temp(&tmp, src, opts).await {
                Ok(s) => s,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return Err(e);
                }
            };
            let dest = self.path_for(ns, &stored.oid);
            let placed = async {
                if tokio::fs::try_exists(&dest).await? {
                    tokio::fs::remove_file(&tmp).await?;
                    return Ok(());
                }
                if let Some(dir) = dest.parent() {
                    tokio::fs::create_dir_all(dir).await?;
                }
                tokio::fs::rename(&tmp, &dest).await
            }
            .await;
            if let Err(e) = placed {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(BlobError::Storage(e));
            }
            Ok(stored)
        }
    }

    fn stat<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<u64>, BlobError>> + Send + 'a {
        async move {
            let oid = normalize(oid)?;
            Ok(not_found_is_none(tokio::fs::metadata(self.path_for(ns, &oid)).await)?.map(|m| m.len()))
        }
    }

    fn open<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<BlobRead>, BlobError>> + Send + 'a {
        async move {
            let oid = normalize(oid)?;
            let Some(file) = not_found_is_none(tokio::fs::File::open(self.path_for(ns, &oid)).await)? else {
                return Ok(None);
            };
            let size = file.metadata().await.map_err(BlobError::Storage)?.len();
            let body = futures_util::stream::unfold(Some(file), |state| async move {
                let mut file = state?;
                let mut buf = BytesMut::with_capacity(READ_CHUNK);
                match file.read_buf(&mut buf).await {
                    Ok(0) => None,
                    Ok(_) => Some((Ok(buf.freeze()), Some(file))),
                    Err(e) => Some((Err(e), None)),
                }
            });
            Ok(Some(BlobRead { size, body: Box::pin(body) }))
        }
    }

    fn delete<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<bool, BlobError>> + Send + 'a {
        async move {
            let oid = normalize(oid)?;
            Ok(not_found_is_none(tokio::fs::remove_file(self.path_for(ns, &oid)).await)?.is_some())
        }
    }
}
