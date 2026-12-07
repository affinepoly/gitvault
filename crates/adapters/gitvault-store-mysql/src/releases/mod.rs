//! Releases and release assets over the legacy tables: `releases` and
//! `repository_latest_releases` (`schemas/repositories/0003_releases.sql`),
//! `release_assets` (`schemas/asset_objects`).
//!
//! # Storage mapping
//!
//! | `ReleaseRow` | `releases` |
//! |---|---|
//! | `draft` | `state` (`enum :state, { published: 0, draft: 1 }`, release.rb:140) |
//! | `name`, `tag_name`, `pending_tag` | same names (`varbinary`, UTF-8) |
//! | `created_at`, `updated_at`, `published_at` | same names (`datetime`, UTC) |
//! | `target_commitish`, `body`, `prerelease`, `author_id` | same names |
//!
//! `formatter`, `attestation_id`, `immutable` and `deleted_at` keep their
//! defaults: the port has no such fields. The explicit latest release is
//! the repository's one `repository_latest_releases` row.
//!
//! [`MysqlAssetStore`] maps `ReleaseAsset` as described there.
//!
//! The releases port lives in `gitvault-api`, which depends on this crate,
//! so [`MysqlReleaseStore`] works on [`ReleaseRow`]; `gitvault-api`
//! converts.

mod assets;

pub use assets::MysqlAssetStore;

use gitvault_core::StorageError;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// Unix seconds as a `DATETIME` (UTC), independent of the session time zone.
pub(crate) const FROM_UNIX: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// A `DATETIME` column as Unix seconds (`{}`: the column).
pub(crate) fn to_unix(column: &str) -> String {
    format!("TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', {column})")
}

/// Legacy `Release` states.
pub mod state {
    /// `published: 0`.
    pub const PUBLISHED: i32 = 0;
    /// `draft: 1`.
    pub const DRAFT: i32 = 1;
}

/// One `releases` row, as the releases port sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseRow {
    /// Assigned on insert.
    pub id: u64,
    pub repository_id: u64,
    pub tag_name: String,
    pub pending_tag: Option<String>,
    pub target_commitish: Option<String>,
    pub name: Option<String>,
    pub body: Option<String>,
    pub draft: bool,
    pub prerelease: bool,
    pub author_id: u64,
    /// Unix seconds.
    pub created_at: u64,
    pub updated_at: u64,
    pub published_at: Option<u64>,
}

/// Releases and the explicit latest release in MySQL.
#[derive(Clone)]
pub struct MysqlReleaseStore {
    pool: MySqlPool,
}

impl MysqlReleaseStore {
    /// A store over the `repositories` keyspace pool.
    ///
    /// # Parameters:
    /// - `pool`: the pool.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    fn columns() -> String {
        format!(
            "id, repository_id, tag_name, pending_tag, target_commitish, name, body, state, prerelease, author_id, \
             {} AS created_s, {} AS updated_s, {} AS published_s",
            to_unix("created_at"),
            to_unix("updated_at"),
            to_unix("published_at")
        )
    }

    fn text(r: &MySqlRow, column: &str) -> Result<Option<String>, StorageError> {
        let raw: Option<Vec<u8>> = r.try_get(column).map_err(|e| map_error(&e, "releases"))?;
        raw.map(|b| String::from_utf8(b).map_err(|_| StorageError::Other(format!("releases.{column} is not UTF-8"))))
            .transpose()
    }

    fn row(r: &MySqlRow) -> Result<ReleaseRow, StorageError> {
        let get = |e: sqlx::Error| map_error(&e, "releases");
        let state: Option<i32> = r.try_get("state").map_err(get)?;
        let draft = match state.unwrap_or(state::PUBLISHED) {
            state::PUBLISHED => false,
            state::DRAFT => true,
            other => return Err(StorageError::Other(format!("unknown releases.state {other}"))),
        };
        let created: i64 = r.try_get("created_s").map_err(get)?;
        let updated: i64 = r.try_get("updated_s").map_err(get)?;
        let published: Option<i64> = r.try_get("published_s").map_err(get)?;
        Ok(ReleaseRow {
            id: r.try_get("id").map_err(get)?,
            repository_id: r.try_get("repository_id").map_err(get)?,
            tag_name: Self::text(r, "tag_name")?.unwrap_or_default(),
            pending_tag: Self::text(r, "pending_tag")?,
            target_commitish: r.try_get("target_commitish").map_err(get)?,
            name: Self::text(r, "name")?,
            body: r.try_get("body").map_err(get)?,
            draft,
            prerelease: r.try_get("prerelease").map_err(get)?,
            author_id: r.try_get("author_id").map_err(get)?,
            created_at: created.max(0) as u64,
            updated_at: updated.max(0) as u64,
            published_at: published.map(|p| p.max(0) as u64),
        })
    }

    fn state_of(row: &ReleaseRow) -> i32 {
        if row.draft {
            state::DRAFT
        } else {
            state::PUBLISHED
        }
    }

    /// Every release of a repository, in insertion (id) order.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    ///
    /// # Returns
    /// Ok() and the rows on success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read or a row does not decode.
    pub async fn list(&self, repository_id: u64) -> Result<Vec<ReleaseRow>, StorageError> {
        let sql = format!("SELECT {} FROM releases WHERE repository_id = ? ORDER BY id", Self::columns());
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repository_id)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "releases"))?;
        rows.iter().map(Self::row).collect()
    }

    /// One release of a repository.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `id`: the release.
    ///
    /// # Returns
    /// Ok() and the row, if any, on success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read or the row does not decode.
    pub async fn get(&self, repository_id: u64, id: u64) -> Result<Option<ReleaseRow>, StorageError> {
        let sql = format!("SELECT {} FROM releases WHERE id = ? AND repository_id = ?", Self::columns());
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(repository_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "releases"))?;
        row.as_ref().map(Self::row).transpose()
    }

    /// Inserts a release.
    ///
    /// # Parameters:
    /// - `row`: the release (`id` is ignored).
    ///
    /// # Note
    /// Legacy has no unique index on the tag; the port wants one tag per
    /// repository, so the tag's index range is locked and checked in the
    /// insert's transaction.
    ///
    /// # Returns
    /// Ok() and the row with its id on success, Err() otherwise.
    ///
    /// # Errors
    /// `Conflict` when the repository has a release with this tag; storage
    /// errors otherwise.
    pub async fn insert(&self, mut row: ReleaseRow) -> Result<ReleaseRow, StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "releases");
        let mut tx = self.pool.begin().await.map_err(err)?;
        let taken: Option<u64> =
            sqlx::query_scalar("SELECT id FROM releases WHERE repository_id = ? AND tag_name = ? LIMIT 1 FOR UPDATE")
                .bind(row.repository_id)
                .bind(row.tag_name.as_bytes())
                .fetch_optional(&mut *tx)
                .await
                .map_err(err)?;
        if taken.is_some() {
            return Err(StorageError::Conflict { table: "releases" });
        }
        let sql = format!(
            "INSERT INTO releases (repository_id, tag_name, pending_tag, target_commitish, name, body, state, prerelease, \
             author_id, created_at, updated_at, published_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, {FROM_UNIX}, {FROM_UNIX}, \
             IF(? IS NULL, NULL, {FROM_UNIX}))"
        );
        let id = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(row.repository_id)
            .bind(row.tag_name.as_bytes())
            .bind(row.pending_tag.as_deref().map(str::as_bytes))
            .bind(&row.target_commitish)
            .bind(row.name.as_deref().map(str::as_bytes))
            .bind(&row.body)
            .bind(Self::state_of(&row))
            .bind(row.prerelease)
            .bind(row.author_id)
            .bind(row.created_at)
            .bind(row.updated_at)
            .bind(row.published_at)
            .bind(row.published_at.unwrap_or(0))
            .execute(&mut *tx)
            .await
            .map_err(err)?
            .last_insert_id();
        tx.commit().await.map_err(err)?;
        row.id = id;
        Ok(row)
    }

    /// Saves a changed release.
    ///
    /// # Parameters:
    /// - `row`: the release.
    ///
    /// # Returns
    /// Ok() on success, Err() otherwise.
    ///
    /// # Errors
    /// When the release does not exist in the repository, or on storage
    /// errors.
    pub async fn update(&self, row: &ReleaseRow) -> Result<(), StorageError> {
        let sql = format!(
            "UPDATE releases SET tag_name = ?, pending_tag = ?, target_commitish = ?, name = ?, body = ?, state = ?, \
             prerelease = ?, author_id = ?, updated_at = {FROM_UNIX}, published_at = IF(? IS NULL, NULL, {FROM_UNIX}) \
             WHERE id = ? AND repository_id = ?"
        );
        // Matched rows (CLIENT_FOUND_ROWS, sqlx's default): 0 means missing.
        let n = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(row.tag_name.as_bytes())
            .bind(row.pending_tag.as_deref().map(str::as_bytes))
            .bind(&row.target_commitish)
            .bind(row.name.as_deref().map(str::as_bytes))
            .bind(&row.body)
            .bind(Self::state_of(row))
            .bind(row.prerelease)
            .bind(row.author_id)
            .bind(row.updated_at)
            .bind(row.published_at)
            .bind(row.published_at.unwrap_or(0))
            .bind(row.id)
            .bind(row.repository_id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "releases"))?
            .rows_affected();
        if n == 0 {
            return Err(StorageError::Other("release not found".into()));
        }
        Ok(())
    }

    /// Deletes a release and its latest-release marker in one transaction.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `id`: the release.
    ///
    /// # Returns
    /// Ok() and whether a row was removed on success, Err() otherwise.
    ///
    /// # Errors
    /// On storage errors.
    pub async fn delete(&self, repository_id: u64, id: u64) -> Result<bool, StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "releases");
        let mut tx = self.pool.begin().await.map_err(err)?;
        let n = sqlx::query("DELETE FROM releases WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repository_id)
            .execute(&mut *tx)
            .await
            .map_err(err)?
            .rows_affected();
        sqlx::query("DELETE FROM repository_latest_releases WHERE release_id = ? AND repository_id = ?")
            .bind(id)
            .bind(repository_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "repository_latest_releases"))?;
        tx.commit().await.map_err(err)?;
        Ok(n > 0)
    }

    /// The repository's explicit latest release.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    ///
    /// # Returns
    /// Ok() and the release id, if one is set, on success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read.
    pub async fn latest_id(&self, repository_id: u64) -> Result<Option<u64>, StorageError> {
        sqlx::query_scalar("SELECT release_id FROM repository_latest_releases WHERE repository_id = ?")
            .bind(repository_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "repository_latest_releases"))
    }

    /// Sets or clears the repository's explicit latest release.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `release_id`: the release, or `None` to clear.
    ///
    /// # Returns
    /// Ok() on success, Err() otherwise.
    ///
    /// # Errors
    /// On storage errors.
    pub async fn set_latest_id(&self, repository_id: u64, release_id: Option<u64>) -> Result<(), StorageError> {
        let q = match release_id {
            Some(id) => sqlx::query(
                "INSERT INTO repository_latest_releases (release_id, repository_id, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6)) \
                 ON DUPLICATE KEY UPDATE release_id = VALUES(release_id), updated_at = VALUES(updated_at)",
            )
            .bind(id)
            .bind(repository_id),
            None => sqlx::query("DELETE FROM repository_latest_releases WHERE repository_id = ?").bind(repository_id),
        };
        q.execute(&self.pool).await.map(|_| ()).map_err(|e| map_error(&e, "repository_latest_releases"))
    }
}
