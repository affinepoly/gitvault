//! In-memory [`BlobStore`].

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use bytes::{Bytes, BytesMut};

use crate::{normalize, BlobError, BlobRead, BlobStore, ByteSource, Hasher, Namespace, PutOptions, StoredBlob};

#[derive(Default)]
pub struct MemBlobStore {
    blobs: Mutex<HashMap<(Namespace, String), Bytes>>,
}

impl MemBlobStore {
    pub fn contains(&self, ns: Namespace, oid: &str) -> bool {
        self.blobs.lock().unwrap().contains_key(&(ns, oid.to_ascii_lowercase()))
    }

    pub fn len(&self) -> usize {
        self.blobs.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl BlobStore for MemBlobStore {
    fn put<S: ByteSource>(
        &self,
        ns: Namespace,
        mut src: S,
        opts: PutOptions,
    ) -> impl Future<Output = Result<StoredBlob, BlobError>> + Send {
        async move {
            let mut h = Hasher::new(opts)?;
            let mut buf = BytesMut::new();
            while let Some(chunk) = src.next_chunk().await.map_err(BlobError::Source)? {
                h.update(&chunk)?;
                buf.extend_from_slice(&chunk);
            }
            let stored = h.finish()?;
            self.blobs.lock().unwrap().entry((ns, stored.oid.clone())).or_insert_with(|| buf.freeze());
            Ok(stored)
        }
    }

    fn stat<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<u64>, BlobError>> + Send + 'a {
        let r = normalize(oid).map(|oid| self.blobs.lock().unwrap().get(&(ns, oid)).map(|b| b.len() as u64));
        std::future::ready(r)
    }

    fn open<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<Option<BlobRead>, BlobError>> + Send + 'a {
        let r = normalize(oid).map(|oid| {
            self.blobs.lock().unwrap().get(&(ns, oid)).cloned().map(|b| BlobRead {
                size: b.len() as u64,
                body: Box::pin(futures_util::stream::once(std::future::ready(Ok(b)))),
            })
        });
        std::future::ready(r)
    }

    fn delete<'a>(&'a self, ns: Namespace, oid: &'a str) -> impl Future<Output = Result<bool, BlobError>> + Send + 'a {
        let r = normalize(oid).map(|oid| self.blobs.lock().unwrap().remove(&(ns, oid)).is_some());
        std::future::ready(r)
    }
}
