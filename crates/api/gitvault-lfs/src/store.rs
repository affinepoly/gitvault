//! Ports for object metadata (`media_blobs`) and locks, with in-memory
//! adapters.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

/// `Media::Blob` states (`media/blob.rb:28`). `starter` and `deleted` rows
/// are not modelled: a batch upload saves new objects directly as `saved`
/// (`init_all`, `media/blob.rb:633`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectState {
    Saved,
    Verified,
    Archived,
}

/// A `media_blobs` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsObject {
    pub network_id: u64,
    /// Lowercase hex SHA-256.
    pub oid: String,
    pub size: u64,
    pub state: ObjectState,
    pub pusher_id: Option<u64>,
    pub originating_repo: RepoId,
}

pub trait LfsObjectStore: Send + Sync {
    /// `Media::Blob.fetch_all`: the network's rows for these oids.
    fn fetch_all<'a>(&'a self, network_id: u64, oids: &'a [String]) -> impl Future<Output = Result<Vec<LfsObject>, StorageError>> + Send + 'a;

    /// The `INSERT ... ON DUPLICATE KEY UPDATE size = IF(state = verified,
    /// size, VALUES(size))` of `init_all` (`media/blob.rb:666`): new rows are
    /// `saved`; a verified row keeps its size and state.
    fn save_all(&self, rows: Vec<LfsObject>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// `set_verified_state!`. `false` when there is no row.
    fn mark_verified<'a>(&'a self, network_id: u64, oid: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

#[derive(Default)]
pub struct MemLfsObjects {
    rows: Mutex<HashMap<(u64, String), LfsObject>>,
}

impl MemLfsObjects {
    pub fn get(&self, network_id: u64, oid: &str) -> Option<LfsObject> {
        self.rows.lock().unwrap().get(&(network_id, oid.to_ascii_lowercase())).cloned()
    }

    pub fn insert(&self, row: LfsObject) {
        self.rows.lock().unwrap().insert((row.network_id, row.oid.clone()), row);
    }
}

impl LfsObjectStore for MemLfsObjects {
    fn fetch_all<'a>(&'a self, network_id: u64, oids: &'a [String]) -> impl Future<Output = Result<Vec<LfsObject>, StorageError>> + Send + 'a {
        let rows = self.rows.lock().unwrap();
        let mut out: Vec<LfsObject> = Vec::new();
        for oid in oids {
            if let Some(r) = rows.get(&(network_id, oid.to_ascii_lowercase())) {
                if !out.iter().any(|o| o.oid == r.oid) {
                    out.push(r.clone());
                }
            }
        }
        std::future::ready(Ok(out))
    }

    fn save_all(&self, rows: Vec<LfsObject>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut map = self.rows.lock().unwrap();
        for row in rows {
            let key = (row.network_id, row.oid.clone());
            match map.get_mut(&key) {
                Some(existing) if existing.state == ObjectState::Verified => {}
                Some(existing) => existing.size = row.size,
                None => {
                    map.insert(key, LfsObject { state: ObjectState::Saved, ..row });
                }
            }
        }
        std::future::ready(Ok(()))
    }

    fn mark_verified<'a>(&'a self, network_id: u64, oid: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let mut map = self.rows.lock().unwrap();
        let r = match map.get_mut(&(network_id, oid.to_ascii_lowercase())) {
            Some(row) => {
                row.state = ObjectState::Verified;
                true
            }
            None => false,
        };
        std::future::ready(Ok(r))
    }
}

// ------------------------------------------------------------- locks

/// A file lock (Git LFS locking API).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// Assigned by the store.
    pub id: u64,
    pub repo: RepoId,
    pub path: String,
    /// The ref the lock was taken on (`ref.name`), when given.
    pub ref_name: Option<String>,
    pub owner_id: u64,
    /// Unix seconds.
    pub locked_at: i64,
}

pub trait LockStore: Send + Sync {
    /// The repository's locks ordered by id.
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Lock>, StorageError>> + Send + '_;
    /// Creates a lock, or returns the existing lock on the same path as
    /// `Err(Ok(existing))`.
    fn create(&self, lock: Lock) -> impl Future<Output = Result<Lock, Result<Lock, StorageError>>> + Send + '_;
    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Lock>, StorageError>> + Send + '_;
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

#[derive(Default)]
pub struct MemLocks {
    state: Mutex<(u64, Vec<Lock>)>,
}

impl LockStore for MemLocks {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Lock>, StorageError>> + Send + '_ {
        let rows = self.state.lock().unwrap().1.iter().filter(|l| l.repo == repo).cloned().collect();
        std::future::ready(Ok(rows))
    }

    fn create(&self, mut lock: Lock) -> impl Future<Output = Result<Lock, Result<Lock, StorageError>>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let r = if let Some(existing) = s.1.iter().find(|l| l.repo == lock.repo && l.path == lock.path) {
            Err(Ok(existing.clone()))
        } else {
            s.0 += 1;
            lock.id = s.0;
            s.1.push(lock.clone());
            Ok(lock)
        };
        std::future::ready(r)
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Lock>, StorageError>> + Send + '_ {
        let r = self.state.lock().unwrap().1.iter().find(|l| l.repo == repo && l.id == id).cloned();
        std::future::ready(Ok(r))
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|l| !(l.repo == repo && l.id == id));
        std::future::ready(Ok(s.1.len() != before))
    }
}
