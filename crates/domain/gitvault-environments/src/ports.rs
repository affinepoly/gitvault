//! The environment store: the `environments`, `gates`, `gate_approvers`
//! and `gate_branch_policies` tables of the `actions_environments`
//! database, read and written as one aggregate per environment.

use std::future::Future;

use gitvault_core::StorageError;

use crate::model::Environment;
use crate::Timestamp;

/// Environments of repositories, with their gates.
pub trait EnvironmentStore: Send + Sync {
    /// A repository's environments in id order (`repo.environments`).
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    ///
    /// # Returns
    /// The environments.
    ///
    /// # Errors
    /// The store failed.
    fn list(&self, repository_id: u64) -> impl Future<Output = Result<Vec<Environment>, StorageError>> + Send + '_;

    /// An environment by name (`find_by(name:)`).
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `name`: the name, matched as the column's collation does
    ///   (`utf8mb4_unicode_520_ci`: case-insensitive).
    ///
    /// # Returns
    /// The environment, if any.
    ///
    /// # Errors
    /// The store failed.
    fn find(&self, repository_id: u64, name: String)
        -> impl Future<Output = Result<Option<Environment>, StorageError>> + Send + '_;

    /// Creates an environment, or returns the one that holds the name
    /// (`Environment.create_for_repository`: `INSERT IGNORE`, then find).
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `name`: a validated name (`EnvironmentName`).
    /// - `now`: the creation time.
    ///
    /// # Returns
    /// The environment, and whether this call created it.
    ///
    /// # Errors
    /// The store failed.
    fn create(&self, repository_id: u64, name: String, now: Timestamp)
        -> impl Future<Output = Result<(Environment, bool), StorageError>> + Send + '_;

    /// Writes an environment and its gates: gates and policies missing
    /// from `environment` are deleted, those with id 0 are inserted (ids in
    /// list order), the rest updated.
    ///
    /// # Parameters:
    /// - `environment`: the whole aggregate.
    ///
    /// # Returns
    /// The environment as stored, every id assigned.
    ///
    /// # Errors
    /// `StorageError::Conflict` when the environment no longer exists, or
    /// the store failed.
    fn save(&self, environment: Environment) -> impl Future<Output = Result<Environment, StorageError>> + Send + '_;

    /// Deletes an environment with its gates, reviewers and policies.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `environment_id`: the environment.
    ///
    /// # Returns
    /// Whether a row was deleted.
    ///
    /// # Errors
    /// The store failed.
    fn delete(&self, repository_id: u64, environment_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}
