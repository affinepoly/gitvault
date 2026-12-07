//! The site store: content-addressed files and manifests, and the active
//! deployment of each site.

use std::collections::HashMap;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use gitvault_blobs::{BlobStore, LocalFsBlobStore, Namespace, OneChunk, PutOptions};
use gitvault_core::error::StorageError;

use super::manifest::{Activation, Digest, SiteManifest};

/// Where built sites live. Files and manifests are addressed by their
/// SHA-256, so storing a file twice stores it once and a stored file never
/// changes. A site serves the manifest of its activation; activating
/// replaces the pointer in one step, only when the new activation's
/// sequence is higher, so a reader sees either the old site or the new one
/// and an older build finishing late never replaces a newer one.
pub trait SiteStore: Send + Sync {
    /// Stores a file.
    ///
    /// # Parameters:
    /// - `data`: the content.
    ///
    /// # Returns
    /// Its address.
    ///
    /// # Errors
    /// On storage failures.
    fn put_file(&self, data: Vec<u8>) -> impl Future<Output = Result<Digest, StorageError>> + Send + '_;

    /// Reads a file.
    ///
    /// # Parameters:
    /// - `digest`: its address.
    /// - `max`: the largest size read.
    ///
    /// # Returns
    /// The content, or `None` when missing or larger than `max`.
    ///
    /// # Errors
    /// On storage failures.
    fn read_file<'a>(&'a self, digest: &'a Digest, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a;

    /// Stores a manifest.
    ///
    /// # Parameters:
    /// - `manifest`: the files of a deployment.
    ///
    /// # Returns
    /// Its address.
    ///
    /// # Errors
    /// On storage failures.
    fn put_manifest<'a>(&'a self, manifest: &'a SiteManifest) -> impl Future<Output = Result<Digest, StorageError>> + Send + 'a;

    /// Reads a manifest.
    ///
    /// # Parameters:
    /// - `digest`: its address.
    ///
    /// # Returns
    /// The manifest, or `None` when missing or malformed.
    ///
    /// # Errors
    /// On storage failures.
    fn manifest<'a>(&'a self, digest: &'a Digest) -> impl Future<Output = Result<Option<SiteManifest>, StorageError>> + Send + 'a;

    /// Makes a deployment the one a site serves.
    ///
    /// # Parameters:
    /// - `page_id`: the site.
    /// - `activation`: the deployment; its manifest must be stored.
    ///
    /// # Returns
    /// `true` when it is now active; `false` when the active one has an
    /// equal or higher sequence (it stays).
    ///
    /// # Errors
    /// On storage failures; the previous activation then stays.
    fn activate<'a>(&'a self, page_id: u64, activation: &'a Activation) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// The deployment a site serves.
    ///
    /// # Parameters:
    /// - `page_id`: the site.
    ///
    /// # Returns
    /// The activation, or `None` before the first one.
    ///
    /// # Errors
    /// On storage failures.
    fn active(&self, page_id: u64) -> impl Future<Output = Result<Option<Activation>, StorageError>> + Send + '_;
}

impl<T: SiteStore> SiteStore for std::sync::Arc<T> {
    fn put_file(&self, data: Vec<u8>) -> impl Future<Output = Result<Digest, StorageError>> + Send + '_ {
        (**self).put_file(data)
    }
    fn read_file<'a>(&'a self, digest: &'a Digest, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        (**self).read_file(digest, max)
    }
    fn put_manifest<'a>(&'a self, manifest: &'a SiteManifest) -> impl Future<Output = Result<Digest, StorageError>> + Send + 'a {
        (**self).put_manifest(manifest)
    }
    fn manifest<'a>(&'a self, digest: &'a Digest) -> impl Future<Output = Result<Option<SiteManifest>, StorageError>> + Send + 'a {
        (**self).manifest(digest)
    }
    fn activate<'a>(&'a self, page_id: u64, activation: &'a Activation) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).activate(page_id, activation)
    }
    fn active(&self, page_id: u64) -> impl Future<Output = Result<Option<Activation>, StorageError>> + Send + '_ {
        (**self).active(page_id)
    }
}

/// [`SiteStore`] in memory.
#[derive(Default)]
pub struct MemSiteStore {
    objects: Mutex<HashMap<Digest, Vec<u8>>>,
    sites: Mutex<HashMap<u64, Activation>>,
}

impl MemSiteStore {
    /// Stored objects (files and manifests).
    ///
    /// # Returns
    /// Their number.
    pub fn object_count(&self) -> usize {
        self.objects.lock().unwrap().len()
    }

    fn put(&self, data: Vec<u8>) -> Digest {
        let d = Digest::of(&data);
        self.objects.lock().unwrap().entry(d.clone()).or_insert(data);
        d
    }

    fn get(&self, d: &Digest, max: u64) -> Option<Vec<u8>> {
        self.objects.lock().unwrap().get(d).filter(|v| v.len() as u64 <= max).cloned()
    }

    fn swap(&self, page_id: u64, a: &Activation) -> bool {
        let mut sites = self.sites.lock().unwrap();
        if sites.get(&page_id).is_some_and(|cur| cur.sequence >= a.sequence) {
            return false;
        }
        sites.insert(page_id, a.clone());
        true
    }
}

impl SiteStore for MemSiteStore {
    fn put_file(&self, data: Vec<u8>) -> impl Future<Output = Result<Digest, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.put(data)))
    }
    fn read_file<'a>(&'a self, digest: &'a Digest, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.get(digest, max)))
    }
    fn put_manifest<'a>(&'a self, manifest: &'a SiteManifest) -> impl Future<Output = Result<Digest, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.put(manifest.encode())))
    }
    fn manifest<'a>(&'a self, digest: &'a Digest) -> impl Future<Output = Result<Option<SiteManifest>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.get(digest, u64::MAX).and_then(|m| SiteManifest::decode(&m))))
    }
    fn activate<'a>(&'a self, page_id: u64, activation: &'a Activation) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.swap(page_id, activation)))
    }
    fn active(&self, page_id: u64) -> impl Future<Output = Result<Option<Activation>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.sites.lock().unwrap().get(&page_id).cloned()))
    }
}

/// [`SiteStore`] on the local filesystem under a root
/// (`GITVAULT_PAGES_ROOT`):
///
/// - `<root>/pages/<aa>/<bb>/<sha256>`: files and manifests
///   ([`LocalFsBlobStore`], namespace `pages`: written to a temporary file,
///   flushed, then renamed into place);
/// - `<root>/sites/<page_id>`: the activation pointer, replaced by writing
///   a temporary file and renaming it over the old one (atomic on POSIX),
///   under an exclusive lock on `<root>/sites/<page_id>.lock` so the
///   sequence comparison and the swap are one step, also across processes.
///
/// Paths are built from digests (checked hex) and page ids only, never
/// from file names in the site.
pub struct FsSiteStore {
    blobs: LocalFsBlobStore,
    sites: PathBuf,
    seq: AtomicU64,
}

impl FsSiteStore {
    /// A store under `root`; directories are created on first write.
    ///
    /// # Parameters:
    /// - `root`: the store root.
    ///
    /// # Returns
    /// The store.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self { sites: root.join("sites"), blobs: LocalFsBlobStore::new(root), seq: AtomicU64::new(0) }
    }

    fn io(e: std::io::Error) -> StorageError {
        StorageError::Other(format!("pages store: {}", e.kind()))
    }

    async fn put_object(&self, data: Vec<u8>) -> Result<Digest, StorageError> {
        let opts = PutOptions { max_size: u64::MAX, expected_size: None, expected_oid: None };
        let stored = self
            .blobs
            .put(Namespace::Pages, OneChunk::new(data), opts)
            .await
            .map_err(|e| StorageError::Other(format!("pages store: {e}")))?;
        Digest::parse(&stored.oid).ok_or_else(|| StorageError::Other("pages store: bad digest".into()))
    }

    async fn get_object(&self, digest: &Digest, max: u64) -> Result<Option<Vec<u8>>, StorageError> {
        let path = self.blobs.path_for(Namespace::Pages, digest.as_str());
        match tokio::fs::metadata(&path).await {
            Ok(m) if m.len() > max => return Ok(None),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Self::io(e)),
        }
        match tokio::fs::read(&path).await {
            Ok(d) if d.len() as u64 <= max => Ok(Some(d)),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Self::io(e)),
        }
    }

    fn pointer(&self, page_id: u64) -> PathBuf {
        self.sites.join(page_id.to_string())
    }

    /// The compare-and-swap of the pointer, blocking (run off the runtime).
    fn swap_blocking(sites: &Path, pointer: &Path, tmp: &Path, page_id: u64, a: &Activation) -> std::io::Result<bool> {
        std::fs::create_dir_all(sites)?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(sites.join(format!("{page_id}.lock")))?;
        lock.lock()?;
        let current = match std::fs::read(pointer) {
            Ok(raw) => Activation::decode(&raw),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if current.is_some_and(|c| c.sequence >= a.sequence) {
            return Ok(false);
        }
        let written = Self::write_pointer(tmp, pointer, a);
        if written.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        written.map(|_| true)
    }

    fn write_pointer(tmp: &Path, pointer: &Path, a: &Activation) -> std::io::Result<()> {
        let mut f = std::fs::File::create(tmp)?;
        f.write_all(&a.encode())?;
        f.sync_all()?;
        std::fs::rename(tmp, pointer)
    }

    async fn swap(&self, page_id: u64, a: &Activation) -> Result<bool, StorageError> {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let sites = self.sites.clone();
        let pointer = self.pointer(page_id);
        let tmp = self.sites.join(format!(".{page_id}.{}.{n}.tmp", std::process::id()));
        let a = a.clone();
        tokio::task::spawn_blocking(move || Self::swap_blocking(&sites, &pointer, &tmp, page_id, &a))
            .await
            .map_err(|_| StorageError::Other("pages store: activation task failed".into()))?
            .map_err(Self::io)
    }

    async fn current(&self, page_id: u64) -> Result<Option<Activation>, StorageError> {
        match tokio::fs::read(self.pointer(page_id)).await {
            Ok(raw) => Ok(Activation::decode(&raw)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Self::io(e)),
        }
    }
}

impl SiteStore for FsSiteStore {
    fn put_file(&self, data: Vec<u8>) -> impl Future<Output = Result<Digest, StorageError>> + Send + '_ {
        self.put_object(data)
    }
    fn read_file<'a>(&'a self, digest: &'a Digest, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        self.get_object(digest, max)
    }
    fn put_manifest<'a>(&'a self, manifest: &'a SiteManifest) -> impl Future<Output = Result<Digest, StorageError>> + Send + 'a {
        self.put_object(manifest.encode())
    }
    async fn manifest(&self, digest: &Digest) -> Result<Option<SiteManifest>, StorageError> {
        Ok(self.get_object(digest, u64::MAX).await?.and_then(|m| SiteManifest::decode(&m)))
    }
    fn activate<'a>(&'a self, page_id: u64, activation: &'a Activation) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.swap(page_id, activation)
    }
    fn active(&self, page_id: u64) -> impl Future<Output = Result<Option<Activation>, StorageError>> + Send + '_ {
        self.current(page_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(seq: u64, m: &Digest) -> Activation {
        Activation { sequence: seq, manifest: m.clone(), deployment_id: 1, commit: "a".repeat(40) }
    }

    async fn exercise<S: SiteStore>(s: &S) {
        let f = s.put_file(b"hello".to_vec()).await.unwrap();
        assert_eq!(s.put_file(b"hello".to_vec()).await.unwrap(), f);
        assert_eq!(s.read_file(&f, 5).await.unwrap().as_deref(), Some(&b"hello"[..]));
        assert_eq!(s.read_file(&f, 4).await.unwrap(), None);
        let m = s.put_manifest(&SiteManifest::default()).await.unwrap();
        assert_eq!(s.manifest(&m).await.unwrap(), Some(SiteManifest::default()));
        assert_eq!(s.active(1).await.unwrap(), None);
        assert!(s.activate(1, &act(5, &m)).await.unwrap());
        assert!(!s.activate(1, &act(4, &m)).await.unwrap());
        assert!(!s.activate(1, &act(5, &m)).await.unwrap());
        assert_eq!(s.active(1).await.unwrap().map(|a| a.sequence), Some(5));
        assert!(s.activate(1, &act(6, &m)).await.unwrap());
        assert_eq!(s.active(1).await.unwrap().map(|a| a.sequence), Some(6));
        assert_eq!(s.active(2).await.unwrap(), None);
    }

    #[tokio::test]
    async fn memory_store() {
        exercise(&MemSiteStore::default()).await;
    }

    #[tokio::test]
    async fn filesystem_store() {
        let dir = tempfile::tempdir().unwrap();
        let s = FsSiteStore::new(dir.path());
        exercise(&s).await;
        assert!(dir.path().join("sites/1").is_file());
        // No temporary pointer is left behind.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("sites"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_activations_keep_the_highest_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let s = std::sync::Arc::new(FsSiteStore::new(dir.path()));
        let m = s.put_manifest(&SiteManifest::default()).await.unwrap();
        let mut tasks = Vec::new();
        for seq in 1..=32u64 {
            let (s, m) = (s.clone(), m.clone());
            tasks.push(tokio::spawn(async move { s.activate(9, &act(seq, &m)).await.unwrap() }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(s.active(9).await.unwrap().map(|a| a.sequence), Some(32));
    }
}
