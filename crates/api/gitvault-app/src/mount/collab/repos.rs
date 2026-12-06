//! The repository store as the repository endpoints write it
//! (`ReposBackend::repos` for [`Full`](crate::Full)): core's store, plus a
//! `repository.changed` outbox event when an update changes what copies of
//! the repository's facts depend on (visibility, archived, issues enabled,
//! name, owner, deletion). The search index copies `public` and `archived`
//! into every issue and pull request document.

use std::sync::Arc;

use gitvault_core::ids::RepoId;
use gitvault_core::outbox::OutboxPayload;
use gitvault_repos::model::{NetworkId, Repository};
use gitvault_repos::store::{RepoStore, StoreError};
use gitvault_repos::MemRepoStore;

use super::outbox::Outbox;

pub struct OutboxRepos {
    pub inner: Arc<MemRepoStore>,
    pub outbox: Arc<Outbox>,
}

/// The facts a `repository.changed` event is recorded for.
fn facts(r: &Repository) -> impl PartialEq + '_ {
    (r.visibility, r.archived, r.has_issues, r.active, r.owner_id, r.name.as_str())
}

impl RepoStore for OutboxRepos {
    async fn get(&self, id: RepoId) -> Result<Option<Repository>, StoreError> {
        self.inner.get(id).await
    }
    async fn find_by_name<'a>(&'a self, owner_id: u64, name: &'a str) -> Result<Option<Repository>, StoreError> {
        self.inner.find_by_name(owner_id, name).await
    }
    async fn list_by_owner(&self, owner_id: u64) -> Result<Vec<Repository>, StoreError> {
        self.inner.list_by_owner(owner_id).await
    }
    async fn allocate_id(&self) -> Result<RepoId, StoreError> {
        self.inner.allocate_id().await
    }
    async fn allocate_network(&self) -> Result<NetworkId, StoreError> {
        self.inner.allocate_network().await
    }
    async fn insert(&self, repo: Repository) -> Result<(), StoreError> {
        self.inner.insert(repo).await
    }
    async fn update(&self, repo: Repository) -> Result<(), StoreError> {
        let before = self.inner.get(repo.id).await?;
        let changed = before.as_ref().is_none_or(|b| facts(b) != facts(&repo));
        let id = repo.id;
        self.inner.update(repo).await?;
        if changed {
            self.outbox.emit(id, None, OutboxPayload::RepositoryChanged);
        }
        Ok(())
    }
    async fn add_redirect<'a>(&'a self, from_nwo: &'a str, repo: RepoId) -> Result<(), StoreError> {
        self.inner.add_redirect(from_nwo, repo).await
    }
    async fn delete_redirects<'a>(&'a self, nwo: &'a str) -> Result<(), StoreError> {
        self.inner.delete_redirects(nwo).await
    }
    async fn resolve_redirect<'a>(&'a self, nwo: &'a str) -> Result<Option<RepoId>, StoreError> {
        self.inner.resolve_redirect(nwo).await
    }
    async fn is_retired<'a>(&'a self, owner_login: &'a str, name: &'a str) -> Result<bool, StoreError> {
        self.inner.is_retired(owner_login, name).await
    }
}
