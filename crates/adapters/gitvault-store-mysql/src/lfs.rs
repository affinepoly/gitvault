//! Git LFS object metadata (legacy `media_blobs`) and file locks (the
//! rewrite's `lfs_locks`; legacy keeps locks outside MySQL), from
//! `schemas/repo_admin` (repository root).
//!
//! The ports (`gitvault_lfs::store::{LfsObjectStore, LockStore}`) live in
//! an API crate that depends on this one, so this module works on plain
//! rows and the application converts.

use gitvault_core::error::StorageError;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// `Media::Blob` states (`media/blob.rb:29-35`).
pub struct MediaBlobState;

impl MediaBlobState {
    pub const SAVED: i32 = 1;
    pub const VERIFIED: i32 = 3;
    pub const ARCHIVED: i32 = 4;
}

/// A `media_blobs` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsObjectRow {
    pub network_id: u64,
    /// Lowercase hex SHA-256.
    pub oid: String,
    pub size: u64,
    /// A [`MediaBlobState`] value.
    pub state: i32,
    pub pusher_id: Option<u64>,
    pub originating_repo: u64,
}

/// An `lfs_locks` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsLockRow {
    pub id: u64,
    pub repository_id: u64,
    pub path: String,
    pub ref_name: Option<String>,
    pub owner_id: u64,
    /// Unix seconds.
    pub locked_at: i64,
}

/// LFS objects and locks in MySQL.
#[derive(Clone)]
pub struct MysqlLfs {
    pool: MySqlPool,
}

impl MysqlLfs {
    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `media_blobs` and `lfs_locks`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// A storage error for a row that does not decode.
    fn bad(table: &str, e: sqlx::Error) -> StorageError {
        StorageError::Other(format!("{table}: {e}"))
    }

    /// `Media::Blob.fetch_all`: the network's rows for these oids.
    ///
    /// # Parameters:
    /// - `network_id`: the repository network.
    /// - `oids`: hex SHA-256s, any case.
    ///
    /// # Returns
    /// The rows found, one per oid.
    ///
    /// # Errors
    /// A storage error from the read.
    pub async fn fetch_all(&self, network_id: u64, oids: &[String]) -> Result<Vec<LfsObjectRow>, StorageError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT oid, repository_network_id, size, state, pusher_id, originating_repository_id FROM media_blobs \
             WHERE repository_network_id = ? AND oid IN ({}) ORDER BY id",
            vec!["?"; oids.len()].join(", ")
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(network_id);
        for o in oids {
            q = q.bind(o.to_ascii_lowercase());
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "media_blobs"))?;
        rows.iter()
            .map(|r| {
                let e = |x| Self::bad("media_blobs", x);
                let pusher: Option<u64> = r.try_get("pusher_id").map_err(e)?;
                Ok(LfsObjectRow {
                    network_id: r.try_get::<Option<u64>, _>("repository_network_id").map_err(e)?.unwrap_or_default(),
                    oid: r.try_get::<Option<String>, _>("oid").map_err(e)?.unwrap_or_default(),
                    size: r.try_get::<i64, _>("size").map_err(e)?.max(0) as u64,
                    state: r.try_get::<Option<i32>, _>("state").map_err(e)?.unwrap_or_default(),
                    pusher_id: pusher.filter(|p| *p != 0),
                    originating_repo: r.try_get::<Option<u64>, _>("originating_repository_id").map_err(e)?.unwrap_or_default(),
                })
            })
            .collect()
    }

    /// The upsert of `init_all` (`media/blob.rb:666-672`): new rows are
    /// `saved`; a verified row keeps its size.
    ///
    /// # Parameters:
    /// - `rows`: the objects.
    ///
    /// # Errors
    /// A storage error from the write.
    pub async fn save_all(&self, rows: &[LfsObjectRow]) -> Result<(), StorageError> {
        for r in rows {
            sqlx::query(
                "INSERT INTO media_blobs (oid, size, state, pusher_id, repository_network_id, originating_repository_id, created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, UTC_TIMESTAMP()) \
                 ON DUPLICATE KEY UPDATE size = IF(state = ?, size, VALUES(size))",
            )
            .bind(r.oid.to_ascii_lowercase())
            .bind(r.size as i64)
            .bind(MediaBlobState::SAVED)
            .bind(r.pusher_id.unwrap_or(0))
            .bind(r.network_id)
            .bind(r.originating_repo)
            .bind(MediaBlobState::VERIFIED)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "media_blobs"))?;
        }
        Ok(())
    }

    /// `set_verified_state!`.
    ///
    /// # Parameters:
    /// - `network_id`: the repository network.
    /// - `oid`: the object.
    ///
    /// # Returns
    /// `false` when there is no row.
    ///
    /// # Errors
    /// A storage error from the write.
    pub async fn mark_verified(&self, network_id: u64, oid: &str) -> Result<bool, StorageError> {
        let found: Option<u64> = sqlx::query_scalar("SELECT id FROM media_blobs WHERE repository_network_id = ? AND oid = ?")
            .bind(network_id)
            .bind(oid.to_ascii_lowercase())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "media_blobs"))?;
        let Some(id) = found else { return Ok(false) };
        sqlx::query("UPDATE media_blobs SET state = ? WHERE id = ?")
            .bind(MediaBlobState::VERIFIED)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "media_blobs"))?;
        Ok(true)
    }

    /// Decodes an `lfs_locks` row.
    fn lock(r: &MySqlRow) -> Result<LfsLockRow, StorageError> {
        let e = |x| Self::bad("lfs_locks", x);
        let path: Vec<u8> = r.try_get("path").map_err(e)?;
        let ref_name: Option<Vec<u8>> = r.try_get("ref_name").map_err(e)?;
        Ok(LfsLockRow {
            id: r.try_get("id").map_err(e)?,
            repository_id: r.try_get("repository_id").map_err(e)?,
            path: String::from_utf8_lossy(&path).into_owned(),
            ref_name: ref_name.map(|v| String::from_utf8_lossy(&v).into_owned()),
            owner_id: r.try_get("owner_id").map_err(e)?,
            locked_at: r.try_get("locked").map_err(e)?,
        })
    }

    /// Locks matching a condition, in id order.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn locks_where(&self, cond: &str, binds: &[u64]) -> Result<Vec<LfsLockRow>, StorageError> {
        let sql = format!(
            "SELECT id, repository_id, path, ref_name, owner_id, \
             TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', locked_at) AS locked FROM lfs_locks WHERE {cond} ORDER BY id"
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for b in binds {
            q = q.bind(*b);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "lfs_locks"))?;
        rows.iter().map(Self::lock).collect()
    }

    /// The repository's locks ordered by id.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Errors
    /// A storage error from the read.
    pub async fn locks(&self, repo: u64) -> Result<Vec<LfsLockRow>, StorageError> {
        self.locks_where("repository_id = ?", &[repo]).await
    }

    /// One lock.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the lock.
    ///
    /// # Errors
    /// A storage error from the read.
    pub async fn lock_by_id(&self, repo: u64, id: u64) -> Result<Option<LfsLockRow>, StorageError> {
        Ok(self.locks_where("repository_id = ? AND id = ?", &[repo, id]).await?.into_iter().next())
    }

    /// Creates a lock unless the path is locked.
    ///
    /// # Parameters:
    /// - `lock`: the lock (`id` is ignored).
    ///
    /// # Returns
    /// `Ok(new)`, or `Err(Ok(existing))` when the path is locked (the unique
    /// `(repository_id, path)` key decides).
    ///
    /// # Errors
    /// `Err(Err(_))` for a storage error.
    pub async fn create_lock(&self, lock: LfsLockRow) -> Result<LfsLockRow, Result<LfsLockRow, StorageError>> {
        let r = sqlx::query(
            "INSERT IGNORE INTO lfs_locks (repository_id, path, ref_name, owner_id, locked_at) \
             VALUES (?, ?, ?, ?, DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND))",
        )
        .bind(lock.repository_id)
        .bind(lock.path.as_bytes())
        .bind(lock.ref_name.as_deref().map(str::as_bytes))
        .bind(lock.owner_id)
        .bind(lock.locked_at)
        .execute(&self.pool)
        .await
        .map_err(|e| Err(map_error(&e, "lfs_locks")))?;
        if r.rows_affected() == 1 {
            return Ok(LfsLockRow { id: r.last_insert_id(), ..lock });
        }
        let sql = "SELECT id, repository_id, path, ref_name, owner_id, \
             TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', locked_at) AS locked FROM lfs_locks WHERE repository_id = ? AND path = ?";
        let row = sqlx::query(sql)
            .bind(lock.repository_id)
            .bind(lock.path.as_bytes())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| Err(map_error(&e, "lfs_locks")))?;
        match row {
            Some(row) => Err(Self::lock(&row)),
            None => Err(Err(StorageError::Other("lfs_locks: lock vanished".into()))),
        }
    }

    /// Removes a lock.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the lock.
    ///
    /// # Returns
    /// `true` when a row was removed.
    ///
    /// # Errors
    /// A storage error from the write.
    pub async fn delete_lock(&self, repo: u64, id: u64) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM lfs_locks WHERE repository_id = ? AND id = ?")
            .bind(repo)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "lfs_locks"))?;
        Ok(r.rows_affected() == 1)
    }
}
