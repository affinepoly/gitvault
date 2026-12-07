//! `gitvault_commit_comments::ports::{CommitCommentStore,
//! CommitCommentReactionStore}` over the legacy `commit_comments` and
//! `commit_comment_reactions` tables (`issues_pull_requests` keyspace,
//! `schemas/issues_pull_requests/0005_commit_comments.sql`).
//!
//! Mapping: `body` is the comment text as UTF-8 bytes (legacy stores the
//! raw body in the blob), `path` the UTF-8 path; a NULL `user_id` is a
//! deleted author (ghost). Times are Unix seconds, written and read
//! independently of the session time zone. Reactions are unique on
//! `(user_id, commit_comment_id, content)`: the unique key decides
//! "already reacted".

use gitvault_commit_comments::model::{CommitComment, CommitCommentId};
use gitvault_commit_comments::ports::{CommentRow, CommitCommentReactionStore, CommitCommentStore};
use gitvault_commit_comments::reaction::{CommitCommentReaction, Emotion, ReactStatus, ReactionId};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_timeline::ids::UserId;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// `DATE_ADD` base for writing Unix seconds.
const FROM_UNIX: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

const COMMENT_SQL: &str = "SELECT id, repository_id, user_id, commit_id, body, path, line, position, user_hidden, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated \
    FROM commit_comments";

const REACTION_SQL: &str = "SELECT id, commit_comment_id, user_id, content, user_hidden, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created \
    FROM commit_comment_reactions";

/// Commit comments and their reactions in MySQL.
#[derive(Clone)]
pub struct MysqlCommitCommentStore {
    pool: MySqlPool,
}

impl MysqlCommitCommentStore {
    /// A store on the `issues_pull_requests` pool.
    ///
    /// # Parameters:
    /// - `pool`: the pool holding `commit_comments` and `commit_comment_reactions`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// A storage error for a row that does not decode.
    ///
    /// # Parameters:
    /// - `table`: the table read.
    /// - `e`: what went wrong.
    ///
    /// # Returns
    /// `StorageError::Other` naming the table.
    fn bad(table: &str, e: impl std::fmt::Display) -> StorageError {
        StorageError::Other(format!("{table}: {e}"))
    }

    /// Decodes one `commit_comments` row of [`COMMENT_SQL`].
    ///
    /// # Parameters:
    /// - `r`: the row.
    ///
    /// # Returns
    /// The comment.
    ///
    /// # Errors
    /// `StorageError::Other` when a column does not decode.
    fn comment_from_row(r: &MySqlRow) -> Result<CommitComment, StorageError> {
        let get = |e: sqlx::Error| Self::bad("commit_comments", e);
        let text = |col: &str, raw: Option<Vec<u8>>| -> Result<Option<String>, StorageError> {
            raw.map(|b| String::from_utf8(b).map_err(|e| Self::bad("commit_comments", format!("{col}: {e}")))).transpose()
        };
        let id: i32 = r.try_get("id").map_err(get)?;
        let user: Option<i32> = r.try_get("user_id").map_err(get)?;
        let created: Option<i64> = r.try_get("created").map_err(get)?;
        let updated: Option<i64> = r.try_get("updated").map_err(get)?;
        let line: Option<i32> = r.try_get("line").map_err(get)?;
        let position: Option<i32> = r.try_get("position").map_err(get)?;
        Ok(CommitComment {
            id: CommitCommentId(id as u64),
            repo: RepoId::new(r.try_get("repository_id").map_err(get)?)
                .ok_or_else(|| Self::bad("commit_comments", "repository_id 0"))?,
            user: user.map(|u| UserId(u as u64)),
            commit_id: r.try_get("commit_id").map_err(get)?,
            body: text("body", r.try_get("body").map_err(get)?)?.unwrap_or_default(),
            path: text("path", r.try_get("path").map_err(get)?)?,
            position: position.map(i64::from),
            line: line.map(i64::from),
            created_at: created.unwrap_or(0),
            updated_at: updated.or(created).unwrap_or(0),
            user_hidden: r.try_get::<i8, _>("user_hidden").map_err(get)? != 0,
        })
    }

    /// Decodes one `commit_comment_reactions` row of [`REACTION_SQL`].
    ///
    /// # Parameters:
    /// - `r`: the row.
    ///
    /// # Returns
    /// The reaction.
    ///
    /// # Errors
    /// `StorageError::Other` when a column does not decode or the content is
    /// not a known emotion.
    fn reaction_from_row(r: &MySqlRow) -> Result<CommitCommentReaction, StorageError> {
        let get = |e: sqlx::Error| Self::bad("commit_comment_reactions", e);
        let content: String = r.try_get("content").map_err(get)?;
        Ok(CommitCommentReaction {
            id: ReactionId(r.try_get("id").map_err(get)?),
            comment: CommitCommentId(r.try_get("commit_comment_id").map_err(get)?),
            user: UserId(r.try_get("user_id").map_err(get)?),
            emotion: Emotion::from_content(&content)
                .ok_or_else(|| Self::bad("commit_comment_reactions", format!("unknown content {content:?}")))?,
            created_at: r.try_get("created").map_err(get)?,
            user_hidden: r.try_get::<i8, _>("user_hidden").map_err(get)? != 0,
        })
    }

    /// The comments matching a filter, ordered by id.
    ///
    /// # Parameters:
    /// - `filter`: the WHERE clause, with `?` for `repo` then `extra`.
    /// - `repo`: the repository.
    /// - `extra`: a second bound value, if the filter has one.
    ///
    /// # Returns
    /// The comments.
    ///
    /// # Errors
    /// The query's storage error.
    async fn comments_where(&self, filter: &str, repo: RepoId, extra: Option<&str>) -> Result<Vec<CommitComment>, StorageError> {
        let sql = format!("{COMMENT_SQL} WHERE {filter} ORDER BY id");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(repo.get());
        if let Some(v) = extra {
            q = q.bind(v);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "commit_comments"))?;
        rows.iter().map(Self::comment_from_row).collect()
    }
}

impl CommitCommentStore for MysqlCommitCommentStore {
    async fn insert<'a>(&'a self, row: &'a CommentRow) -> Result<CommitComment, StorageError> {
        let user = i32::try_from(row.user.0).map_err(|_| Self::bad("commit_comments", "user_id out of range"))?;
        let narrow = |v: Option<i64>, col: &str| -> Result<Option<i32>, StorageError> {
            v.map(|x| i32::try_from(x).map_err(|_| Self::bad("commit_comments", format!("{col} out of range")))).transpose()
        };
        let sql = format!(
            "INSERT INTO commit_comments (body, commit_id, path, repository_id, user_id, line, position, \
             created_at, updated_at, user_hidden) VALUES (?, ?, ?, ?, ?, ?, ?, {FROM_UNIX}, {FROM_UNIX}, ?)"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(row.body.as_bytes())
            .bind(&row.commit_id)
            .bind(row.path.as_deref().map(str::as_bytes))
            .bind(row.repo.get())
            .bind(user)
            .bind(narrow(row.line, "line")?)
            .bind(narrow(row.position, "position")?)
            .bind(row.created_at)
            .bind(row.created_at)
            .bind(row.user_hidden)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comments"))?;
        let id = CommitCommentId(res.last_insert_id());
        CommitCommentStore::get(self, row.repo, id).await?.ok_or_else(|| Self::bad("commit_comments", "inserted row not found"))
    }

    async fn get(&self, repo: RepoId, id: CommitCommentId) -> Result<Option<CommitComment>, StorageError> {
        let sql = format!("{COMMENT_SQL} WHERE repository_id = ? AND id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comments"))?;
        row.as_ref().map(Self::comment_from_row).transpose()
    }

    async fn list_for_repo(&self, repo: RepoId) -> Result<Vec<CommitComment>, StorageError> {
        self.comments_where("repository_id = ?", repo, None).await
    }

    async fn list_for_commit<'a>(&'a self, repo: RepoId, commit_id: &'a str) -> Result<Vec<CommitComment>, StorageError> {
        self.comments_where("repository_id = ? AND commit_id = ?", repo, Some(commit_id)).await
    }

    async fn update_body<'a>(
        &'a self,
        repo: RepoId,
        id: CommitCommentId,
        body: &'a str,
        now: i64,
    ) -> Result<Option<CommitComment>, StorageError> {
        // `updated_at` is assigned first, so it compares the old body.
        let sql = format!(
            "UPDATE commit_comments SET updated_at = IF(body <=> ?, updated_at, {FROM_UNIX}), body = ? \
             WHERE repository_id = ? AND id = ?"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(body.as_bytes())
            .bind(now)
            .bind(body.as_bytes())
            .bind(repo.get())
            .bind(id.0)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comments"))?;
        CommitCommentStore::get(self, repo, id).await
    }

    async fn delete(&self, repo: RepoId, id: CommitCommentId) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await.map_err(|e| map_error(&e, "commit_comments"))?;
        let removed = sqlx::query("DELETE FROM commit_comments WHERE repository_id = ? AND id = ?")
            .bind(repo.get())
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "commit_comments"))?
            .rows_affected()
            == 1;
        if removed {
            sqlx::query("DELETE FROM commit_comment_reactions WHERE commit_comment_id = ?")
                .bind(id.0)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "commit_comment_reactions"))?;
        }
        tx.commit().await.map_err(|e| map_error(&e, "commit_comments"))?;
        Ok(removed)
    }
}

impl CommitCommentReactionStore for MysqlCommitCommentStore {
    async fn list(&self, comment: CommitCommentId) -> Result<Vec<CommitCommentReaction>, StorageError> {
        let sql = format!("{REACTION_SQL} WHERE commit_comment_id = ? ORDER BY id");
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comment_reactions"))?;
        rows.iter().map(Self::reaction_from_row).collect()
    }

    async fn get(&self, comment: CommitCommentId, id: ReactionId) -> Result<Option<CommitCommentReaction>, StorageError> {
        let sql = format!("{REACTION_SQL} WHERE commit_comment_id = ? AND id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .bind(id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comment_reactions"))?;
        row.as_ref().map(Self::reaction_from_row).transpose()
    }

    async fn react(
        &self,
        comment: CommitCommentId,
        user: UserId,
        emotion: Emotion,
        user_hidden: bool,
        now: i64,
    ) -> Result<(ReactStatus, CommitCommentReaction), StorageError> {
        let sql = format!(
            "INSERT IGNORE INTO commit_comment_reactions (commit_comment_id, content, user_id, user_hidden, \
             created_at, updated_at, repository_id) \
             SELECT ?, ?, ?, ?, {FROM_UNIX}, {FROM_UNIX}, c.repository_id FROM commit_comments c WHERE c.id = ?"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .bind(emotion.content())
            .bind(user.0)
            .bind(user_hidden)
            .bind(now)
            .bind(now)
            .bind(comment.0)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comment_reactions"))?;
        let status = if res.rows_affected() == 1 { ReactStatus::Created } else { ReactStatus::Exists };
        let sql = format!("{REACTION_SQL} WHERE commit_comment_id = ? AND user_id = ? AND content = ? LIMIT 1");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .bind(user.0)
            .bind(emotion.content())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comment_reactions"))?
            .ok_or_else(|| Self::bad("commit_comment_reactions", "no such commit comment"))?;
        Ok((status, Self::reaction_from_row(&row)?))
    }

    async fn unreact(&self, comment: CommitCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM commit_comment_reactions WHERE commit_comment_id = ? AND user_id = ? AND content = ?")
            .bind(comment.0)
            .bind(user.0)
            .bind(emotion.content())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "commit_comment_reactions"))?;
        Ok(())
    }
}
