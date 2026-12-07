//! Ports: the Rails-side store for run facts, and the external services legacy
//! calls over Twirp. Adapters implement these; tests use `memory`.

use std::future::Future;

use gitvault_core::StorageError;

use crate::config::{OrgActionsConfig, RepoActionsConfig};
use crate::run::{RerunPlan, WorkflowRun};
use crate::runners::{Runner, RunnerGroup, RunnerOwner};
use crate::storage::CacheEntry;
use crate::secrets::{PublicKey, SecretOwner, Visibility};
use crate::Timestamp;

/// A failed call to an external service, as legacy's `TwirpResponse` exposes
/// it: an HTTP-ish status and an optional message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub status: u16,
    pub message: Option<String>,
}

/// Rails-owned run rows (workflow run, check suite, executions, job runs).
pub trait RunStore {
    fn load_run(&self, repository_id: u64, run_id: u64)
        -> impl Future<Output = Result<Option<WorkflowRun>, StorageError>> + Send + '_;

    /// Records a cancellation the run service accepted (`update(cancelled_at:)`, check_suite.rb:1005-1007).
    fn mark_cancel_requested(&self, repository_id: u64, run_id: u64, at: Timestamp)
        -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Completes a stuck rerun locally (`complete_abandoned_rerun!`, check_suite.rb:1026-1052).
    /// Must re-check `processing_retry?` on fresh state; returns whether it completed.
    fn complete_stuck_rerun(&self, repository_id: u64, run_id: u64, now: Timestamp)
        -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Resets the suite for a new attempt (`CheckSuite#reset`, check_suite.rb:432).
    fn reset_for_rerun(&self, repository_id: u64, run_id: u64, plan: &RerunPlan)
        -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// The run service / Launch: owns plans, queueing, and execution.
pub trait RunService {
    /// `cancel_via_run_service` / `cancel_via_launch` (check_suite.rb:997-1062).
    fn cancel(&self, run: &WorkflowRun, force: bool) -> impl Future<Output = Result<(), Upstream>> + Send + '_;

    /// The `check_suite.rerequest` event Launch listens to (check_suite.rb:430).
    fn request_rerun(&self, run: &WorkflowRun, plan: &RerunPlan) -> impl Future<Output = Result<(), Upstream>> + Send + '_;
}

/// The self-hosted runner service (Launch self-hosted runners / Runner Admin).
pub trait RunnerService {
    fn list_runners(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<Runner>, Upstream>> + Send + '_;
    fn get_runner(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<Option<Runner>, Upstream>> + Send + '_;
    /// `bulk_update_labels` / `update_labels` (runner.rb:387-439). Returns the runner's new labels.
    fn update_labels(&self, owner: RunnerOwner, runner_id: u64, add: Vec<String>, remove_ids: Vec<u64>)
        -> impl Future<Output = Result<Runner, Upstream>> + Send + '_;
    fn delete_runner(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<(), Upstream>> + Send + '_;
    fn list_groups(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerGroup>, Upstream>> + Send + '_;

    /// One runner group of an owner (`get_runner_group`), inherited groups
    /// included.
    ///
    /// # Parameters:
    /// - `owner`: the organization (or enterprise).
    /// - `id`: the group id.
    ///
    /// # Returns
    /// The group, or `None`.
    ///
    /// # Errors
    /// The service's failure.
    fn get_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<Option<RunnerGroup>, Upstream>> + Send + '_;

    /// Creates a group (`add_runner_group`); the service assigns the id
    /// (`group.id` is ignored).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    /// - `group`: the new group.
    ///
    /// # Returns
    /// The stored group.
    ///
    /// # Errors
    /// The service's failure (409 for a name in use).
    fn create_group(&self, owner: RunnerOwner, group: RunnerGroup) -> impl Future<Output = Result<RunnerGroup, Upstream>> + Send + '_;

    /// Replaces a group's settings (`update_runner_group`,
    /// `set_runner_group_permissions`).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    /// - `group`: the group with its new values.
    ///
    /// # Returns
    /// The stored group, or `None` when the owner has no such group.
    ///
    /// # Errors
    /// The service's failure.
    fn update_group(&self, owner: RunnerOwner, group: RunnerGroup) -> impl Future<Output = Result<Option<RunnerGroup>, Upstream>> + Send + '_;

    /// Deletes a group (`delete_runner_group`).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    /// - `id`: the group id.
    ///
    /// # Returns
    /// Whether a group was deleted.
    ///
    /// # Errors
    /// The service's failure.
    fn delete_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_;

    /// Moves a runner into a group (`add_runners_to_group`;
    /// `remove_runner_from_group` moves it back to the default group).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    /// - `runner_id`: the runner.
    /// - `group_id`: the group it joins.
    ///
    /// # Returns
    /// Whether the owner has that runner.
    ///
    /// # Errors
    /// The service's failure.
    fn move_runner(&self, owner: RunnerOwner, runner_id: u64, group_id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_;
}

/// The Rails-owned Actions configuration of organizations and repositories
/// (configuration entries and allowlist rows; see [`crate::config`]).
pub trait ActionsConfigStore: Send + Sync {
    /// An organization's values.
    ///
    /// # Parameters:
    /// - `org`: the organization id.
    ///
    /// # Returns
    /// The stored values; defaults when none were stored.
    ///
    /// # Errors
    /// The store's failure.
    fn org_config(&self, org: u64) -> impl Future<Output = Result<OrgActionsConfig, StorageError>> + Send + '_;

    /// Replaces an organization's values.
    ///
    /// # Parameters:
    /// - `org`: the organization id.
    /// - `config`: the new values.
    ///
    /// # Errors
    /// The store's failure.
    fn save_org_config(&self, org: u64, config: OrgActionsConfig) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// A repository's values.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    ///
    /// # Returns
    /// The stored values; defaults when none were stored.
    ///
    /// # Errors
    /// The store's failure.
    fn repo_config(&self, repo: u64) -> impl Future<Output = Result<RepoActionsConfig, StorageError>> + Send + '_;

    /// Replaces a repository's values.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `config`: the new values.
    ///
    /// # Errors
    /// The store's failure.
    fn save_repo_config(&self, repo: u64, config: RepoActionsConfig) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// The cache service (`ActionsResults::Twirp.cache_client`): cache entries
/// per repository.
pub trait CacheStore: Send + Sync {
    /// Every cache entry of a repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    ///
    /// # Returns
    /// The entries, in no particular order.
    ///
    /// # Errors
    /// The service's failure.
    fn caches(&self, repo: u64) -> impl Future<Output = Result<Vec<CacheEntry>, Upstream>> + Send + '_;

    /// `delete_cache_by_id`.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `id`: the cache id.
    ///
    /// # Returns
    /// Whether an entry was deleted.
    ///
    /// # Errors
    /// The service's failure.
    fn delete_cache(&self, repo: u64, id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_;

    /// `delete_caches_by_key`: every entry with exactly this key (and ref,
    /// when given).
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `key`: the cache key.
    /// - `scope`: the ref, if any.
    ///
    /// # Returns
    /// The deleted entries.
    ///
    /// # Errors
    /// The service's failure.
    fn delete_caches(&self, repo: u64, key: String, scope: Option<String>) -> impl Future<Output = Result<Vec<CacheEntry>, Upstream>> + Send + '_;
}

/// The compute side of hosted runners (larger runners, images). Legacy talks
/// to it only for configuration; jobs never pass through Rails.
pub trait ComputeService {
    /// Machine sizes available to an owner (`Actions::MachineSpec`).
    fn machine_specs(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<String>, Upstream>> + Send + '_;
}

/// `SignedAuthToken.generate(user:, scope:, expires:)` (signed_auth_token.rb:60-126).
pub trait TokenSigner {
    fn sign(&self, user_id: u64, scope: &str, expires_at: Timestamp) -> impl Future<Output = Result<String, Upstream>> + Send + '_;
}

/// Key material for sealing secrets (`DietEarthsmoke::Key#current_key`, crypto_key_helper.rb:7-23).
pub trait SecretKeys {
    /// The current key for a scope: its numeric id and the public key.
    fn current_key(&self, owner: SecretOwner) -> impl Future<Output = Result<(u64, PublicKey), Upstream>> + Send + '_;
}

/// What a credential is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CredentialKind {
    Secret,
    Variable,
}

/// A stored credential's metadata (values are never read back for secrets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credential {
    pub name: String,
    pub visibility: Visibility,
    /// Variables only; secrets keep `None`.
    pub value: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Whether `store` created or replaced (`StoreResponse.updated`, actions_secrets.rb:189-192).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreOutcome {
    Created,
    Updated,
}

/// Kredz (Credz for secrets, Varz for variables).
pub trait CredentialStore {
    fn list(&self, kind: CredentialKind, owner: SecretOwner) -> impl Future<Output = Result<Vec<Credential>, Upstream>> + Send + '_;
    fn fetch(&self, kind: CredentialKind, owner: SecretOwner, name: &str)
        -> impl Future<Output = Result<Option<Credential>, Upstream>> + Send + '_;
    /// Create or replace. Kredz enforces the count limit and answers
    /// `out_of_range` (mapped to status 422 here) when it is reached.
    fn store(&self, kind: CredentialKind, owner: SecretOwner, name: &str, value: String, visibility: Visibility, now: Timestamp)
        -> impl Future<Output = Result<StoreOutcome, Upstream>> + Send + '_;
    /// Returns whether a credential was deleted.
    fn delete(&self, kind: CredentialKind, owner: SecretOwner, name: &str) -> impl Future<Output = Result<bool, Upstream>> + Send + '_;

    /// Changes who may use a credential, keeping its value
    /// (`Secrets.update` / `Variables.update` with the selected
    /// repositories).
    ///
    /// # Parameters:
    /// - `kind`: secret or variable.
    /// - `owner`: the owner.
    /// - `name`: the credential.
    /// - `visibility`: the new visibility.
    /// - `now`: the update time.
    ///
    /// # Returns
    /// Whether the credential exists.
    ///
    /// # Errors
    /// The service's failure.
    fn set_visibility(&self, kind: CredentialKind, owner: SecretOwner, name: &str, visibility: Visibility, now: Timestamp)
        -> impl Future<Output = Result<bool, Upstream>> + Send + '_;
}
