//! `RepoStore` port.
//!
//! Legacy: the `repositories` and `repository_redirects` tables
//! (packages/repositories/app/models/repository_redirect.rb) and
//! `RetiredNamespace` (repository.rb:1448-1463).

use std::future::Future;

use gitvault_core::RepoId;

use crate::model::{NetworkId, Repository};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// Unique index on `(owner_id, name)` for active rows
    /// (legacy `ActiveRecord::RecordNotUnique`, create_repository_orchestration.rb:250-255).
    NameTaken,
    NotFound,
    Unavailable(String),
}

pub trait RepoStore: Send + Sync {
    /// Active or deleted row by id.
    fn get(&self, id: RepoId) -> impl Future<Output = Result<Option<Repository>, StoreError>> + Send + '_;
    /// Active repository by owner and name. Case-insensitive, like the
    /// legacy MySQL collation.
    fn find_by_name<'a>(
        &'a self,
        owner_id: u64,
        name: &'a str,
    ) -> impl Future<Output = Result<Option<Repository>, StoreError>> + Send + 'a;
    /// Active repositories of an owner, in id order.
    fn list_by_owner(&self, owner_id: u64) -> impl Future<Output = Result<Vec<Repository>, StoreError>> + Send + '_;
    fn allocate_id(&self) -> impl Future<Output = Result<RepoId, StoreError>> + Send + '_;
    fn allocate_network(&self) -> impl Future<Output = Result<NetworkId, StoreError>> + Send + '_;
    /// Inserts a new row. `NameTaken` if an active row has the same owner and name.
    fn insert(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_;
    /// Replaces a row. `NameTaken` on a name conflict, `NotFound` if absent.
    fn update(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_;
    /// `redirect_from_previous_location` (rename_dependency.rb).
    fn add_redirect<'a>(&'a self, from_nwo: &'a str, repo: RepoId) -> impl Future<Output = Result<(), StoreError>> + Send + 'a;
    /// `delete_shadowed_redirects`: drop redirects whose source is now a real name.
    fn delete_redirects<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<(), StoreError>> + Send + 'a;
    /// Repository a previous `owner/name` redirects to (case-insensitive).
    fn resolve_redirect<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<Option<RepoId>, StoreError>> + Send + 'a;
    /// A retired `owner/name` that the owner may not reuse.
    fn is_retired<'a>(&'a self, owner_login: &'a str, name: &'a str) -> impl Future<Output = Result<bool, StoreError>> + Send + 'a;
}

/// Owner lookup (users and organizations). Owned by the accounts units; the
/// repository endpoints only need these reads.
pub trait AccountLookup: Send + Sync {
    /// Case-insensitive login lookup.
    fn by_login(&self, login: &str) -> Option<crate::model::Account>;
    fn by_id(&self, id: u64) -> Option<crate::model::Account>;
}
