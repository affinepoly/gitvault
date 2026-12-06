//! `gitvault_pulls::ports::IssueBacking` over `issues` and `issue_events`.

use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueId, IssueNumber, UserId};
use gitvault_pulls::ports::{BackingIssue, IssueBacking};
use sqlx::{MySqlPool, Row};

use crate::pulls::legacy::{self, event};
use crate::pulls::rows::compress_body;
use crate::pulls::{bad_data, se};

#[derive(Clone)]
pub struct MysqlIssueBacking {
    /// `issues_pull_requests` keyspace.
    issues: MySqlPool,
    /// `repositories` keyspace (`repository_sequences`).
    repositories: MySqlPool,
}

impl MysqlIssueBacking {
    /// Pass the same pool twice when both keyspaces share a database.
    pub fn new(issues: MySqlPool, repositories: MySqlPool) -> Self {
        Self { issues, repositories }
    }
}

impl IssueBacking for MysqlIssueBacking {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, StorageError> {
        crate::pulls::sequence::next_number(&self.repositories, repo).await
    }

    /// One transaction: an existing row with the same `(repository_id, number)`
    /// is looked up `FOR UPDATE` (there is no unique key on it, only
    /// `index_issues_on_repository_id_and_number`, which takes the next-key
    /// lock) and is a `Conflict`; otherwise the open issue is inserted.
    async fn create_backing_issue(&self, issue: &BackingIssue) -> Result<IssueId, StorageError> {
        let number = i32::try_from(issue.number.0).map_err(|_| bad_data("issue number exceeds issues.number"))?;
        let body = compress_body(issue.body.as_deref())?;
        let mut tx = self.issues.begin().await.map_err(se("issues"))?;
        let existing = sqlx::query("SELECT id FROM issues WHERE repository_id = ? AND number = ? FOR UPDATE")
            .bind(issue.repo.get())
            .bind(number)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("issues"))?;
        if existing.is_some() {
            return Err(StorageError::Conflict { table: "issues" });
        }
        let res = sqlx::query(
            "INSERT INTO issues (repository_id, user_id, number, title, state, compressed_body, \
             issue_comments_count, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, 0, NOW(), NOW())",
        )
        .bind(issue.repo.get())
        .bind(issue.author.0)
        .bind(number)
        .bind(issue.title.as_bytes())
        .bind(legacy::OPEN)
        .bind(body)
        .execute(&mut *tx)
        .await
        .map_err(se("issues"))?;
        tx.commit().await.map_err(se("issues"))?;
        Ok(IssueId(res.last_insert_id()))
    }

    /// One transaction, the issue row locked `FOR UPDATE`: closes the issue,
    /// syncs `pull_requests.status` (`Issue#sync_pull_request_status`,
    /// packages/issues/app/models/issue.rb:589-595) and records the `closed`
    /// event with `actor` (`mark_as_merged` -> `close(actor)`,
    /// pull_request.rb:3567). Already closed is a no-op.
    async fn close_for_merge(&self, issue: IssueId, actor: UserId) -> Result<(), StorageError> {
        let mut tx = self.issues.begin().await.map_err(se("issues"))?;
        let row = sqlx::query("SELECT state, repository_id, pull_request_id FROM issues WHERE id = ? FOR UPDATE")
            .bind(issue.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("issues"))?
            .ok_or_else(|| bad_data(format!("no issue {}", issue.0)))?;
        let state: Option<String> = row.try_get("state").map_err(se("issues"))?;
        if !legacy::issue_open(state.as_deref())? {
            return Ok(());
        }
        let repo: u64 = row.try_get("repository_id").map_err(se("issues"))?;
        let pull: Option<u64> = row.try_get("pull_request_id").map_err(se("issues"))?;
        sqlx::query("UPDATE issues SET state = ?, closed_at = NOW(), updated_at = NOW() WHERE id = ?")
            .bind(legacy::CLOSED)
            .bind(issue.0)
            .execute(&mut *tx)
            .await
            .map_err(se("issues"))?;
        if let Some(pull) = pull {
            sqlx::query("UPDATE pull_requests SET status = ?, updated_at = NOW() WHERE id = ?")
                .bind(legacy::CLOSED)
                .bind(pull)
                .execute(&mut *tx)
                .await
                .map_err(se("pull_requests"))?;
        }
        sqlx::query(
            "INSERT INTO issue_events (issue_id, actor_id, repository_id, event, created_at) VALUES (?, ?, ?, ?, NOW())",
        )
        .bind(issue.0)
        .bind(actor.0)
        .bind(repo)
        .bind(event::CLOSED)
        .execute(&mut *tx)
        .await
        .map_err(se("issue_events"))?;
        tx.commit().await.map_err(se("issues"))
    }
}
