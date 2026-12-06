//! The outbox consumer that keeps the issues index (issues and pull
//! requests) in step with the database (fundamental 08).
//!
//! Legacy reindexes from model callbacks (`Issue#synchronize_search_index`,
//! `PullRequest#synchronize_search_index`, which enqueue
//! `Search::IndexIssueJob` / `IndexPullRequestJob` with the record id). Here
//! writes record outbox events instead and [`IssueIndexer`] handles them:
//!
//! - `issue.event`, `comment.created`, `issue.changed`: rebuild the
//!   document of that issue (or of the pull request it backs) from the
//!   source of truth ([`IssueDocuments::issue_document`]) and replace what
//!   the index holds for it. A document that no longer exists (deleted, or
//!   not searchable) is removed.
//! - `repository.changed`: the same for every issue of the repository, and
//!   for every document the index still holds for it (a deleted repository
//!   has no issues left at the source).
//! - `ref.updated`: ignored (legacy reindexes a pull request's commit list
//!   on push; the documents here carry no commits).
//!
//! Each event reloads current state, never the event's payload, so the
//! handler is idempotent and converges whatever order or how often events
//! arrive.

use std::future::Future;

use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxPayload, OutboxRecord};

use crate::documents::{Document, Index};
use crate::memory::MemorySearchBackend;

/// Builds documents from the source of truth.
pub trait IssueDocuments {
    /// The document of the issue, or of the pull request it backs; `None`
    /// when the issue is gone or not searchable. `Err` is retryable.
    fn issue_document(&self, issue_id: u64) -> impl Future<Output = Result<Option<Document>, String>> + Send + '_;

    /// Ids of every issue (pull request backing issues included) of the
    /// repository; empty when the repository is gone.
    fn repository_issue_ids(&self, repo: RepoId) -> impl Future<Output = Result<Vec<u64>, String>> + Send + '_;
}

/// The write side of the issues index.
pub trait IssueIndexWriter {
    /// Replaces whatever the index holds for `issue_id` (an issue document,
    /// or a pull request document whose `issue_id` it is) with `doc`.
    fn put_issue(&self, issue_id: u64, doc: Option<Document>) -> Result<(), String>;

    /// The `issue_id`s of every document the index holds for the repository.
    fn indexed_issue_ids(&self, repo: RepoId) -> Result<Vec<u64>, String>;
}

fn issue_id_of(doc: &Document) -> Option<u64> {
    doc.get("issue_id").and_then(|v| v.as_u64())
}

impl IssueIndexWriter for MemorySearchBackend {
    fn put_issue(&self, issue_id: u64, doc: Option<Document>) -> Result<(), String> {
        self.replace_where(Index::Issues, |d| issue_id_of(d) == Some(issue_id), doc);
        Ok(())
    }

    fn indexed_issue_ids(&self, repo: RepoId) -> Result<Vec<u64>, String> {
        let repo = repo.get();
        Ok(self
            .documents(Index::Issues)
            .iter()
            .filter(|d| d.get("repo_id").and_then(|v| v.as_u64()) == Some(repo))
            .filter_map(issue_id_of)
            .collect())
    }
}

/// The consumer. See the module docs.
pub struct IssueIndexer<'a, S, W> {
    pub source: &'a S,
    pub index: &'a W,
}

/// Consumer name (the key of its processed-id log).
pub const CONSUMER: &str = "search_issues";

impl<S: IssueDocuments + Sync, W: IssueIndexWriter + Sync> IssueIndexer<'_, S, W> {
    /// Rebuilds one issue's document.
    pub async fn reindex_issue(&self, issue_id: u64) -> Result<(), String> {
        let doc = self.source.issue_document(issue_id).await?;
        self.index.put_issue(issue_id, doc)
    }

    /// Rebuilds every document of a repository.
    pub async fn reindex_repository(&self, repo: RepoId) -> Result<(), String> {
        let mut ids = self.source.repository_issue_ids(repo).await?;
        for id in self.index.indexed_issue_ids(repo)? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for id in ids {
            self.reindex_issue(id).await?;
        }
        Ok(())
    }

    pub async fn apply(&self, record: &OutboxRecord) -> Result<(), String> {
        let env = &record.envelope;
        match &env.payload {
            OutboxPayload::IssueEvent { issue_id, .. }
            | OutboxPayload::CommentCreated { issue_id, .. }
            | OutboxPayload::IssueChanged { issue_id, .. } => self.reindex_issue(*issue_id).await,
            OutboxPayload::RepositoryChanged => self.reindex_repository(env.repo).await,
            OutboxPayload::RefUpdated { .. } => Ok(()),
        }
    }
}

/// Plugs the consumer into the relay. Source and index failures are
/// retryable.
#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<S: IssueDocuments + Sync, W: IssueIndexWriter + Sync> OutboxHandler for IssueIndexer<'_, S, W> {
    fn name(&self) -> &'static str {
        CONSUMER
    }

    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        async move { self.apply(record).await.map_err(HandlerError::Retryable) }
    }
}
