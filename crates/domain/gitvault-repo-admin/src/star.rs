//! Repository stars.
//!
//! Legacy: `packages/stars` (`Star`, `Stars::Domain`).

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;

use crate::events::{AdminEvent, AdminEvents};

/// `Star::STARRED_REPOSITORY_LIMIT` (packages/stars/app/models/star.rb:22).
pub const STARRED_REPOSITORY_LIMIT: usize = 25_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Star {
    pub user_id: u64,
    pub repository_id: RepoId,
    /// Unix seconds.
    pub created_at: i64,
}

pub trait StarStore: Send + Sync {
    /// Stars of a repository, oldest first (`repo_stars_not_spammy_for_viewer`
    /// sorts by `created_at ASC`, stars/domain.rb:253). Spammy users are
    /// filtered by the store.
    fn for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Star>, StorageError>> + Send + '_;
    /// Stars of a user, oldest first, at most [`STARRED_REPOSITORY_LIMIT`].
    fn for_user(&self, user: u64) -> impl Future<Output = Result<Vec<Star>, StorageError>> + Send + '_;
    fn get(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<Option<Star>, StorageError>> + Send + '_;
    /// Inserts unless present. `true` when a row was added.
    fn add(&self, star: Star) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// `true` when a row was removed.
    fn remove(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// `stargazer_count`.
    fn count(&self, repo: RepoId) -> impl Future<Output = Result<u64, StorageError>> + Send + '_;
}

/// `Stars.domain.star_repository` (stars/domain.rb:405): idempotent.
pub async fn star<S: StarStore, E: AdminEvents>(store: &S, events: &E, repo: RepoId, user: u64, now: i64) -> Result<(), StorageError> {
    if store.add(Star { user_id: user, repository_id: repo, created_at: now }).await? {
        events.emit(AdminEvent::Starred { repo, user_id: user });
    }
    Ok(())
}

/// `User#unstar`: idempotent.
pub async fn unstar<S: StarStore, E: AdminEvents>(store: &S, events: &E, repo: RepoId, user: u64) -> Result<(), StorageError> {
    if store.remove(repo, user).await? {
        events.emit(AdminEvent::Unstarred { repo, user_id: user });
    }
    Ok(())
}
