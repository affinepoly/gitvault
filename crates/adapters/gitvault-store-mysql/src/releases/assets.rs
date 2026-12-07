//! `AssetStore` over `release_assets`.
//!
//! | `ReleaseAsset` | `release_assets` |
//! |---|---|
//! | `repo` | `repository_id` |
//! | `release_id`, `uploader_id`, `name`, `label`, `content_type`, `size`, `digest`, `downloads` | same names |
//! | `state` | `state` (`Storage::Uploadable::STATES`, uploadable.rb:398: starter 0 ... multipart_upload_completed 5); `uploaded` mirrors it (`uploaded=`, release_asset.rb:337-340) |
//! | `blob_oid` | `oid` (the content's SHA-256, as legacy's storage cluster keys blobs) |
//! | `created_at`, `updated_at` | same names (`datetime`, UTC) |
//!
//! `guid`, `storage_blob_id` and `storage_provider` stay NULL: the content
//! is addressed by `oid` in the blob store. Downloads are counted in the
//! `downloads` column (legacy adds `slotted_counters` shards; one row per
//! asset is enough without the write contention they spread).

use std::future::Future;

use gitvault_core::ids::RepoId;
use gitvault_core::StorageError;
use gitvault_release_assets::{AssetState, AssetStore, ReleaseAsset};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use super::{to_unix, FROM_UNIX};
use crate::map_error;

/// Release assets in MySQL.
#[derive(Clone)]
pub struct MysqlAssetStore {
    pool: MySqlPool,
}

impl MysqlAssetStore {
    /// A store over the `asset_objects` keyspace pool.
    ///
    /// # Parameters:
    /// - `pool`: the pool.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    fn err(e: sqlx::Error) -> StorageError {
        map_error(&e, "release_assets")
    }

    fn columns() -> String {
        format!(
            "id, repository_id, release_id, uploader_id, name, label, content_type, size, state, digest, oid, downloads, \
             {} AS created_s, {} AS updated_s",
            to_unix("created_at"),
            to_unix("updated_at")
        )
    }

    fn state_from(code: i32) -> Result<AssetState, StorageError> {
        Ok(match code {
            0 => AssetState::Starter,
            1 => AssetState::Uploaded,
            2 => AssetState::Deleted,
            3 => AssetState::MultipartUploadStarted,
            4 => AssetState::MultipartUploadListParts,
            5 => AssetState::MultipartUploadCompleted,
            other => return Err(StorageError::Other(format!("unknown release_assets.state {other}"))),
        })
    }

    fn row(r: &MySqlRow) -> Result<ReleaseAsset, StorageError> {
        let repo: u64 = r.try_get("repository_id").map_err(Self::err)?;
        let size: i32 = r.try_get("size").map_err(Self::err)?;
        let downloads: Option<i32> = r.try_get("downloads").map_err(Self::err)?;
        Ok(ReleaseAsset {
            id: r.try_get("id").map_err(Self::err)?,
            repo: RepoId::new(repo).ok_or_else(|| StorageError::Other("release_assets.repository_id is 0".into()))?,
            release_id: r.try_get("release_id").map_err(Self::err)?,
            name: r.try_get("name").map_err(Self::err)?,
            label: r.try_get("label").map_err(Self::err)?,
            content_type: r.try_get("content_type").map_err(Self::err)?,
            size: size.max(0) as u64,
            state: Self::state_from(r.try_get::<Option<i32>, _>("state").map_err(Self::err)?.unwrap_or(0))?,
            digest: r.try_get("digest").map_err(Self::err)?,
            blob_oid: r.try_get("oid").map_err(Self::err)?,
            uploader_id: r.try_get("uploader_id").map_err(Self::err)?,
            downloads: downloads.unwrap_or(0).max(0) as u64,
            created_at: r.try_get("created_s").map_err(Self::err)?,
            updated_at: r.try_get("updated_s").map_err(Self::err)?,
        })
    }

    fn size(a: &ReleaseAsset) -> Result<i32, StorageError> {
        i32::try_from(a.size).map_err(|_| StorageError::Other("release asset size does not fit release_assets.size".into()))
    }

    /// Whether `(release_id, name)` is taken by a row other than the asset
    /// and the one it replaces, with the rows locked.
    async fn taken(tx: &mut Transaction<'static, MySql>, a: &ReleaseAsset, replacing: Option<u64>) -> Result<bool, StorageError> {
        let ids: Vec<u64> = sqlx::query_scalar("SELECT id FROM release_assets WHERE release_id = ? AND name = ? FOR UPDATE")
            .bind(a.release_id)
            .bind(&a.name)
            .fetch_all(&mut **tx)
            .await
            .map_err(Self::err)?;
        Ok(ids.iter().any(|id| *id != a.id && Some(*id) != replacing))
    }

    async fn remove(tx: &mut Transaction<'static, MySql>, id: u64) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM release_assets WHERE id = ?").bind(id).execute(&mut **tx).await.map_err(Self::err)?;
        Ok(())
    }

    async fn insert_row(&self, mut a: ReleaseAsset, replacing: Option<u64>) -> Result<ReleaseAsset, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::err)?;
        a.id = 0;
        if Self::taken(&mut tx, &a, replacing).await? {
            return Err(StorageError::Conflict { table: "release_assets" });
        }
        if let Some(old) = replacing {
            Self::remove(&mut tx, old).await?;
        }
        let sql = format!(
            "INSERT INTO release_assets (repository_id, release_id, uploader_id, name, label, content_type, size, \
             uploaded, state, digest, oid, downloads, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, {FROM_UNIX}, {FROM_UNIX})"
        );
        a.id = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(a.repo.get())
            .bind(a.release_id)
            .bind(a.uploader_id)
            .bind(&a.name)
            .bind(&a.label)
            .bind(&a.content_type)
            .bind(Self::size(&a)?)
            .bind(a.uploaded())
            .bind(a.state.code())
            .bind(&a.digest)
            .bind(&a.blob_oid)
            .bind(a.downloads.min(i32::MAX as u64) as i32)
            .bind(a.created_at)
            .bind(a.updated_at)
            .execute(&mut *tx)
            .await
            .map_err(Self::err)?
            .last_insert_id();
        tx.commit().await.map_err(Self::err)?;
        Ok(a)
    }

    async fn update_row(&self, a: ReleaseAsset, replacing: Option<u64>) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::err)?;
        if Self::taken(&mut tx, &a, replacing).await? {
            return Err(StorageError::Conflict { table: "release_assets" });
        }
        if let Some(old) = replacing {
            Self::remove(&mut tx, old).await?;
        }
        // `downloads` is not written: record_download owns it.
        let sql = format!(
            "UPDATE release_assets SET name = ?, label = ?, content_type = ?, size = ?, uploaded = ?, state = ?, \
             digest = ?, oid = ?, updated_at = {FROM_UNIX} WHERE id = ? AND repository_id = ?"
        );
        let n = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&a.name)
            .bind(&a.label)
            .bind(&a.content_type)
            .bind(Self::size(&a)?)
            .bind(a.uploaded())
            .bind(a.state.code())
            .bind(&a.digest)
            .bind(&a.blob_oid)
            .bind(a.updated_at)
            .bind(a.id)
            .bind(a.repo.get())
            .execute(&mut *tx)
            .await
            .map_err(Self::err)?
            .rows_affected();
        if n == 0 {
            return Err(StorageError::Other("release asset not found".into()));
        }
        tx.commit().await.map_err(Self::err)
    }

    async fn for_release(&self, repo: RepoId, release_id: u64) -> Result<Vec<ReleaseAsset>, StorageError> {
        let sql = format!("SELECT {} FROM release_assets WHERE repository_id = ? AND release_id = ? ORDER BY id", Self::columns());
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(release_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Self::err)?;
        rows.iter().map(Self::row).collect()
    }

    async fn find(&self, repo: RepoId, id: u64) -> Result<Option<ReleaseAsset>, StorageError> {
        let sql = format!("SELECT {} FROM release_assets WHERE id = ? AND repository_id = ?", Self::columns());
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(repo.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(Self::err)?;
        row.as_ref().map(Self::row).transpose()
    }

    async fn delete_row(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        let n = sqlx::query("DELETE FROM release_assets WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repo.get())
            .execute(&self.pool)
            .await
            .map_err(Self::err)?
            .rows_affected();
        Ok(n > 0)
    }

    async fn delete_release_rows(&self, repo: RepoId, release_id: u64) -> Result<Vec<ReleaseAsset>, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::err)?;
        let sql = format!(
            "SELECT {} FROM release_assets WHERE repository_id = ? AND release_id = ? ORDER BY id FOR UPDATE",
            Self::columns()
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(release_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(Self::err)?;
        let gone = rows.iter().map(Self::row).collect::<Result<Vec<_>, _>>()?;
        sqlx::query("DELETE FROM release_assets WHERE repository_id = ? AND release_id = ?")
            .bind(repo.get())
            .bind(release_id)
            .execute(&mut *tx)
            .await
            .map_err(Self::err)?;
        tx.commit().await.map_err(Self::err)?;
        Ok(gone)
    }

    async fn count_download(&self, repo: RepoId, id: u64) -> Result<(), StorageError> {
        sqlx::query("UPDATE release_assets SET downloads = COALESCE(downloads, 0) + 1 WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repo.get())
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(Self::err)
    }

    async fn oid_in_use(&self, oid: &str) -> Result<bool, StorageError> {
        // No index on `oid`: deleting an asset is rare.
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM release_assets WHERE oid = ?")
            .bind(oid)
            .fetch_one(&self.pool)
            .await
            .map_err(Self::err)?;
        Ok(n > 0)
    }
}

impl AssetStore for MysqlAssetStore {
    fn list_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_ {
        self.for_release(repo, release_id)
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<ReleaseAsset>, StorageError>> + Send + '_ {
        self.find(repo, id)
    }

    fn insert(&self, asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<ReleaseAsset, StorageError>> + Send + '_ {
        self.insert_row(asset, replacing)
    }

    fn update(&self, asset: ReleaseAsset, replacing: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.update_row(asset, replacing)
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        self.delete_row(repo, id)
    }

    fn delete_for_release(&self, repo: RepoId, release_id: u64) -> impl Future<Output = Result<Vec<ReleaseAsset>, StorageError>> + Send + '_ {
        self.delete_release_rows(repo, release_id)
    }

    fn record_download(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.count_download(repo, id)
    }

    fn blob_in_use<'a>(&'a self, blob_oid: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.oid_in_use(blob_oid)
    }
}
