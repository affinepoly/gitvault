//! `gitvault_pulls::ports::PullStore` over the legacy tables.

use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueNumber, PullRequestId};
use gitvault_pulls::model::Merged;
use gitvault_pulls::ports::{DuplicateKey, PullStore};
use gitvault_pulls::review_requests::ReviewRequest;
use gitvault_pulls::reviews::ReviewDismissed;
use gitvault_pulls::{PullRequest, Review, ReviewableState};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::pulls::legacy::{self, event};
use crate::pulls::rows::{self, PullRow, ReviewRequestRow, ReviewRow};
use crate::pulls::{bad_data, se};

#[derive(Clone)]
pub struct MysqlPullStore {
    /// `issues_pull_requests` keyspace.
    pool: MySqlPool,
}

impl MysqlPullStore {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// The `issues_pull_requests` pool, for the other modules' queries.
    pub(crate) fn pool(&self) -> &MySqlPool {
        &self.pool
    }

    /// Decodes a row selected with `GET_SQL`'s columns.
    pub(crate) fn pull_row(r: &MySqlRow) -> Result<PullRow, sqlx::Error> {
        pull_row(r)
    }
}

/// `PullRequest#find_existing` (packages/pull_requests/app/models/pull_request.rb:2661-2672).
/// Rails `where(x: nil)` is `IS NULL`, hence `<=>`.
const DUPLICATE_SQL: &str = "SELECT 1 FROM pull_requests p JOIN issues i ON i.pull_request_id = p.id \
    WHERE p.repository_id = ? AND i.repository_id = p.repository_id \
    AND p.base_ref = ? AND p.head_ref = ? \
    AND p.base_repository_id <=> ? AND p.head_repository_id <=> ? \
    AND i.state = 'open' LIMIT 1";

/// Pull request plus backing issue plus the merge actor (`merged_by`,
/// pull_request.rb:1744-1747: the last merge event's actor; a
/// `merged_indirectly` merge records `closed` with the merge sha instead, :3549-3552).
const GET_SQL: &str = "SELECT p.id, i.id AS issue_id, i.number, p.repository_id, p.user_id AS pr_user_id, \
    i.user_id AS issue_user_id, i.title, i.compressed_body, i.state AS issue_state, \
    p.base_repository_id, p.head_repository_id, p.base_ref, p.head_ref, p.base_sha, p.head_sha, \
    (p.merged_at IS NOT NULL) AS merged, p.merge_commit_sha, p.base_sha_on_merge, p.mergeable, \
    p.fork_collab_state, p.reviewable_state, \
    (SELECT e.actor_id FROM issue_events e WHERE e.issue_id = i.id \
       AND (e.event = 'merged' OR (e.event = 'closed' AND e.commit_id = p.merge_commit_sha)) \
       ORDER BY (e.event = 'merged') DESC, e.id DESC LIMIT 1) AS merged_by \
    FROM issues i JOIN pull_requests p ON p.id = i.pull_request_id \
    WHERE i.repository_id = ? AND i.number = ? AND p.repository_id = i.repository_id \
    ORDER BY i.id LIMIT 1";

fn pull_row(r: &MySqlRow) -> Result<PullRow, sqlx::Error> {
    Ok(PullRow {
        id: r.try_get("id")?,
        issue_id: r.try_get("issue_id")?,
        number: r.try_get::<Option<i32>, _>("number")?.unwrap_or(0),
        repository_id: r.try_get("repository_id")?,
        pr_user_id: r.try_get("pr_user_id")?,
        issue_user_id: r.try_get("issue_user_id")?,
        title: r.try_get("title")?,
        compressed_body: r.try_get("compressed_body")?,
        issue_state: r.try_get("issue_state")?,
        base_repository_id: r.try_get("base_repository_id")?,
        head_repository_id: r.try_get("head_repository_id")?,
        base_ref: r.try_get("base_ref")?,
        head_ref: r.try_get("head_ref")?,
        base_sha: r.try_get("base_sha")?,
        head_sha: r.try_get("head_sha")?,
        merged: r.try_get::<i64, _>("merged")? != 0,
        merge_commit_sha: r.try_get("merge_commit_sha")?,
        base_sha_on_merge: r.try_get("base_sha_on_merge")?,
        mergeable: r.try_get("mergeable")?,
        fork_collab_state: r.try_get("fork_collab_state")?,
        reviewable_state: r.try_get("reviewable_state")?,
        merged_by: r.try_get("merged_by")?,
    })
}

fn review_row(r: &MySqlRow) -> Result<ReviewRow, sqlx::Error> {
    Ok(ReviewRow {
        id: r.try_get("id")?,
        pull_request_id: r.try_get("pull_request_id")?,
        user_id: r.try_get("user_id")?,
        state: r.try_get("state")?,
        head_sha: r.try_get("head_sha")?,
        body: r.try_get("body")?,
        merge_base_sha: r.try_get("merge_base_sha")?,
        comment_count: r.try_get("comment_count")?,
    })
}

fn request_row(r: &MySqlRow) -> Result<ReviewRequestRow, sqlx::Error> {
    Ok(ReviewRequestRow {
        id: r.try_get("id")?,
        pull_request_id: r.try_get("pull_request_id")?,
        reviewer_id: r.try_get("reviewer_id")?,
        reviewer_type: r.try_get("reviewer_type")?,
        dismissed: r.try_get::<i64, _>("dismissed")? != 0,
        dismissed_via_assignment: r.try_get::<i8, _>("dismissed_via_assignment")? != 0,
    })
}

fn opt_merged(pull: &PullRequest) -> (Option<&str>, Option<&str>) {
    match &pull.merged {
        Some(m) => (Some(m.merge_commit_sha.as_str()), Some(m.base_sha.as_str())),
        None => (pull.merge_commit_sha.as_ref().map(|o| o.as_str()), None),
    }
}

impl PullStore for MysqlPullStore {
    async fn open_duplicate_exists(&self, key: &DuplicateKey) -> Result<bool, StorageError> {
        let row = sqlx::query(DUPLICATE_SQL)
            .bind(key.repo.get())
            .bind(key.base_ref.as_bytes())
            .bind(key.head_ref.as_bytes())
            .bind(key.base_repo.map(RepoId::get))
            .bind(key.head_repo.map(RepoId::get))
            .fetch_optional(&self.pool)
            .await
            .map_err(se("pull_requests"))?;
        Ok(row.is_some())
    }

    /// One transaction: inserts the `pull_requests` row and links the backing
    /// issue (`issues.pull_request_id`), which must belong to the same
    /// repository and not back another pull request (else `Conflict`).
    async fn insert(&self, pull: &PullRequest) -> Result<PullRequestId, StorageError> {
        let (merge_sha, base_on_merge) = opt_merged(pull);
        let status = if pull.issue_open { legacy::OPEN } else { legacy::CLOSED };
        let mut tx = self.pool.begin().await.map_err(se("pull_requests"))?;
        let res = sqlx::query(
            "INSERT INTO pull_requests (repository_id, user_id, base_repository_id, head_repository_id, \
             base_ref, head_ref, base_sha, head_sha, mergeable, merge_commit_sha, base_sha_on_merge, merged_at, \
             fork_collab_state, work_in_progress, reviewable_state, status, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, IF(?, NOW(), NULL), ?, ?, ?, ?, NOW(), NOW())",
        )
        .bind(pull.repo.get())
        .bind(pull.author.0)
        .bind(pull.base.repo.map(RepoId::get))
        .bind(pull.head.repo.map(RepoId::get))
        .bind(pull.base.ref_name.as_bytes())
        .bind(pull.head.ref_name.as_bytes())
        .bind(pull.base.sha.as_str())
        .bind(pull.head.sha.as_str())
        .bind(pull.mergeable.map(u8::from))
        .bind(merge_sha)
        .bind(base_on_merge)
        .bind(pull.merged.is_some())
        .bind(legacy::fork_collab_value(pull.fork_collab_allowed))
        .bind(pull.reviewable_state == ReviewableState::Draft)
        .bind(legacy::reviewable_value(pull.reviewable_state))
        .bind(status)
        .execute(&mut *tx)
        .await
        .map_err(se("pull_requests"))?;
        let id = res.last_insert_id();
        let linked = sqlx::query(
            "UPDATE issues SET pull_request_id = ?, updated_at = NOW() \
             WHERE id = ? AND repository_id = ? AND number = ? AND pull_request_id IS NULL",
        )
        .bind(id)
        .bind(pull.issue_id.0)
        .bind(pull.repo.get())
        .bind(pull.number.0)
        .execute(&mut *tx)
        .await
        .map_err(se("issues"))?;
        if linked.rows_affected() != 1 {
            return Err(StorageError::Conflict { table: "issues" });
        }
        tx.commit().await.map_err(se("pull_requests"))?;
        Ok(PullRequestId(id))
    }

    async fn get(&self, repo: RepoId, number: IssueNumber) -> Result<Option<PullRequest>, StorageError> {
        let Ok(n) = i32::try_from(number.0) else { return Ok(None) };
        let row = sqlx::query(GET_SQL)
            .bind(repo.get())
            .bind(n)
            .fetch_optional(&self.pool)
            .await
            .map_err(se("pull_requests"))?;
        row.map(|r| pull_row(&r).map_err(se("pull_requests")).and_then(rows::pull_from_row)).transpose()
    }

    /// One transaction (`PullRequest#mark_as_merged`, pull_request.rb:3539-3568):
    /// a guarded `UPDATE ... WHERE merged_at IS NULL` (so two concurrent merges
    /// cannot both win) sets `merged_at`, `merge_commit_sha`,
    /// `base_sha_on_merge`, clears `mergeable` and closes `status`; then the
    /// `merged` issue event with the actor and sha is inserted (a duplicate
    /// event is ignored, as legacy rescues `RecordNotUnique`). Already merged
    /// is `Conflict`; a missing pull request is `Other`. Closing the issue is
    /// `IssueBacking::close_for_merge`.
    async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(se("pull_requests"))?;
        let res = sqlx::query(
            "UPDATE pull_requests SET merged_at = NOW(), merge_commit_sha = ?, base_sha_on_merge = ?, \
             mergeable = NULL, status = ?, updated_at = NOW() WHERE id = ? AND merged_at IS NULL",
        )
        .bind(merged.merge_commit_sha.as_str())
        .bind(merged.base_sha.as_str())
        .bind(legacy::CLOSED)
        .bind(pull.0)
        .execute(&mut *tx)
        .await
        .map_err(se("pull_requests"))?;
        if res.rows_affected() == 0 {
            let exists = sqlx::query("SELECT 1 FROM pull_requests WHERE id = ?")
                .bind(pull.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("pull_requests"))?;
            return Err(match exists {
                Some(_) => StorageError::Conflict { table: "pull_requests" },
                None => bad_data(format!("no pull request {}", pull.0)),
            });
        }
        sqlx::query(
            "INSERT INTO issue_events (issue_id, actor_id, repository_id, event, commit_id, created_at) \
             SELECT i.id, ?, i.repository_id, ?, ?, NOW() FROM issues i WHERE i.pull_request_id = ? \
             ON DUPLICATE KEY UPDATE issue_events.id = issue_events.id",
        )
        .bind(merged.by.0)
        .bind(event::MERGED)
        .bind(merged.merge_commit_sha.as_str())
        .bind(pull.0)
        .execute(&mut *tx)
        .await
        .map_err(se("issue_events"))?;
        tx.commit().await.map_err(se("pull_requests"))
    }

    async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
        let rows = sqlx::query(
            "SELECT r.id, r.pull_request_id, r.user_id, r.state, r.head_sha, r.body, r.merge_base_sha, \
             (SELECT COUNT(*) FROM pull_request_review_comments c WHERE c.pull_request_review_id = r.id) \
             AS comment_count FROM pull_request_reviews r WHERE r.pull_request_id = ? ORDER BY r.id",
        )
        .bind(pull.0)
        .fetch_all(&self.pool)
        .await
        .map_err(se("pull_request_reviews"))?;
        rows.iter()
            .map(|r| review_row(r).map_err(se("pull_request_reviews")).and_then(rows::review_from_row))
            .collect()
    }

    /// Upsert by the caller's id. `repository_id` is copied from the pull
    /// request; `submitted_at` is set the first time the state leaves
    /// `pending`. `comment_count` is derived, never written. An id that
    /// already belongs to another pull request is a `Conflict`.
    async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
        let state = i32::from(review.state.db_value());
        // Claim a reservation (`queries::reserve_review_id`).
        sqlx::query(
            "UPDATE pull_request_reviews r JOIN pull_requests p ON p.id = ? \
             SET r.pull_request_id = p.id, r.repository_id = p.repository_id, r.user_id = ?, r.created_at = UTC_TIMESTAMP() \
             WHERE r.id = ? AND r.pull_request_id = 0",
        )
        .bind(review.pull.0)
        .bind(review.user.0)
        .bind(review.id.0)
        .execute(&self.pool)
        .await
        .map_err(se("pull_request_reviews"))?;
        sqlx::query(
            "INSERT INTO pull_request_reviews (id, pull_request_id, user_id, state, head_sha, body, \
             merge_base_sha, repository_id, created_at, updated_at, submitted_at) \
             SELECT ?, p.id, ?, ?, ?, ?, ?, p.repository_id, NOW(), NOW(), IF(? <> 0, NOW(), NULL) \
             FROM pull_requests p WHERE p.id = ? \
             ON DUPLICATE KEY UPDATE \
               pull_request_reviews.state = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), VALUES(state), pull_request_reviews.state), \
               pull_request_reviews.head_sha = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), VALUES(head_sha), pull_request_reviews.head_sha), \
               pull_request_reviews.body = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), VALUES(body), pull_request_reviews.body), \
               pull_request_reviews.merge_base_sha = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), VALUES(merge_base_sha), pull_request_reviews.merge_base_sha), \
               pull_request_reviews.submitted_at = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), COALESCE(pull_request_reviews.submitted_at, VALUES(submitted_at)), pull_request_reviews.submitted_at), \
               pull_request_reviews.updated_at = IF(pull_request_reviews.pull_request_id = VALUES(pull_request_id), NOW(), pull_request_reviews.updated_at)",
        )
        .bind(review.id.0)
        .bind(review.user.0)
        .bind(state)
        .bind(review.head_sha.as_str())
        .bind(review.body.as_deref().map(str::as_bytes))
        .bind(review.merge_base_sha.as_ref().map(|o| o.as_str()))
        .bind(state)
        .bind(review.pull.0)
        .execute(&self.pool)
        .await
        .map_err(se("pull_request_reviews"))?;
        // The affected-row count cannot tell the outcomes apart: sqlx sets
        // CLIENT_FOUND_ROWS, so a duplicate that the IFs leave unchanged
        // (an id owned by another pull request) still counts 1. Read the
        // owner back: this pull request (inserted or updated), another one
        // (Conflict), or none (the pull request does not exist).
        let owner: Option<u64> = sqlx::query_scalar("SELECT pull_request_id FROM pull_request_reviews WHERE id = ?")
            .bind(review.id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(se("pull_request_reviews"))?;
        match owner {
            Some(p) if p == review.pull.0 => Ok(()),
            Some(_) => Err(StorageError::Conflict { table: "pull_request_reviews" }),
            None => Err(bad_data(format!("no pull request {}", review.pull.0))),
        }
    }

    /// One transaction: the `review_dismissed` event on the backing issue,
    /// then its `issue_event_details` row (pull_request_review.rb:1558-1565).
    async fn record_dismissal(&self, ev: &ReviewDismissed) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await.map_err(se("issue_events"))?;
        let res = sqlx::query(
            "INSERT INTO issue_events (issue_id, actor_id, repository_id, event, created_at) \
             SELECT i.id, ?, i.repository_id, ?, NOW() FROM pull_request_reviews r \
             JOIN issues i ON i.pull_request_id = r.pull_request_id WHERE r.id = ?",
        )
        .bind(ev.actor.0)
        .bind(event::REVIEW_DISMISSED)
        .bind(ev.review.0)
        .execute(&mut *tx)
        .await
        .map_err(se("issue_events"))?;
        if res.rows_affected() != 1 {
            return Err(bad_data(format!("no backing issue for review {}", ev.review.0)));
        }
        let event_id = res.last_insert_id();
        sqlx::query(
            "INSERT INTO issue_event_details (issue_event_id, pull_request_review_id, pull_request_review_state_was, \
             after_commit_oid, message, repository_id, created_at, updated_at) \
             SELECT e.id, ?, ?, ?, ?, e.repository_id, NOW(), NOW() FROM issue_events e WHERE e.id = ?",
        )
        .bind(ev.review.0)
        .bind(i32::from(ev.state_was.db_value()))
        .bind(ev.after_commit_oid.as_ref().map(|o| o.as_str()))
        .bind(ev.message.as_deref().map(str::as_bytes))
        .bind(event_id)
        .execute(&mut *tx)
        .await
        .map_err(se("issue_event_details"))?;
        tx.commit().await.map_err(se("issue_events"))
    }

    async fn review_requests(&self, pull: PullRequestId) -> Result<Vec<ReviewRequest>, StorageError> {
        let reqs = sqlx::query(
            "SELECT id, pull_request_id, reviewer_id, reviewer_type, (dismissed_at IS NOT NULL) AS dismissed, \
             dismissed_via_assignment FROM review_requests WHERE pull_request_id = ? ORDER BY id",
        )
        .bind(pull.0)
        .fetch_all(&self.pool)
        .await
        .map_err(se("review_requests"))?;
        let links: Vec<(u64, u64)> = sqlx::query_as(
            "SELECT l.review_request_id, l.pull_request_review_id FROM pull_request_reviews_review_requests l \
             JOIN review_requests rr ON rr.id = l.review_request_id WHERE rr.pull_request_id = ?",
        )
        .bind(pull.0)
        .fetch_all(&self.pool)
        .await
        .map_err(se("pull_request_reviews_review_requests"))?;
        reqs.iter()
            .map(|r| {
                request_row(r)
                    .map_err(se("review_requests"))
                    .and_then(|row| rows::review_request_from_row(row, &links))
            })
            .collect()
    }

    /// One transaction: the `review_requests` row is locked (or created) and
    /// upserted by the caller's id, `dismissed_at` set on first dismissal and
    /// cleared when undismissed; then the `pull_request_reviews_review_requests`
    /// links are replaced with `fulfilled_by`.
    async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
        let (kind, reviewer_id) = rows::reviewer_columns(request.reviewer);
        let mut tx = self.pool.begin().await.map_err(se("review_requests"))?;
        // Claim a reservation (`queries::reserve_review_request_id`).
        sqlx::query(
            "UPDATE review_requests rr JOIN pull_requests p ON p.id = ? \
             SET rr.pull_request_id = p.id, rr.repository_id = p.repository_id, rr.created_at = UTC_TIMESTAMP() \
             WHERE rr.id = ? AND rr.pull_request_id = 0",
        )
        .bind(request.pull.0)
        .bind(request.id.0)
        .execute(&mut *tx)
        .await
        .map_err(se("review_requests"))?;
        let owner: Option<u64> =
            sqlx::query_scalar("SELECT pull_request_id FROM review_requests WHERE id = ? FOR UPDATE")
                .bind(request.id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("review_requests"))?;
        match owner {
            Some(p) if p != request.pull.0 => return Err(StorageError::Conflict { table: "review_requests" }),
            Some(_) => {
                sqlx::query(
                    "UPDATE review_requests SET reviewer_id = ?, reviewer_type = ?, \
                     dismissed_at = IF(?, COALESCE(dismissed_at, NOW()), NULL), dismissed_via_assignment = ?, \
                     updated_at = NOW() WHERE id = ?",
                )
                .bind(reviewer_id)
                .bind(kind)
                .bind(request.dismissed)
                .bind(request.dismissed_via_assignment)
                .bind(request.id.0)
                .execute(&mut *tx)
                .await
                .map_err(se("review_requests"))?;
            }
            None => {
                let res = sqlx::query(
                    "INSERT INTO review_requests (id, reviewer_id, pull_request_id, reviewer_type, dismissed_at, \
                     dismissed_via_assignment, repository_id, created_at, updated_at) \
                     SELECT ?, ?, p.id, ?, IF(?, NOW(), NULL), ?, p.repository_id, NOW(), NOW() \
                     FROM pull_requests p WHERE p.id = ?",
                )
                .bind(request.id.0)
                .bind(reviewer_id)
                .bind(kind)
                .bind(request.dismissed)
                .bind(request.dismissed_via_assignment)
                .bind(request.pull.0)
                .execute(&mut *tx)
                .await
                .map_err(se("review_requests"))?;
                if res.rows_affected() != 1 {
                    return Err(bad_data(format!("no pull request {}", request.pull.0)));
                }
            }
        }
        sqlx::query("DELETE FROM pull_request_reviews_review_requests WHERE review_request_id = ?")
            .bind(request.id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_reviews_review_requests"))?;
        for review in &request.fulfilled_by {
            sqlx::query(
                "INSERT INTO pull_request_reviews_review_requests (pull_request_review_id, review_request_id, \
                 repository_id) SELECT ?, rr.id, rr.repository_id FROM review_requests rr WHERE rr.id = ?",
            )
            .bind(review.0)
            .bind(request.id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("pull_request_reviews_review_requests"))?;
        }
        tx.commit().await.map_err(se("review_requests"))
    }
}
