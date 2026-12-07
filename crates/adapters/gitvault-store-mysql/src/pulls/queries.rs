//! What the pull request endpoints need beyond `PullStore`: listing,
//! updating the row, timestamps, deleting a pending review, review
//! `submitted_at`, author counts, and id reservations for reviews and
//! review requests.
//!
//! # Id reservations
//!
//! The endpoints pick a review's (or review request's) id before saving
//! it. [`MysqlPullStore::reserve_review_id`] inserts a placeholder row with
//! `pull_request_id = 0` and returns its `AUTO_INCREMENT` id, so ids are
//! unique across processes. `save_review` and `save_review_request` claim
//! the placeholder. A reservation that is never saved stays as an orphan
//! row that no read returns (every read filters on a real pull request).
//!
//! # Timestamps
//!
//! [`PullTimes`] is what the REST body shows: `created_at`, `updated_at`
//! and `merged_at` are `pull_requests` columns; `closed_at` and `locked`
//! belong to the backing issue (`issues.closed_at`, `issues.locked_at`) and
//! are written by the issue store, so [`MysqlPullStore::set_times`] leaves
//! them alone.

use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::PullRequestId;
use gitvault_pulls::{PullRequest, ReviewableState};
use sqlx::Row;

use crate::pulls::legacy;
use crate::pulls::rows;
use crate::pulls::store::MysqlPullStore;
use crate::pulls::{bad_data, se};

/// The pull request's timestamps and lock state, in unix seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PullTimes {
    pub created_at: u64,
    pub updated_at: u64,
    pub closed_at: Option<u64>,
    pub merged_at: Option<u64>,
    pub locked: bool,
}

const EPOCH: &str = "'1970-01-01 00:00:00'";

/// The columns `store::pull_row` reads, for every pull request matching
/// the `WHERE` clause appended to it.
const SELECT_SQL: &str = "SELECT p.id, i.id AS issue_id, i.number, p.repository_id, p.user_id AS pr_user_id, \
    i.user_id AS issue_user_id, i.title, i.compressed_body, i.state AS issue_state, \
    p.base_repository_id, p.head_repository_id, p.base_ref, p.head_ref, p.base_sha, p.head_sha, \
    (p.merged_at IS NOT NULL) AS merged, p.merge_commit_sha, p.base_sha_on_merge, p.mergeable, \
    p.fork_collab_state, p.reviewable_state, \
    (SELECT e.actor_id FROM issue_events e WHERE e.issue_id = i.id \
       AND (e.event = 'merged' OR (e.event = 'closed' AND e.commit_id = p.merge_commit_sha)) \
       ORDER BY (e.event = 'merged') DESC, e.id DESC LIMIT 1) AS merged_by \
    FROM issues i JOIN pull_requests p ON p.id = i.pull_request_id AND p.repository_id = i.repository_id ";

impl MysqlPullStore {
    /// Every pull request of a repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Ok() and the pull requests in number order on success, Err()
    /// otherwise.
    ///
    /// # Errors
    /// On a database error or a row the model cannot hold.
    pub async fn list(&self, repo: RepoId) -> Result<Vec<PullRequest>, StorageError> {
        let sql = format!("{SELECT_SQL} WHERE i.repository_id = ? ORDER BY i.number");
        let found = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .fetch_all(self.pool())
            .await
            .map_err(se("pull_requests"))?;
        found
            .iter()
            .map(|r| Self::pull_row(r).map_err(se("pull_requests")).and_then(rows::pull_from_row))
            .collect()
    }

    /// One pull request by id.
    ///
    /// # Parameters:
    /// - `id`: the pull request.
    ///
    /// # Returns
    /// Ok() and the pull request, or None when there is none, on success;
    /// Err() otherwise.
    ///
    /// # Errors
    /// On a database error or a row the model cannot hold.
    pub async fn by_id(&self, id: PullRequestId) -> Result<Option<PullRequest>, StorageError> {
        let sql = format!("{SELECT_SQL} WHERE p.id = ? LIMIT 1");
        let found = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_requests"))?;
        found.map(|r| Self::pull_row(&r).map_err(se("pull_requests")).and_then(rows::pull_from_row)).transpose()
    }

    /// Replaces the pull request's own columns: base ref and repository,
    /// base and head shas, mergeability, the merge commit of an unmerged
    /// pull request, fork collaboration, draft state and `status` (kept
    /// once merged: a merged pull request is closed for good).
    ///
    /// # Parameters:
    /// - `pull`: the pull request, with its id.
    ///
    /// # Returns
    /// Ok() on success, Err() otherwise.
    ///
    /// # Errors
    /// `Other` when there is no such pull request.
    ///
    /// # Note
    /// Title, body and the open state are the backing issue's; the caller
    /// saves them through the issue store.
    pub async fn update(&self, pull: &PullRequest) -> Result<(), StorageError> {
        let status = if pull.issue_open { legacy::OPEN } else { legacy::CLOSED };
        let res = sqlx::query(
            "UPDATE pull_requests SET base_repository_id = ?, base_ref = ?, base_sha = ?, head_sha = ?, mergeable = ?, \
             merge_commit_sha = IF(merged_at IS NULL, ?, merge_commit_sha), fork_collab_state = ?, \
             work_in_progress = ?, reviewable_state = ?, status = IF(merged_at IS NULL, ?, status), updated_at = UTC_TIMESTAMP() WHERE id = ?",
        )
        .bind(pull.base.repo.map(RepoId::get))
        .bind(pull.base.ref_name.as_bytes())
        .bind(pull.base.sha.as_str())
        .bind(pull.head.sha.as_str())
        .bind(pull.mergeable.map(u8::from))
        .bind(pull.merge_commit_sha.as_ref().map(|o| o.as_str()))
        .bind(legacy::fork_collab_value(pull.fork_collab_allowed))
        .bind(pull.reviewable_state == ReviewableState::Draft)
        .bind(legacy::reviewable_value(pull.reviewable_state))
        .bind(status)
        .bind(pull.id.0)
        .execute(self.pool())
        .await
        .map_err(se("pull_requests"))?;
        // CLIENT_FOUND_ROWS: a matched row counts even when unchanged.
        if res.rows_affected() == 0 {
            return Err(bad_data(format!("no pull request {}", pull.id.0)));
        }
        Ok(())
    }

    /// The pull request's timestamps and lock state.
    ///
    /// # Parameters:
    /// - `id`: the pull request.
    ///
    /// # Returns
    /// Ok() and the times (all zero when there is no such pull request) on
    /// success, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn times(&self, id: PullRequestId) -> Result<PullTimes, StorageError> {
        let sql = format!(
            "SELECT TIMESTAMPDIFF(SECOND, {EPOCH}, p.created_at) AS c, TIMESTAMPDIFF(SECOND, {EPOCH}, p.updated_at) AS u, \
             TIMESTAMPDIFF(SECOND, {EPOCH}, i.closed_at) AS cl, TIMESTAMPDIFF(SECOND, {EPOCH}, p.merged_at) AS m, \
             (i.locked_at IS NOT NULL) AS l FROM pull_requests p LEFT JOIN issues i ON i.pull_request_id = p.id \
             WHERE p.id = ?"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_requests"))?;
        let Some(r) = row else { return Ok(PullTimes::default()) };
        let secs = |col: &str| -> Result<Option<u64>, sqlx::Error> {
            Ok(r.try_get::<Option<i64>, _>(col)?.map(|v| v.max(0) as u64))
        };
        let read = || -> Result<PullTimes, sqlx::Error> {
            Ok(PullTimes {
                created_at: secs("c")?.unwrap_or(0),
                updated_at: secs("u")?.unwrap_or(0),
                closed_at: secs("cl")?,
                merged_at: secs("m")?,
                locked: r.try_get::<Option<i64>, _>("l")?.unwrap_or(0) != 0,
            })
        };
        read().map_err(se("pull_requests"))
    }

    /// Writes the pull request's `created_at`, `updated_at` and
    /// `merged_at`, and `closed_at` of a closed backing issue (so a merge
    /// records one time for both).
    ///
    /// # Parameters:
    /// - `id`: the pull request.
    /// - `times`: the times; `closed_at` is written only when set and the
    ///   issue is closed; `locked` is ignored (the issue store owns it).
    ///
    /// # Returns
    /// Ok() on success, Err() otherwise.
    ///
    /// # Errors
    /// `Other` when there is no such pull request.
    pub async fn set_times(&self, id: PullRequestId, times: PullTimes) -> Result<(), StorageError> {
        let at = |col: &str| format!("{col} = DATE_ADD({EPOCH}, INTERVAL ? SECOND)");
        let sql = format!(
            "UPDATE pull_requests SET {}, {}, merged_at = IF(? IS NULL, merged_at, DATE_ADD({EPOCH}, INTERVAL ? SECOND)) \
             WHERE id = ?",
            at("created_at"),
            at("updated_at")
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(times.created_at)
            .bind(times.updated_at)
            .bind(times.merged_at)
            .bind(times.merged_at)
            .bind(id.0)
            .execute(self.pool())
            .await
            .map_err(se("pull_requests"))?;
        if res.rows_affected() == 0 {
            return Err(bad_data(format!("no pull request {}", id.0)));
        }
        if let Some(closed) = times.closed_at {
            let sql = format!(
                "UPDATE issues SET closed_at = DATE_ADD({EPOCH}, INTERVAL ? SECOND) WHERE pull_request_id = ? AND state = 'closed'"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(closed)
                .bind(id.0)
                .execute(self.pool())
                .await
                .map_err(se("issues"))?;
        }
        Ok(())
    }

    /// Deletes a review and its review request links, in one transaction.
    ///
    /// # Parameters:
    /// - `review`: the review id.
    ///
    /// # Returns
    /// Ok(true) when a review was deleted, Ok(false) when there was none,
    /// Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn delete_review(&self, review: u64) -> Result<bool, StorageError> {
        let mut tx = self.pool().begin().await.map_err(se("pull_request_reviews"))?;
        let gone = sqlx::query("DELETE FROM pull_request_reviews WHERE id = ? AND pull_request_id <> 0")
            .bind(review)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_reviews"))?
            .rows_affected();
        sqlx::query("DELETE FROM pull_request_reviews_review_requests WHERE pull_request_review_id = ?")
            .bind(review)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_reviews_review_requests"))?;
        tx.commit().await.map_err(se("pull_request_reviews"))?;
        Ok(gone == 1)
    }

    /// The pull request a review belongs to.
    ///
    /// # Parameters:
    /// - `review`: the review id.
    ///
    /// # Returns
    /// Ok() and the pull request, or None for an unknown review or a
    /// reservation, on success; Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn review_pull(&self, review: u64) -> Result<Option<PullRequestId>, StorageError> {
        let p: Option<u64> =
            sqlx::query_scalar("SELECT pull_request_id FROM pull_request_reviews WHERE id = ? AND pull_request_id <> 0")
                .bind(review)
                .fetch_optional(self.pool())
                .await
                .map_err(se("pull_request_reviews"))?;
        Ok(p.map(PullRequestId))
    }

    /// A review's `submitted_at`.
    ///
    /// # Parameters:
    /// - `review`: the review id.
    ///
    /// # Returns
    /// Ok() and the unix seconds, or None when unsubmitted or unknown, on
    /// success; Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn review_submitted_at(&self, review: u64) -> Result<Option<u64>, StorageError> {
        let sql = format!("SELECT TIMESTAMPDIFF(SECOND, {EPOCH}, submitted_at) FROM pull_request_reviews WHERE id = ?");
        let v: Option<Option<i64>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(review)
            .fetch_optional(self.pool())
            .await
            .map_err(se("pull_request_reviews"))?;
        Ok(v.flatten().map(|s| s.max(0) as u64))
    }

    /// Sets a review's `submitted_at`.
    ///
    /// # Parameters:
    /// - `review`: the review id.
    /// - `at`: unix seconds.
    ///
    /// # Returns
    /// Ok() on success, Err() otherwise.
    ///
    /// # Errors
    /// On a database error. An unknown review is not an error (nothing is
    /// written), as in memory.
    pub async fn set_review_submitted_at(&self, review: u64, at: u64) -> Result<(), StorageError> {
        let sql = format!("UPDATE pull_request_reviews SET submitted_at = DATE_ADD({EPOCH}, INTERVAL ? SECOND) WHERE id = ?");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(at)
            .bind(review)
            .execute(self.pool())
            .await
            .map_err(se("pull_request_reviews"))?;
        Ok(())
    }

    /// How many pull requests an author opened: open ones in a repository,
    /// and all of them site-wide (`CommentAuthorAssociation` inputs).
    ///
    /// # Parameters:
    /// - `author`: the user id.
    /// - `repo`: the repository for the open count.
    ///
    /// # Returns
    /// Ok() and `(open in repo, site-wide)` on success, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn author_counts(&self, author: u64, repo: RepoId) -> Result<(u64, u64), StorageError> {
        let (open, all): (Option<i64>, i64) = sqlx::query_as(
            "SELECT CAST(SUM(p.repository_id = ? AND i.state = 'open') AS SIGNED), COUNT(*) \
             FROM pull_requests p JOIN issues i ON i.pull_request_id = p.id \
             WHERE COALESCE(p.user_id, i.user_id) = ?",
        )
        .bind(repo.get())
        .bind(author)
        .fetch_one(self.pool())
        .await
        .map_err(se("pull_requests"))?;
        Ok((open.unwrap_or(0).max(0) as u64, all.max(0) as u64))
    }

    /// Reserves a review id (see the module docs).
    ///
    /// # Returns
    /// Ok() and a fresh id on success, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn reserve_review_id(&self) -> Result<u64, StorageError> {
        let res = sqlx::query(
            "INSERT INTO pull_request_reviews (pull_request_id, user_id, state, head_sha, created_at, updated_at) \
             VALUES (0, 0, 0, '', UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .execute(self.pool())
        .await
        .map_err(se("pull_request_reviews"))?;
        Ok(res.last_insert_id())
    }

    /// Reserves a review request id (see the module docs).
    ///
    /// # Returns
    /// Ok() and a fresh id on success, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn reserve_review_request_id(&self) -> Result<u64, StorageError> {
        let res = sqlx::query(
            "INSERT INTO review_requests (reviewer_id, pull_request_id, created_at, updated_at) VALUES (0, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .execute(self.pool())
        .await
        .map_err(se("review_requests"))?;
        Ok(res.last_insert_id())
    }
}
