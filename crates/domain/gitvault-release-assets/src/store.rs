//! The asset store port and its in-memory adapter.

use std::future::Future;
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

use crate::ReleaseAsset;

/// Persistence for `release_assets` (and the `slotted_counters` behind
/// `downloads`).
pub trait AssetStore: Send + Sync {
    /// The release's rows in every state, ordered by id
    /// (`release.release_assets`).
    fn list_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_;

    /// `repo.release_assets.find_by_id`.
    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<ReleaseAsset>, StorageError>> + Send + '_;

    /// Inserts a row, first removing `replacing` (the same-named row the
    /// validation chose to replace, `destroy_duplicate`) in the same
    /// transaction. Returns the row with its id. Fails with
    /// `StorageError::Conflict` when `(release_id, name)` is taken (legacy
    /// unique index; the caller re-validates, as `save_for_policy` does on
    /// `RecordNotUnique`).
    fn insert(&self, asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<ReleaseAsset, StorageError>> + Send + '_;

    /// Saves a changed row, removing `replacing` first. Same conflict rule.
    fn update(&self, asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// `true` when a row was removed.
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Removes every row of a release and returns them
    /// (`destroy_dependents_in_background :release_assets`, `release.rb:72`).
    fn delete_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_;

    /// `slotted_count!(:downloads)`: adds one download.
    fn record_download(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Whether any asset row still points at the blob (so deleting one asset
    /// does not remove content another asset shares).
    fn blob_in_use<'a>(&'a self, blob_oid: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

#[derive(Default)]
struct State {
    next_id: u64,
    rows: Vec<ReleaseAsset>,
}

/// In-memory [`AssetStore`].
#[derive(Default)]
pub struct MemAssets {
    state: Mutex<State>,
}

impl MemAssets {
    pub fn all(&self) -> Vec<ReleaseAsset> {
        self.state.lock().unwrap().rows.clone()
    }
}

fn taken(rows: &[ReleaseAsset], a: &ReleaseAsset, replacing: Option<u64>) -> bool {
    rows.iter()
        .any(|r| r.release_id == a.release_id && r.name == a.name && r.id != a.id && Some(r.id) != replacing)
}

impl AssetStore for MemAssets {
    fn list_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_ {
        let mut rows: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .rows
            .iter()
            .filter(|r| r.repo == repo && r.release_id == release_id)
            .cloned()
            .collect();
        rows.sort_by_key(|r| r.id);
        std::future::ready(Ok(rows))
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<ReleaseAsset>, StorageError>> + Send + '_ {
        let row = self.state.lock().unwrap().rows.iter().find(|r| r.repo == repo && r.id == id).cloned();
        std::future::ready(Ok(row))
    }

    fn insert(&self, mut asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<ReleaseAsset, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = if taken(&s.rows, &asset, replacing) {
            Err(StorageError::Conflict { table: "release_assets" })
        } else {
            if let Some(old) = replacing {
                s.rows.retain(|r| r.id != old);
            }
            s.next_id += 1;
            asset.id = s.next_id;
            s.rows.push(asset.clone());
            Ok(asset)
        };
        std::future::ready(res)
    }

    fn update(&self, asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = if taken(&s.rows, &asset, replacing) {
            Err(StorageError::Conflict { table: "release_assets" })
        } else {
            if let Some(old) = replacing {
                s.rows.retain(|r| r.id != old);
            }
            match s.rows.iter_mut().find(|r| r.repo == asset.repo && r.id == asset.id) {
                Some(row) => {
                    *row = asset;
                    Ok(())
                }
                None => Err(StorageError::Other("release asset not found".into())),
            }
        };
        std::future::ready(res)
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.rows.len();
        s.rows.retain(|r| !(r.repo == repo && r.id == id));
        std::future::ready(Ok(s.rows.len() != before))
    }

    fn delete_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let (gone, keep): (Vec<_>, Vec<_>) =
            s.rows.drain(..).partition(|r| r.repo == repo && r.release_id == release_id);
        s.rows = keep;
        std::future::ready(Ok(gone))
    }

    fn record_download(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if let Some(r) = s.rows.iter_mut().find(|r| r.repo == repo && r.id == id) {
            r.downloads += 1;
        }
        std::future::ready(Ok(()))
    }

    fn blob_in_use<'a>(&'a self, blob_oid: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let used = self.state.lock().unwrap().rows.iter().any(|r| r.blob_oid.as_deref() == Some(blob_oid));
        std::future::ready(Ok(used))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetState;

    fn asset(release_id: u64, name: &str) -> ReleaseAsset {
        ReleaseAsset {
            id: 0,
            repo: RepoId::new(1).unwrap(),
            release_id,
            name: name.into(),
            label: None,
            content_type: "application/zip".into(),
            size: 1,
            state: AssetState::Starter,
            digest: None,
            blob_oid: Some("ab".into()),
            uploader_id: 1,
            downloads: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[tokio::test]
    async fn unique_names_replacement_and_cascade() {
        let s = MemAssets::default();
        let repo = RepoId::new(1).unwrap();
        let a = s.insert(asset(1, "a.zip"), None).await.unwrap();
        assert!(matches!(s.insert(asset(1, "a.zip"), None).await, Err(StorageError::Conflict { .. })));
        let b = s.insert(asset(1, "a.zip"), Some(a.id)).await.unwrap();
        assert_eq!(s.list_for_release(repo, 1).await.unwrap(), vec![b.clone()]);
        s.insert(asset(2, "a.zip"), None).await.unwrap();
        s.record_download(repo, b.id).await.unwrap();
        assert_eq!(s.get(repo, b.id).await.unwrap().unwrap().downloads, 1);
        assert!(s.blob_in_use("ab").await.unwrap());
        assert_eq!(s.delete_for_release(repo, 1).await.unwrap().len(), 1);
        assert_eq!(s.all().len(), 1);
        assert!(s.delete(repo, 3).await.unwrap());
        assert!(!s.blob_in_use("ab").await.unwrap());
    }
}
