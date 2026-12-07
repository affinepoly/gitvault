//! Actions domain contract. Domain only: no HTTP, no job execution.
//!
//! Legacy delegates execution to external services: the run service / Launch
//! (planning, queueing, cancel), the runner fleet (Runner Admin / Launch
//! self-hosted runners), Kredz (secret and variable storage), and the results
//! service (logs, artifact blobs, caches). This crate ports only what the Rails
//! side owns and models the rest as ports (`ports`) with in-memory adapters
//! (`memory`).
//!
//! Legacy sources: `packages/actions`, `packages/checks/app/models/check_suite.rb`,
//! `lib/github/kredz_client/{credz,varz}.rb`, `lib/configurable/actions_*.rb`, and
//! `app/api/{workflow_runs,workflows,actions_secrets,actions_variables,
//! organization_actions_secrets,repository_runners,repository_actions_permissions}.rb`.
//!
//! - `run`: run/job status and conclusion, attempts, rerun, approve, cancel rules.
//! - `workflow`: workflow file paths, state machine, trigger event sets.
//! - `secrets`, `variables`: name/value validation, limits, scoping, value packing.
//! - `runners`: runner and runner group model, labels, registration tokens.
//! - `storage`: artifacts retention, retention limit, cache size limit.
//! - `policy`: GITVAULT_TOKEN default permissions, allowed actions, fork PR approvals.
//! - `config`: organization and repository Actions configuration and its cascade.
//! - `oidc`: OIDC subject claim templates.
//! - `ports`, `memory`: external services and their in-memory fakes.
//! - `service`: cancel / rerun / approve / token issuance through the ports.

pub mod config;
pub mod error;
pub mod memory;
pub mod oidc;
pub mod policy;
pub mod ports;
pub mod run;
pub mod runners;
pub mod secrets;
pub mod service;
pub mod storage;
pub mod variables;
pub mod workflow;

pub use error::ActionsError;

/// Unix seconds, UTC. Callers supply `now`; the domain never reads a clock.
pub type Timestamp = i64;

pub const HOUR: i64 = 3_600;
pub const DAY: i64 = 86_400;
