//! MySQL implementations of the `gitvault-repo-admin` ports over the legacy
//! tables of `schemas/repo_admin` (repository root) and
//! `repository_invitations` (`schemas/repositories`).
//!
//! | Port | Legacy table |
//! |---|---|
//! | `DeployKeyStore` | `public_keys` (rows with `repository_id`; user keys only count for fingerprint uniqueness) |
//! | `StarStore` | `stars` (`starrable_type = 'Repository'`) |
//! | `TopicStore` | `topics` and `repository_topics` (applied states `created`, `suggested`) |
//! | `AutolinkStore` | `key_links` (`owner_type = 'Repository'`) |
//! | `InvitationStore` | `repository_invitations` (user invitees) |
//!
//! Times are `datetime` columns in UTC, read and written as Unix seconds.
//! Spammy-user filtering of stars is the accounts domain's and is not
//! applied here; `user_hidden` rows are left out.

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repo_admin::autolink::{Autolink, AutolinkStore};
use gitvault_repo_admin::deploy_key::{DeployKey, DeployKeyStore};
use gitvault_repo_admin::invitation::{Invitation, InvitationStore, InvitePermission};
use gitvault_repo_admin::star::{Star, StarStore, STARRED_REPOSITORY_LIMIT};
use gitvault_repo_admin::topic::TopicStore;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// `datetime` from Unix seconds.
const AT: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// Shared row decoding.
struct Rows;

impl Rows {
    /// A storage error for a row that does not decode.
    fn bad(table: &str, what: impl std::fmt::Display) -> StorageError {
        StorageError::Other(format!("{table}: {what}"))
    }

    /// A repository id column.
    fn repo(row: &MySqlRow, col: &str, table: &str) -> Result<RepoId, StorageError> {
        let id: u64 = row.try_get(col).map_err(|e| Self::bad(table, e))?;
        RepoId::new(id).ok_or_else(|| Self::bad(table, format!("{col} is 0")))
    }
}

// ------------------------------------------------------------ deploy keys

/// Deploy keys in `public_keys`.
#[derive(Clone)]
pub struct MysqlDeployKeys {
    pool: MySqlPool,
}

impl MysqlDeployKeys {
    const SELECT: &'static str = "SELECT id, repository_id, `key`, title, fingerprint_sha256, read_only, \
         verified_at IS NOT NULL AS verified, creator_id, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', accessed_at) AS accessed \
         FROM public_keys";

    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `public_keys`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Decodes a row of [`Self::SELECT`].
    ///
    /// # Errors
    /// `StorageError::Other` for a column that does not decode.
    fn key(row: &MySqlRow) -> Result<DeployKey, StorageError> {
        let t = "public_keys";
        let e = |x: sqlx::Error| Rows::bad(t, x);
        let key: Vec<u8> = row.try_get("key").map_err(e)?;
        let fp: Vec<u8> = row.try_get("fingerprint_sha256").map_err(e)?;
        Ok(DeployKey {
            id: row.try_get("id").map_err(e)?,
            repository_id: Rows::repo(row, "repository_id", t)?,
            key: String::from_utf8(key).map_err(|_| Rows::bad(t, "key is not UTF-8"))?,
            stored_title: row.try_get("title").map_err(e)?,
            fingerprint_sha256: String::from_utf8(fp).map_err(|_| Rows::bad(t, "fingerprint is not UTF-8"))?,
            read_only: row.try_get::<Option<bool>, _>("read_only").map_err(e)?.unwrap_or(false),
            verified: row.try_get::<i64, _>("verified").map_err(e)? == 1,
            creator_id: row.try_get("creator_id").map_err(e)?,
            created_at: row.try_get::<Option<i64>, _>("created").map_err(e)?.unwrap_or(0),
            accessed_at: row.try_get("accessed").map_err(e)?,
        })
    }

    /// Deploy keys matching a condition.
    ///
    /// # Parameters:
    /// - `cond`: SQL after `WHERE repository_id IS NOT NULL AND` (one `?`).
    /// - `bind`: its value.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn select(&self, cond: &str, bind: impl ToString) -> Result<Vec<DeployKey>, StorageError> {
        let sql = format!("{} WHERE repository_id IS NOT NULL AND {cond} ORDER BY id", Self::SELECT);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(bind.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "public_keys"))?;
        rows.iter().map(Self::key).collect()
    }
}

impl DeployKeyStore for MysqlDeployKeys {
    async fn list(&self, repo: RepoId) -> Result<Vec<DeployKey>, StorageError> {
        self.select("repository_id = ?", repo.get()).await
    }

    async fn get(&self, repo: RepoId, id: u64) -> Result<Option<DeployKey>, StorageError> {
        Ok(self.select("id = ?", id).await?.into_iter().find(|k| k.repository_id == repo))
    }

    async fn find_by_fingerprint(&self, fingerprint_sha256: &str) -> Result<Option<DeployKey>, StorageError> {
        Ok(self.select("fingerprint_sha256 = ?", fingerprint_sha256).await?.into_iter().next())
    }

    async fn find(&self, id: u64) -> Result<Option<DeployKey>, StorageError> {
        Ok(self.select("id = ?", id).await?.into_iter().next())
    }

    async fn fingerprint_in_use(&self, fingerprint_sha256: &str) -> Result<bool, StorageError> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public_keys WHERE fingerprint_sha256 = ?")
            .bind(fingerprint_sha256.as_bytes())
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "public_keys"))?;
        Ok(n > 0)
    }

    async fn insert(&self, key: DeployKey) -> Result<DeployKey, StorageError> {
        // `username` is NOT NULL; legacy fills it for user keys only.
        let sql = format!(
            "INSERT INTO public_keys (repository_id, `key`, username, title, fingerprint_sha256, read_only, creator_id, \
             created_at, updated_at, verified_at, accessed_at) \
             VALUES (?, ?, '', ?, ?, ?, ?, {AT}, {AT}, IF(?, {AT}, NULL), {AT})"
        );
        let r = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(key.repository_id.get())
            .bind(key.key.as_bytes())
            .bind(key.stored_title.as_deref())
            .bind(key.fingerprint_sha256.as_bytes())
            .bind(key.read_only)
            .bind(key.creator_id)
            .bind(key.created_at)
            .bind(key.created_at)
            .bind(key.verified)
            .bind(key.created_at)
            .bind(key.accessed_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "public_keys"))?;
        Ok(DeployKey { id: r.last_insert_id(), ..key })
    }

    async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM public_keys WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repo.get())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "public_keys"))?;
        Ok(r.rows_affected() == 1)
    }
}

// ------------------------------------------------------------------ stars

/// Repository stars in `stars`.
#[derive(Clone)]
pub struct MysqlStars {
    pool: MySqlPool,
}

impl MysqlStars {
    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `stars`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Stars matching a condition, oldest first.
    ///
    /// # Parameters:
    /// - `cond`: SQL condition with one `?`.
    /// - `bind`: its value.
    /// - `limit`: at most this many.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn select(&self, cond: &str, bind: u64, limit: usize) -> Result<Vec<Star>, StorageError> {
        let sql = format!(
            "SELECT user_id, starrable_id, TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created FROM stars \
             WHERE starrable_type = 'Repository' AND user_hidden = 0 AND {cond} ORDER BY created_at, id LIMIT {limit}"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(bind)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "stars"))?;
        rows.iter()
            .map(|r| {
                let e = |x: sqlx::Error| Rows::bad("stars", x);
                Ok(Star {
                    user_id: r.try_get::<i64, _>("user_id").map_err(e)? as u64,
                    repository_id: RepoId::new(r.try_get::<i64, _>("starrable_id").map_err(e)? as u64)
                        .ok_or_else(|| Rows::bad("stars", "starrable_id is 0"))?,
                    created_at: r.try_get("created").map_err(e)?,
                })
            })
            .collect()
    }
}

impl StarStore for MysqlStars {
    async fn for_repo(&self, repo: RepoId) -> Result<Vec<Star>, StorageError> {
        self.select("starrable_id = ?", repo.get(), usize::MAX >> 2).await
    }

    async fn for_user(&self, user: u64) -> Result<Vec<Star>, StorageError> {
        self.select("user_id = ?", user, STARRED_REPOSITORY_LIMIT).await
    }

    async fn get(&self, repo: RepoId, user: u64) -> Result<Option<Star>, StorageError> {
        Ok(self.select("user_id = ?", user, STARRED_REPOSITORY_LIMIT).await?.into_iter().find(|s| s.repository_id == repo))
    }

    async fn add(&self, star: Star) -> Result<bool, StorageError> {
        let sql = format!(
            "INSERT IGNORE INTO stars (user_id, starrable_id, starrable_type, created_at) VALUES (?, ?, 'Repository', {AT})"
        );
        let r = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(star.user_id)
            .bind(star.repository_id.get())
            .bind(star.created_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "stars"))?;
        Ok(r.rows_affected() == 1)
    }

    async fn remove(&self, repo: RepoId, user: u64) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM stars WHERE user_id = ? AND starrable_id = ? AND starrable_type = 'Repository'")
            .bind(user)
            .bind(repo.get())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "stars"))?;
        Ok(r.rows_affected() == 1)
    }

    async fn count(&self, repo: RepoId) -> Result<u64, StorageError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM stars WHERE starrable_id = ? AND starrable_type = 'Repository' AND user_hidden = 0",
        )
        .bind(repo.get())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| map_error(&e, "stars"))?;
        Ok(n as u64)
    }
}

// ----------------------------------------------------------------- topics

/// Applied repository topics in `topics` and `repository_topics`.
#[derive(Clone)]
pub struct MysqlTopics {
    pool: MySqlPool,
}

impl MysqlTopics {
    /// `RepositoryTopic` state `created` (repository_topic.rb:19-21).
    const CREATED: i32 = 1;

    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding the topic tables and `repositories`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

impl TopicStore for MysqlTopics {
    async fn list(&self, repo: RepoId) -> Result<Vec<String>, StorageError> {
        sqlx::query_scalar(
            "SELECT t.name FROM repository_topics rt JOIN topics t ON t.id = rt.topic_id \
             WHERE rt.repository_id = ? AND rt.state IN (1, 2) ORDER BY rt.id",
        )
        .bind(repo.get())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| map_error(&e, "repository_topics"))
    }

    /// # Note
    /// Topics missing from `topics` are created; the applier recorded in
    /// `repository_topics.user_id` is the repository owner (the port carries
    /// no actor).
    async fn set(&self, repo: RepoId, names: &[String]) -> Result<(), StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "repository_topics");
        let mut tx = self.pool.begin().await.map_err(err)?;
        let owner: Option<u64> = sqlx::query_scalar("SELECT owner_id FROM repositories WHERE id = ?")
            .bind(repo.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "repositories"))?;
        let Some(owner) = owner else {
            return Err(StorageError::Other(format!("repositories: no repository {}", repo.get())));
        };
        let mut keep: Vec<u64> = Vec::new();
        for name in names {
            sqlx::query(
                "INSERT INTO topics (name, created_at, updated_at) VALUES (?, UTC_TIMESTAMP(), UTC_TIMESTAMP()) \
                 ON DUPLICATE KEY UPDATE id = id",
            )
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "topics"))?;
            let id: u64 = sqlx::query_scalar("SELECT id FROM topics WHERE name = ?")
                .bind(name)
                .fetch_one(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "topics"))?;
            keep.push(id);
        }
        let sql = if keep.is_empty() {
            "DELETE FROM repository_topics WHERE repository_id = ? AND state IN (1, 2)".to_owned()
        } else {
            format!(
                "DELETE FROM repository_topics WHERE repository_id = ? AND state IN (1, 2) AND topic_id NOT IN ({})",
                vec!["?"; keep.len()].join(", ")
            )
        };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(repo.get());
        for id in &keep {
            q = q.bind(*id);
        }
        q.execute(&mut *tx).await.map_err(err)?;
        for id in &keep {
            // A declined suggestion becomes applied.
            sqlx::query(
                "INSERT INTO repository_topics (repository_id, topic_id, state, user_id, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP()) \
                 ON DUPLICATE KEY UPDATE state = IF(state IN (1, 2), state, VALUES(state)), updated_at = UTC_TIMESTAMP()",
            )
            .bind(repo.get())
            .bind(*id)
            .bind(Self::CREATED)
            .bind(owner)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        }
        tx.commit().await.map_err(err)
    }
}

// -------------------------------------------------------------- autolinks

/// Repository autolinks in `key_links`.
#[derive(Clone)]
pub struct MysqlAutolinks {
    pool: MySqlPool,
}

impl MysqlAutolinks {
    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `key_links`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// The repository's links, optionally one id.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn select(&self, repo: RepoId, id: Option<u64>) -> Result<Vec<Autolink>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, owner_id, key_prefix, url_template, is_alphanumeric FROM key_links \
             WHERE owner_type = 'Repository' AND owner_id = ? AND (? IS NULL OR id = ?) ORDER BY id",
        )
        .bind(repo.get())
        .bind(id)
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| map_error(&e, "key_links"))?;
        rows.iter()
            .map(|r| {
                let e = |x: sqlx::Error| Rows::bad("key_links", x);
                Ok(Autolink {
                    id: r.try_get("id").map_err(e)?,
                    repository_id: Rows::repo(r, "owner_id", "key_links")?,
                    key_prefix: r.try_get("key_prefix").map_err(e)?,
                    url_template: r.try_get("url_template").map_err(e)?,
                    is_alphanumeric: r.try_get("is_alphanumeric").map_err(e)?,
                })
            })
            .collect()
    }
}

impl AutolinkStore for MysqlAutolinks {
    async fn list(&self, repo: RepoId) -> Result<Vec<Autolink>, StorageError> {
        self.select(repo, None).await
    }

    async fn get(&self, repo: RepoId, id: u64) -> Result<Option<Autolink>, StorageError> {
        Ok(self.select(repo, Some(id)).await?.into_iter().next())
    }

    async fn insert(&self, link: Autolink) -> Result<Autolink, StorageError> {
        let r = sqlx::query(
            "INSERT INTO key_links (key_prefix, url_template, owner_type, owner_id, is_alphanumeric) VALUES (?, ?, 'Repository', ?, ?)",
        )
        .bind(&link.key_prefix)
        .bind(&link.url_template)
        .bind(link.repository_id.get())
        .bind(link.is_alphanumeric)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "key_links"))?;
        Ok(Autolink { id: r.last_insert_id(), ..link })
    }

    async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM key_links WHERE id = ? AND owner_type = 'Repository' AND owner_id = ?")
            .bind(id)
            .bind(repo.get())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "key_links"))?;
        Ok(r.rows_affected() == 1)
    }
}

// ------------------------------------------------------------ invitations

/// User invitations in `repository_invitations`.
#[derive(Clone)]
pub struct MysqlInvitations {
    pool: MySqlPool,
}

impl MysqlInvitations {
    const SELECT: &'static str = "SELECT id, repository_id, invitee_id, inviter_id, permissions, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created FROM repository_invitations";

    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `repository_invitations`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// `enum :permissions` (repository_invitation.rb:52).
    fn code(p: InvitePermission) -> i8 {
        match p {
            InvitePermission::Read => 0,
            InvitePermission::Write => 1,
            InvitePermission::Admin => 2,
            InvitePermission::Triage => 3,
            InvitePermission::Maintain => 4,
            InvitePermission::TriagePlus => 5,
        }
    }

    /// The inverse of [`Self::code`].
    fn permission(code: i8) -> Option<InvitePermission> {
        Some(match code {
            0 => InvitePermission::Read,
            1 => InvitePermission::Write,
            2 => InvitePermission::Admin,
            3 => InvitePermission::Triage,
            4 => InvitePermission::Maintain,
            5 => InvitePermission::TriagePlus,
            _ => return None,
        })
    }

    /// User invitations matching a condition, in id order.
    ///
    /// # Parameters:
    /// - `cond`: SQL condition (placeholders only).
    /// - `binds`: its values.
    ///
    /// # Note
    /// `can_expire` is `true`: the sponsorship and advisory workspace
    /// invitations that never expire are not created by this server.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn select(&self, cond: &str, binds: &[u64]) -> Result<Vec<Invitation>, StorageError> {
        let sql = format!("{} WHERE invitee_id IS NOT NULL AND {cond} ORDER BY id", Self::SELECT);
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for b in binds {
            q = q.bind(*b);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "repository_invitations"))?;
        rows.iter()
            .map(|r| {
                let e = |x: sqlx::Error| Rows::bad("repository_invitations", x);
                Ok(Invitation {
                    id: r.try_get("id").map_err(e)?,
                    repository_id: Rows::repo(r, "repository_id", "repository_invitations")?,
                    invitee_id: r.try_get("invitee_id").map_err(e)?,
                    inviter_id: r.try_get("inviter_id").map_err(e)?,
                    permission: r.try_get::<Option<i8>, _>("permissions").map_err(e)?.and_then(Self::permission),
                    created_at: r.try_get("created").map_err(e)?,
                    can_expire: true,
                })
            })
            .collect()
    }
}

impl InvitationStore for MysqlInvitations {
    async fn list_for_repo(&self, repo: RepoId) -> Result<Vec<Invitation>, StorageError> {
        self.select("repository_id = ?", &[repo.get()]).await
    }

    async fn list_for_invitee(&self, user: u64) -> Result<Vec<Invitation>, StorageError> {
        self.select("invitee_id = ?", &[user]).await
    }

    async fn get(&self, id: u64) -> Result<Option<Invitation>, StorageError> {
        Ok(self.select("id = ?", &[id]).await?.into_iter().next())
    }

    async fn find(&self, repo: RepoId, invitee: u64) -> Result<Option<Invitation>, StorageError> {
        Ok(self.select("repository_id = ? AND invitee_id = ?", &[repo.get(), invitee]).await?.into_iter().next())
    }

    async fn count_since(&self, repo: RepoId, since: i64) -> Result<usize, StorageError> {
        let sql = format!("SELECT COUNT(*) FROM repository_invitations WHERE repository_id = ? AND created_at >= {AT}");
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(since)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "repository_invitations"))?;
        Ok(n as usize)
    }

    async fn insert(&self, inv: Invitation) -> Result<Invitation, StorageError> {
        let sql = format!(
            "INSERT INTO repository_invitations (repository_id, inviter_id, invitee_id, permissions, created_at) \
             VALUES (?, ?, ?, ?, {AT})"
        );
        let r = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(inv.repository_id.get())
            .bind(inv.inviter_id)
            .bind(inv.invitee_id)
            .bind(inv.permission.map(Self::code))
            .bind(inv.created_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "repository_invitations"))?;
        Ok(Invitation { id: r.last_insert_id(), ..inv })
    }

    async fn update(&self, inv: Invitation) -> Result<(), StorageError> {
        let sql = format!(
            "UPDATE repository_invitations SET repository_id = ?, inviter_id = ?, invitee_id = ?, permissions = ?, \
             created_at = {AT} WHERE id = ?"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(inv.repository_id.get())
            .bind(inv.inviter_id)
            .bind(inv.invitee_id)
            .bind(inv.permission.map(Self::code))
            .bind(inv.created_at)
            .bind(inv.id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "repository_invitations"))?;
        Ok(())
    }

    async fn delete(&self, id: u64) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM repository_invitations WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "repository_invitations"))?;
        Ok(r.rows_affected() == 1)
    }
}
