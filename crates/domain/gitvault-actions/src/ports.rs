//! Ports: the Rails-side store for run facts, and the external services legacy
//! calls over Twirp. Adapters implement these; tests use `memory`.

use std::future::Future;

use gitvault_core::StorageError;

use crate::run::{RerunPlan, WorkflowRun};
use crate::runners::{Runner, RunnerGroup, RunnerOwner};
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
}
