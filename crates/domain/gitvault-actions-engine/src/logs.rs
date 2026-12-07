//! Log storage: a filesystem adapter (under `GITVAULT_ACTIONS_ROOT`), an
//! in-memory adapter, and the ZIP archive of a run's logs.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::error::EngineError;
use crate::model::LogKey;
use crate::ports::LogStore;

/// Logs in memory.
#[derive(Default)]
pub struct MemLogStore {
    blobs: Mutex<BTreeMap<LogKey, Vec<u8>>>,
}

impl LogStore for MemLogStore {
    fn write(&self, key: &LogKey, data: Vec<u8>, append: bool) -> impl Future<Output = Result<u64, EngineError>> + Send + '_ {
        let mut b = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        let blob = b.entry(key.clone()).or_default();
        if !append {
            blob.clear();
        }
        blob.extend_from_slice(&data);
        ready(Ok(blob.len() as u64))
    }

    fn size(&self, key: &LogKey) -> impl Future<Output = Result<Option<u64>, EngineError>> + Send + '_ {
        ready(Ok(self.blobs.lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|b| b.len() as u64)))
    }

    fn read(&self, key: &LogKey) -> impl Future<Output = Result<Option<Vec<u8>>, EngineError>> + Send + '_ {
        ready(Ok(self.blobs.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()))
    }

    fn delete_job(&self, job_id: u64) -> impl Future<Output = Result<(), EngineError>> + Send + '_ {
        self.blobs.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.job_id() != job_id);
        ready(Ok(()))
    }
}

/// Logs as files under a root directory: `<root>/jobs/<job>/job.log` and
/// `<root>/jobs/<job>/steps/<step>.log`. Paths come from [`LogKey::path`]
/// only (digits, hex and hyphens), never from a request.
pub struct FsLogStore {
    root: PathBuf,
}

impl FsLogStore {
    /// A store under `root`, which must exist.
    ///
    /// # Parameters:
    /// - `root`: the directory (`GITVAULT_ACTIONS_ROOT`).
    ///
    /// # Returns
    /// The store.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, key: &LogKey) -> PathBuf {
        self.root.join(key.path())
    }

    fn io(e: std::io::Error) -> EngineError {
        EngineError::Internal(format!("log store: {}", e.kind()))
    }
}

impl LogStore for FsLogStore {
    fn write(&self, key: &LogKey, data: Vec<u8>, append: bool) -> impl Future<Output = Result<u64, EngineError>> + Send + '_ {
        let path = self.path(key);
        async move {
            if let Some(dir) = path.parent() {
                tokio::fs::create_dir_all(dir).await.map_err(Self::io)?;
            }
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(append)
                .truncate(!append)
                .open(&path)
                .await
                .map_err(Self::io)?;
            f.write_all(&data).await.map_err(Self::io)?;
            f.flush().await.map_err(Self::io)?;
            Ok(f.metadata().await.map_err(Self::io)?.len())
        }
    }

    fn size(&self, key: &LogKey) -> impl Future<Output = Result<Option<u64>, EngineError>> + Send + '_ {
        let path = self.path(key);
        async move {
            match tokio::fs::metadata(&path).await {
                Ok(m) => Ok(Some(m.len())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(Self::io(e)),
            }
        }
    }

    fn read(&self, key: &LogKey) -> impl Future<Output = Result<Option<Vec<u8>>, EngineError>> + Send + '_ {
        let path = self.path(key);
        async move {
            match tokio::fs::read(&path).await {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(Self::io(e)),
            }
        }
    }

    fn delete_job(&self, job_id: u64) -> impl Future<Output = Result<(), EngineError>> + Send + '_ {
        let dir = self.root.join(format!("jobs/{job_id}"));
        async move {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(Self::io(e)),
            }
        }
    }
}

/// The log store a deployment configures: files under a root directory
/// when one is set, else memory.
pub enum AnyLogStore {
    /// Logs in memory (lost on restart).
    Memory(MemLogStore),
    /// Logs as files ([`FsLogStore`]).
    Fs(FsLogStore),
}

impl AnyLogStore {
    /// The store for an optional root directory.
    ///
    /// # Parameters:
    /// - `root`: the directory (`GITVAULT_ACTIONS_ROOT`), which must exist;
    ///   `None` keeps logs in memory.
    ///
    /// # Returns
    /// The store.
    pub fn for_root(root: Option<PathBuf>) -> Self {
        match root {
            Some(r) => Self::Fs(FsLogStore::new(r)),
            None => Self::Memory(MemLogStore::default()),
        }
    }
}

impl LogStore for AnyLogStore {
    fn write(&self, key: &LogKey, data: Vec<u8>, append: bool) -> impl Future<Output = Result<u64, EngineError>> + Send + '_ {
        let key = key.clone();
        async move {
            match self {
                Self::Memory(s) => s.write(&key, data, append).await,
                Self::Fs(s) => s.write(&key, data, append).await,
            }
        }
    }

    fn size(&self, key: &LogKey) -> impl Future<Output = Result<Option<u64>, EngineError>> + Send + '_ {
        let key = key.clone();
        async move {
            match self {
                Self::Memory(s) => s.size(&key).await,
                Self::Fs(s) => s.size(&key).await,
            }
        }
    }

    fn read(&self, key: &LogKey) -> impl Future<Output = Result<Option<Vec<u8>>, EngineError>> + Send + '_ {
        let key = key.clone();
        async move {
            match self {
                Self::Memory(s) => s.read(&key).await,
                Self::Fs(s) => s.read(&key).await,
            }
        }
    }

    fn delete_job(&self, job_id: u64) -> impl Future<Output = Result<(), EngineError>> + Send + '_ {
        async move {
            match self {
                Self::Memory(s) => s.delete_job(job_id).await,
                Self::Fs(s) => s.delete_job(job_id).await,
            }
        }
    }
}

/// A ZIP archive with stored (uncompressed) entries, as the run logs
/// download serves it.
#[derive(Default)]
pub struct ZipArchive {
    out: Vec<u8>,
    central: Vec<u8>,
    entries: u16,
}

impl ZipArchive {
    /// Adds a file.
    ///
    /// # Parameters:
    /// - `name`: the path inside the archive (`/` separated).
    /// - `data`: the contents.
    ///
    /// # Note
    /// Archives are capped by the callers (log sizes are bounded); entries
    /// and the archive must stay below 4 GiB.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        let crc = Crc32::of(data);
        let offset = self.out.len() as u32;
        let size = data.len() as u32;
        let name_b = name.as_bytes();
        // Local file header.
        self.out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        self.out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        self.out.extend_from_slice(&0u16.to_le_bytes()); // stored
        self.out.extend_from_slice(&0u16.to_le_bytes()); // time
        self.out.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        self.out.extend_from_slice(&crc.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(name_b);
        self.out.extend_from_slice(data);
        // Central directory record.
        self.central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes()); // made by
        self.central.extend_from_slice(&20u16.to_le_bytes()); // needed
        self.central.extend_from_slice(&0x0800u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0x21u16.to_le_bytes());
        self.central.extend_from_slice(&crc.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        self.central.extend_from_slice(&[0u8; 12]); // extra, comment, disk, attrs (2+2+2+2+4)
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name_b);
        self.entries += 1;
    }

    /// Finishes the archive.
    ///
    /// # Returns
    /// The archive bytes.
    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.out.len() as u32;
        let cd_size = self.central.len() as u32;
        self.out.extend_from_slice(&self.central);
        self.out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&[0u8; 4]);
        self.out.extend_from_slice(&self.entries.to_le_bytes());
        self.out.extend_from_slice(&self.entries.to_le_bytes());
        self.out.extend_from_slice(&cd_size.to_le_bytes());
        self.out.extend_from_slice(&cd_offset.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out
    }
}

/// CRC-32 (IEEE), for ZIP entries.
struct Crc32;

impl Crc32 {
    fn of(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_known_value() {
        assert_eq!(Crc32::of(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn zip_has_entries_and_end_record() {
        let mut z = ZipArchive::default();
        z.add("1_build.txt", b"hello\n");
        z.add("build/1_Run.txt", b"x");
        let bytes = z.finish();
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let end = &bytes[bytes.len() - 22..];
        assert_eq!(&end[..4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([end[10], end[11]]), 2);
    }

    #[tokio::test]
    async fn fs_store_appends_and_deletes() {
        let dir = std::env::temp_dir().join(format!("gv-logs-{}", std::process::id()));
        let s = FsLogStore::new(dir.clone());
        let k = LogKey::Step { job_id: 7, step: "../../etc/passwd".into() };
        assert_eq!(k.path(), "jobs/7/steps/ecad.log");
        let k = LogKey::Job { job_id: 7 };
        assert_eq!(s.write(&k, b"a".to_vec(), false).await.unwrap(), 1);
        assert_eq!(s.write(&k, b"bc".to_vec(), true).await.unwrap(), 3);
        assert_eq!(s.read(&k).await.unwrap().unwrap(), b"abc");
        s.delete_job(7).await.unwrap();
        assert!(s.read(&k).await.unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn any_store_delegates() {
        let dir = std::env::temp_dir().join(format!("gv-anylogs-{}", std::process::id()));
        let k = LogKey::Job { job_id: 9 };
        for s in [AnyLogStore::for_root(None), AnyLogStore::for_root(Some(dir.clone()))] {
            assert_eq!(s.write(&k, b"ab".to_vec(), false).await.unwrap(), 2);
            assert_eq!(s.size(&k).await.unwrap(), Some(2));
            assert_eq!(s.read(&k).await.unwrap().unwrap(), b"ab");
            s.delete_job(9).await.unwrap();
            assert!(s.read(&k).await.unwrap().is_none());
        }
        assert!(matches!(AnyLogStore::for_root(Some(dir.clone())), AnyLogStore::Fs(_)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
