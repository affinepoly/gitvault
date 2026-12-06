//! Commit statuses, check suites and check runs, deployments, and the
//! `required_status_checks` evaluator. Domain only: no HTTP.
//!
//! Legacy sources: `packages/statuses`, `packages/checks`,
//! `packages/actions/app/models/environment.rb`, and
//! `packages/branch_protections/app/models/rule_engine/status_check_evaluator.rb`.
//!
//! - `state`: the shared state vocabulary (`StatusCheckConfig`) and the combined
//!   rollup (`StatusCheckRollup`).
//! - `status`: commit statuses, their validation and limits, current-by-context.
//! - `check`: check suites, check runs, annotations, suite rollup, rerequest rules.
//! - `deployment`: deployments, deployment statuses, environments, auto-inactive.
//! - `required`: the required status checks evaluator and its legacy messages.
//! - `ports`, `memory`: storage ports and in-memory adapters.
//! - `service`: loads reported checks through the ports and runs the evaluator.
//! - `oracle`: `ChecksStatusOracle`, the core `StatusCheckOracle` port over the stores.

pub mod check;
pub mod deployment;
pub mod error;
pub mod memory;
pub mod oracle;
pub mod ports;
pub mod required;
pub mod service;
pub mod state;
pub mod status;
mod text;

pub use error::{ChecksError, Invalid};
pub use oracle::ChecksStatusOracle;
pub use required::{
    evaluate, CheckCode, CommitGraph, Decision, DecisionType, ReportedCheck, RequiredCheck, RequiredCheckResult,
};
pub use state::{rollup_state, Category, State};
