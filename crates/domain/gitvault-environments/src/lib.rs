//! Deployment environments and their protection rules.
//!
//! Ported from `packages/actions/app/models/{environment,gate,
//! gate_branch_policy,gate_approver}.rb`. Domain only: no HTTP. The
//! endpoints live in `gitvault-api-environments`; environment secrets and
//! variables are Actions credentials owned by the environment
//! (`gitvault_actions::secrets::SecretOwner::Environment`).
//!
//! - [`model`]: environments, gates (protection rules), reviewers and
//!   deployment branch policies.
//! - [`name`]: environment name normalization and validation.
//! - [`update`]: `Environment.create_or_update_environment`, step by step.
//! - [`policy`]: deployment branch and tag policy names.
//! - [`ports`], [`memory`]: the store and its in-memory adapter.

pub mod error;
pub mod memory;
pub mod model;
pub mod name;
pub mod policy;
pub mod ports;
pub mod update;

pub use error::EnvironmentError;
pub use memory::MemEnvironments;
pub use model::{BranchPolicy, Environment, Gate, Reviewer, ReviewerKind, Rule};
pub use name::EnvironmentName;
pub use policy::PolicyName;
pub use ports::EnvironmentStore;
pub use update::{CandidateReviewer, EnvironmentUpdate, ReviewersChange};

/// Unix seconds, UTC. Callers supply `now`; the domain never reads a clock.
pub type Timestamp = i64;
