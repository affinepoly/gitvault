//! Ports. Async, in the style of `gitvault_orgs::store`.

use std::future::Future;

use gitvault_core::{RepoId, StorageError};

use crate::installation::{Installation, InstallationId};
use crate::integration::{Account, Integration, IntegrationId};
use crate::token::InstallationToken;
use crate::version::IntegrationVersion;

pub trait AppStore: Send + Sync {
    fn get_integration(
        &self,
        id: IntegrationId,
    ) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + '_;

    /// Case-insensitive lookup by client id (`key`).
    fn find_integration_by_client_id<'a>(
        &'a self,
        client_id: &'a str,
    ) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + 'a;

    /// The app's RS256 public keys, PEM encoded (`integration.public_keys`).
    fn public_keys(
        &self,
        id: IntegrationId,
    ) -> impl Future<Output = Result<Vec<String>, StorageError>> + Send + '_;

    fn get_version(
        &self,
        id: IntegrationId,
        number: u32,
    ) -> impl Future<Output = Result<Option<IntegrationVersion>, StorageError>> + Send + '_;

    fn get_installation(
        &self,
        id: InstallationId,
    ) -> impl Future<Output = Result<Option<Installation>, StorageError>> + Send + '_;

    /// Inserts or replaces. `Conflict` if another installation of the same
    /// app already has this target.
    fn save_installation<'a>(
        &'a self,
        installation: &'a Installation,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    pub id: RepoId,
    pub owner: Account,
    pub name: String,
    pub public: bool,
}

pub trait RepositoryDirectory: Send + Sync {
    fn get_repo(
        &self,
        id: RepoId,
    ) -> impl Future<Output = Result<Option<RepoInfo>, StorageError>> + Send + '_;

    /// Repositories of `owner` whose name matches one of `names`,
    /// case-insensitively.
    fn find_by_names<'a>(
        &'a self,
        owner: Account,
        names: &'a [String],
    ) -> impl Future<Output = Result<Vec<RepoInfo>, StorageError>> + Send + 'a;
}

pub trait TokenStore: Send + Sync {
    fn insert<'a>(
        &'a self,
        token: &'a InstallationToken,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn find_by_hash<'a>(
        &'a self,
        hashed_value: &'a str,
    ) -> impl Future<Output = Result<Option<InstallationToken>, StorageError>> + Send + 'a;
}
