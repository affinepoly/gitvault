//! `gitvault_review_comments::ports::CommentStore` over the legacy tables.

use gitvault_core::refs::Oid;
use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueNumber, PullRequestId, UserId};
use gitvault_review_comments::model::{
    Comment, CommentState, Reaction, ReactionId, ReviewCommentId, ReviewId, ReviewThreadId, SubjectType, Thread,
};
use gitvault_review_comments::ports::CommentStore;
use gitvault_timeline::reaction::Emotion;
use serde_json::Value;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlConnection, MySqlPool, Row};

use crate::pulls::rows::{compress_body, decompress_body};
use crate::pulls::{bad_data, se, MysqlPullStore};
use crate::review_comments::positioning::Positioning;

const EPOCH: &str = "'1970-01-01 00:00:00'";

const THREAD_SQL: &str = "SELECT t.id, t.repository_id, t.pull_request_id, i.number, t.pull_request_review_id, \
    t.subject_type, CAST(t.path AS CHAR) AS path, t.commit_id, t.original_commit_id, t.original_base_commit_id, \
    t.position, t.original_position, t.compressed_diff_hunk, t.left_blob, t.blob_position, \
    t.start_position_offset, (t.resolved_at IS NOT NULL) AS resolved, t.outdated, \
    CAST(t.original_positioning AS CHAR) AS original_positioning, \
    CAST(t.latest_positioning AS CHAR) AS latest_positioning \
    FROM pull_request_review_threads t \
    JOIN issues i ON i.pull_request_id = t.pull_request_id AND i.repository_id = t.repository_id";

const COMMENT_SQL: &str = "SELECT c.id, c.repository_id, c.pull_request_id, c.pull_request_review_thread_id, \
    c.pull_request_review_id, c.user_id, c.body, c.state, c.reply_to_id, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', c.created_at) AS created, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', c.updated_at) AS updated, c.user_hidden \
    FROM pull_request_review_comments c";

const REACTION_SQL: &str = "SELECT id, pull_request_review_comment_id, user_id, content, user_hidden, \
    TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created \
    FROM pull_request_review_comment_reactions";

/// Review threads, comments and reactions in `pull_request_review_threads`,
/// `pull_request_review_comments` and `pull_request_review_comment_reactions`
/// (`issues_pull_requests` keyspace). See the module docs for the mapping.
#[derive(Clone)]
pub struct MysqlCommentStore {
    pulls: MysqlPullStore,
}

impl MysqlCommentStore {
    /// A store on the `issues_pull_requests` pool.
    ///
    /// # Parameters:
    /// - `pool`: the `issues_pull_requests` keyspace.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pulls: MysqlPullStore::new(pool) }
    }

    fn pool(&self) -> &MySqlPool {
        self.pulls.pool()
    }

    fn thread_from_row(r: &MySqlRow) -> Result<Thread, StorageError> {
        let get = |e: sqlx::Error| bad_data(format!("pull_request_review_threads: {e}"));
        let oid = |col: &str, v: Option<String>| -> Result<Option<Oid>, StorageError> {
            match v.filter(|s| !s.is_empty()) {
                None => Ok(None),
                Some(s) => Oid::new(&s).map(Some).ok_or_else(|| bad_data(format!("pull_request_review_threads.{col}: {s:?}"))),
            }
        };
        let positioning = |col: &str| -> Result<Option<Positioning>, StorageError> {
            let raw: Option<String> = r.try_get(col).map_err(get)?;
            Ok(raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| Positioning::from_json(&v)))
        };
        let repo: u64 = r.try_get("repository_id").map_err(get)?;
        let number: i64 = r.try_get("number").map_err(get)?;
        let subject: Option<i8> = r.try_get("subject_type").map_err(get)?;
        let subject_type = match subject.unwrap_or(0) {
            0 => SubjectType::Line,
            1 => SubjectType::File,
            v => return Err(bad_data(format!("pull_request_review_threads.subject_type: {v}"))),
        };
        let commit_id = oid("commit_id", r.try_get("commit_id").map_err(get)?)?;
        let original_commit_id = oid("original_commit_id", r.try_get("original_commit_id").map_err(get)?)?;
        let (commit_id, original_commit_id) = match (commit_id, original_commit_id) {
            (Some(c), Some(o)) => (c, o),
            (Some(c), None) => (c.clone(), c),
            (None, Some(o)) => (o.clone(), o),
            (None, None) => return Err(bad_data("pull_request_review_threads: no commit_id")),
        };
        let blob_position: Option<u32> = r.try_get("blob_position").map_err(get)?;
        let outdated = r.try_get::<i8, _>("outdated").map_err(get)? != 0;
        let original = positioning("original_positioning")?;
        let latest = positioning("latest_positioning")?;
        // Threads stored without a position fall back to the blob columns.
        let blob_line = blob_position.filter(|_| subject_type == SubjectType::Line).map(|p| p + 1);
        let line = if outdated { None } else { latest.as_ref().map_or(blob_line, Positioning::line) };
        let original_line = original.as_ref().map_or(blob_line, Positioning::line);
        let start = latest.as_ref().and_then(Positioning::start);
        let diff_hunk = decompress_body(r.try_get("compressed_diff_hunk").map_err(get)?)?;
        Ok(Thread {
            id: ReviewThreadId(r.try_get("id").map_err(get)?),
            repo: RepoId::new(repo).ok_or_else(|| bad_data("pull_request_review_threads.repository_id: zero"))?,
            pull: PullRequestId(r.try_get::<Option<u64>, _>("pull_request_id").map_err(get)?.unwrap_or_default()),
            pull_number: IssueNumber(u64::try_from(number).unwrap_or_default()),
            review: r.try_get::<Option<u64>, _>("pull_request_review_id").map_err(get)?.map(ReviewId),
            subject_type,
            path: r.try_get::<Option<String>, _>("path").map_err(get)?.unwrap_or_default(),
            commit_id,
            original_commit_id,
            original_base_commit_id: oid("original_base_commit_id", r.try_get("original_base_commit_id").map_err(get)?)?,
            position: r.try_get("position").map_err(get)?,
            original_position: r.try_get("original_position").map_err(get)?,
            diff_hunk,
            left_blob: r.try_get::<i8, _>("left_blob").map_err(get)? != 0,
            line,
            original_line,
            start_line: if outdated { None } else { start.map(|(l, _)| l) },
            original_start_line: original.as_ref().and_then(Positioning::start).map(|(l, _)| l),
            start_side: start.map(|(_, s)| s).or_else(|| original.as_ref().and_then(Positioning::start).map(|(_, s)| s)),
            start_position_offset: r.try_get("start_position_offset").map_err(get)?,
            resolved: r.try_get::<i64, _>("resolved").map_err(get)? != 0,
            outdated,
        })
    }

    fn comment_from_row(r: &MySqlRow) -> Result<Comment, StorageError> {
        let get = |e: sqlx::Error| bad_data(format!("pull_request_review_comments: {e}"));
        let repo: u64 = r.try_get("repository_id").map_err(get)?;
        let body: Option<Vec<u8>> = r.try_get("body").map_err(get)?;
        let body = String::from_utf8(body.unwrap_or_default())
            .map_err(|_| bad_data("pull_request_review_comments.body: not UTF-8"))?;
        let state = match r.try_get::<i32, _>("state").map_err(get)? {
            0 => CommentState::Pending,
            1 => CommentState::Submitted,
            v => return Err(bad_data(format!("pull_request_review_comments.state: {v}"))),
        };
        Ok(Comment {
            id: ReviewCommentId(r.try_get("id").map_err(get)?),
            repo: RepoId::new(repo).ok_or_else(|| bad_data("pull_request_review_comments.repository_id: zero"))?,
            pull: PullRequestId(r.try_get("pull_request_id").map_err(get)?),
            thread: ReviewThreadId(
                r.try_get::<Option<u64>, _>("pull_request_review_thread_id").map_err(get)?.unwrap_or_default(),
            ),
            review: ReviewId(r.try_get::<Option<u64>, _>("pull_request_review_id").map_err(get)?.unwrap_or_default()),
            user: UserId(r.try_get("user_id").map_err(get)?),
            body,
            state,
            reply_to: r.try_get::<Option<u64>, _>("reply_to_id").map_err(get)?.map(ReviewCommentId),
            created_at: r.try_get("created").map_err(get)?,
            updated_at: r.try_get("updated").map_err(get)?,
            user_hidden: r.try_get::<i8, _>("user_hidden").map_err(get)? != 0,
        })
    }

    fn reaction_from_row(r: &MySqlRow) -> Result<Reaction, StorageError> {
        let get = |e: sqlx::Error| bad_data(format!("pull_request_review_comment_reactions: {e}"));
        let content: String = r.try_get("content").map_err(get)?;
        Ok(Reaction {
            id: ReactionId(r.try_get("id").map_err(get)?),
            comment: ReviewCommentId(r.try_get("pull_request_review_comment_id").map_err(get)?),
            user: UserId(r.try_get("user_id").map_err(get)?),
            emotion: Emotion::from_content(&content)
                .ok_or_else(|| bad_data(format!("unknown reaction content {content:?}")))?,
            created_at: r.try_get("created").map_err(get)?,
            user_hidden: r.try_get::<i8, _>("user_hidden").map_err(get)? != 0,
        })
    }

    async fn comments_where(&self, filter: &str, id: u64) -> Result<Vec<Comment>, StorageError> {
        let sql = format!("{COMMENT_SQL} WHERE {filter} ORDER BY c.id");
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_all(self.pool())
            .await
            .map_err(se("pull_request_review_comments"))?;
        rows.iter().map(Self::comment_from_row).collect()
    }

    async fn insert_thread(conn: &mut MySqlConnection, t: &Thread, at: i64) -> Result<u64, StorageError> {
        let original = Positioning::original(t);
        let latest = Positioning::latest(t);
        let (blob_position, blob_path, blob_commit_oid) = match latest.as_ref().or(original.as_ref()) {
            Some(p) => {
                let (pos, path, oid) = p.blob_columns();
                (pos, Some(path.to_owned()), Some(oid.to_owned()))
            }
            None => (None, None, None),
        };
        let base = t.original_base_commit_id.as_ref().map(|o| o.as_str().to_owned());
        let sql = format!(
            "INSERT INTO pull_request_review_threads (pull_request_id, pull_request_review_id, created_at, updated_at, \
             resolved_at, path, commit_id, compressed_diff_hunk, position, original_commit_id, original_position, \
             original_base_commit_id, original_start_commit_id, original_end_commit_id, blob_position, blob_path, \
             blob_commit_oid, left_blob, outdated, start_position_offset, repository_id, subject_type, \
             original_positioning, latest_positioning) \
             VALUES (?, ?, DATE_ADD({EPOCH}, INTERVAL ? SECOND), DATE_ADD({EPOCH}, INTERVAL ? SECOND), \
             IF(?, DATE_ADD({EPOCH}, INTERVAL ? SECOND), NULL), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
             CAST(? AS JSON), CAST(? AS JSON))"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(t.pull.0)
            .bind(t.review.map(|r| r.0))
            .bind(at)
            .bind(at)
            .bind(t.resolved)
            .bind(at)
            .bind(t.path.as_bytes())
            .bind(t.commit_id.as_str())
            .bind(compress_body(t.diff_hunk.as_deref())?)
            .bind(t.position)
            .bind(t.original_commit_id.as_str())
            .bind(t.original_position)
            .bind(base.clone())
            .bind(base)
            .bind(t.original_commit_id.as_str())
            .bind(blob_position)
            .bind(blob_path.map(String::into_bytes))
            .bind(blob_commit_oid)
            .bind(t.left_blob)
            .bind(t.outdated)
            .bind(t.start_position_offset)
            .bind(t.repo.get())
            .bind(if t.subject_type == SubjectType::File { 1i8 } else { 0i8 })
            .bind(original.map(|p| p.to_json().to_string()))
            .bind(latest.map(|p| p.to_json().to_string()))
            .execute(&mut *conn)
            .await
            .map_err(se("pull_request_review_threads"))?;
        Ok(res.last_insert_id())
    }

    async fn insert_comment(conn: &mut MySqlConnection, c: &Comment) -> Result<u64, StorageError> {
        let sql = format!(
            "INSERT INTO pull_request_review_comments (pull_request_id, user_id, body, created_at, updated_at, \
             repository_id, state, pull_request_review_id, user_hidden, reply_to_id, pull_request_review_thread_id) \
             VALUES (?, ?, ?, DATE_ADD({EPOCH}, INTERVAL ? SECOND), DATE_ADD({EPOCH}, INTERVAL ? SECOND), \
             ?, ?, ?, ?, ?, ?)"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(c.pull.0)
            .bind(c.user.0)
            .bind(c.body.as_bytes())
            .bind(c.created_at)
            .bind(c.updated_at)
            .bind(c.repo.get())
            .bind(Self::state_value(c.state))
            .bind(c.review.0)
            .bind(c.user_hidden)
            .bind(c.reply_to.map(|r| r.0))
            .bind(c.thread.0)
            .execute(&mut *conn)
            .await
            .map_err(se("pull_request_review_comments"))?;
        Ok(res.last_insert_id())
    }

    /// Legacy comment `state` (pull_request_review_comment.rb:75-78).
    fn state_value(s: CommentState) -> i32 {
        match s {
            CommentState::Pending => 0,
            CommentState::Submitted => 1,
        }
    }
}

impl CommentStore for MysqlCommentStore {
    /// Reserves a `pull_request_reviews` row ([`MysqlPullStore::reserve_review_id`]),
    /// which `PullStore::save_review` claims.
    async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
        self.pulls.reserve_review_id().await.map(ReviewId)
    }

    async fn create(&self, thread: Option<Thread>, mut comment: Comment) -> Result<(Thread, Comment), StorageError> {
        let mut tx = self.pool().begin().await.map_err(se("pull_request_review_threads"))?;
        let thread = match thread {
            Some(mut t) => {
                t.id = ReviewThreadId(Self::insert_thread(&mut tx, &t, comment.created_at).await?);
                t
            }
            None => {
                let sql = format!("{THREAD_SQL} WHERE t.id = ?");
                let row = sqlx::query(sqlx::AssertSqlSafe(sql))
                    .bind(comment.thread.0)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(se("pull_request_review_threads"))?
                    .ok_or_else(|| StorageError::Other("no such thread".into()))?;
                Self::thread_from_row(&row)?
            }
        };
        comment.thread = thread.id;
        comment.id = ReviewCommentId(Self::insert_comment(&mut tx, &comment).await?);
        tx.commit().await.map_err(se("pull_request_review_comments"))?;
        Ok((thread, comment))
    }

    async fn thread(&self, id: ReviewThreadId) -> Result<Option<Thread>, StorageError> {
        let sql = format!("{THREAD_SQL} WHERE t.id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_request_review_threads"))?;
        row.as_ref().map(Self::thread_from_row).transpose()
    }

    async fn comment(&self, repo: RepoId, id: ReviewCommentId) -> Result<Option<Comment>, StorageError> {
        let sql = format!("{COMMENT_SQL} WHERE c.id = ? AND c.repository_id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .bind(repo.get())
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_request_review_comments"))?;
        row.as_ref().map(Self::comment_from_row).transpose()
    }

    async fn repo_comments(&self, repo: RepoId) -> Result<Vec<Comment>, StorageError> {
        self.comments_where("c.repository_id = ?", repo.get()).await
    }

    async fn pull_comments(&self, pull: PullRequestId) -> Result<Vec<Comment>, StorageError> {
        self.comments_where("c.pull_request_id = ?", pull.0).await
    }

    async fn thread_comments(&self, thread: ReviewThreadId) -> Result<Vec<Comment>, StorageError> {
        self.comments_where("c.pull_request_review_thread_id = ?", thread.0).await
    }

    async fn update_comment(&self, c: Comment) -> Result<(), StorageError> {
        let sql = format!(
            "UPDATE pull_request_review_comments SET body = ?, state = ?, pull_request_review_id = ?, \
             reply_to_id = ?, pull_request_review_thread_id = ?, user_hidden = ?, \
             created_at = DATE_ADD({EPOCH}, INTERVAL ? SECOND), updated_at = DATE_ADD({EPOCH}, INTERVAL ? SECOND) \
             WHERE id = ?"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(c.body.as_bytes())
            .bind(Self::state_value(c.state))
            .bind(c.review.0)
            .bind(c.reply_to.map(|r| r.0))
            .bind(c.thread.0)
            .bind(c.user_hidden)
            .bind(c.created_at)
            .bind(c.updated_at)
            .bind(c.id.0)
            .execute(self.pool())
            .await
            .map_err(se("pull_request_review_comments"))?;
        if res.rows_affected() == 0 {
            return Err(StorageError::Other("no such comment".into()));
        }
        Ok(())
    }

    /// One transaction: the comment, its reactions, the reparenting of its
    /// replies (`reparent_replies`: the oldest reply becomes the parent of
    /// the rest) and the thread once it has no comments left.
    async fn delete_comment(&self, id: ReviewCommentId) -> Result<bool, StorageError> {
        let mut tx = self.pool().begin().await.map_err(se("pull_request_review_comments"))?;
        let row = sqlx::query(
            "SELECT pull_request_id, pull_request_review_thread_id, reply_to_id \
             FROM pull_request_review_comments WHERE id = ? FOR UPDATE",
        )
        .bind(id.0)
        .fetch_optional(&mut *tx)
        .await
        .map_err(se("pull_request_review_comments"))?;
        let Some(row) = row else { return Ok(false) };
        let get = |e: sqlx::Error| bad_data(format!("pull_request_review_comments: {e}"));
        let pull: u64 = row.try_get(0).map_err(get)?;
        let thread: Option<u64> = row.try_get(1).map_err(get)?;
        let reply_to: Option<u64> = row.try_get(2).map_err(get)?;
        sqlx::query("DELETE FROM pull_request_review_comments WHERE id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_review_comments"))?;
        sqlx::query("DELETE FROM pull_request_review_comment_reactions WHERE pull_request_review_comment_id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_review_comment_reactions"))?;
        if reply_to.is_none() {
            let next: Option<u64> = sqlx::query_scalar(
                "SELECT id FROM pull_request_review_comments WHERE pull_request_id = ? AND reply_to_id = ? \
                 ORDER BY created_at, id LIMIT 1",
            )
            .bind(pull)
            .bind(id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("pull_request_review_comments"))?;
            if let Some(np) = next {
                sqlx::query(
                    "UPDATE pull_request_review_comments SET reply_to_id = IF(id = ?, NULL, ?) \
                     WHERE pull_request_id = ? AND reply_to_id = ?",
                )
                .bind(np)
                .bind(np)
                .bind(pull)
                .bind(id.0)
                .execute(&mut *tx)
                .await
                .map_err(se("pull_request_review_comments"))?;
            }
        }
        if let Some(thread) = thread {
            sqlx::query(
                "DELETE FROM pull_request_review_threads WHERE id = ? AND NOT EXISTS \
                 (SELECT 1 FROM pull_request_review_comments c WHERE c.pull_request_review_thread_id = ?)",
            )
            .bind(thread)
            .bind(thread)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_review_threads"))?;
        }
        tx.commit().await.map_err(se("pull_request_review_comments"))?;
        Ok(true)
    }

    async fn reactions(&self, comment: ReviewCommentId) -> Result<Vec<Reaction>, StorageError> {
        let sql = format!("{REACTION_SQL} WHERE pull_request_review_comment_id = ? ORDER BY id");
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .fetch_all(self.pool())
            .await
            .map_err(se("pull_request_review_comment_reactions"))?;
        rows.iter().map(Self::reaction_from_row).collect()
    }

    /// `INSERT IGNORE` on the identity key (user, comment, content); the
    /// existing row is returned when nothing was inserted.
    async fn react(&self, reaction: Reaction) -> Result<(Reaction, bool), StorageError> {
        let sql = format!(
            "INSERT IGNORE INTO pull_request_review_comment_reactions (pull_request_review_comment_id, content, \
             user_id, user_hidden, created_at, updated_at, repository_id) \
             SELECT ?, ?, ?, ?, DATE_ADD({EPOCH}, INTERVAL ? SECOND), DATE_ADD({EPOCH}, INTERVAL ? SECOND), \
             c.repository_id FROM pull_request_review_comments c WHERE c.id = ?"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(reaction.comment.0)
            .bind(reaction.emotion.content())
            .bind(reaction.user.0)
            .bind(reaction.user_hidden)
            .bind(reaction.created_at)
            .bind(reaction.created_at)
            .bind(reaction.comment.0)
            .execute(self.pool())
            .await
            .map_err(se("pull_request_review_comment_reactions"))?;
        let created = res.rows_affected() == 1;
        let sql = format!(
            "{REACTION_SQL} WHERE pull_request_review_comment_id = ? AND user_id = ? AND content = ? LIMIT 1"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(reaction.comment.0)
            .bind(reaction.user.0)
            .bind(reaction.emotion.content())
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_request_review_comment_reactions"))?
            .ok_or_else(|| StorageError::Other("no such comment".into()))?;
        Ok((Self::reaction_from_row(&row)?, created))
    }

    async fn unreact(&self, comment: ReviewCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
        sqlx::query(
            "DELETE FROM pull_request_review_comment_reactions \
             WHERE pull_request_review_comment_id = ? AND user_id = ? AND content = ?",
        )
        .bind(comment.0)
        .bind(user.0)
        .bind(emotion.content())
        .execute(self.pool())
        .await
        .map_err(se("pull_request_review_comment_reactions"))?;
        Ok(())
    }

    async fn reaction(&self, comment: ReviewCommentId, id: ReactionId) -> Result<Option<Reaction>, StorageError> {
        let sql = format!("{REACTION_SQL} WHERE pull_request_review_comment_id = ? AND id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(comment.0)
            .bind(id.0)
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_request_review_comment_reactions"))?;
        row.as_ref().map(Self::reaction_from_row).transpose()
    }
}
