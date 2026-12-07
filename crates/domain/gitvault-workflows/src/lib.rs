//! Actions workflow files, without I/O: a bounded YAML reader, the
//! workflow model, `on:` triggers and their filters, the expression
//! language, matrix expansion, `permissions`, and the template tokens and
//! step JSON the self-hosted runner reads.
//!
//! # What is evaluated where
//!
//! The server evaluates, with the `github`, `inputs`, `vars`, `needs`,
//! `matrix` and `strategy` contexts: job `if:` (wrapped in `success() &&`
//! unless it calls a status function), job `name`, `runs-on`,
//! `environment`, `strategy.matrix` (including `fromJSON`),
//! `strategy.fail-fast` and `max-parallel`, `concurrency`, and job-level
//! `timeout-minutes` and `continue-on-error`.
//!
//! The runner evaluates everything inside a job: step `if:`, `env`,
//! `with`, `run`, step `name`, `timeout-minutes` and `continue-on-error`,
//! job `outputs`, `hashFiles`, and the `steps`, `job`, `runner`, `env`
//! and `secrets` contexts. The server sends those as template tokens
//! ([`TemplateToken`]) with the expressions unevaluated.
//!
//! # Safety limits
//!
//! [`Limits`] bounds the source size, YAML depth and node count, jobs,
//! matrix size, steps, and expression length and nesting. YAML anchors
//! and aliases are refused outright, so no document expands.

#![deny(missing_docs)]

mod error;
mod expr;
mod glob;
mod limits;
mod matrix;
mod permissions;
mod template;
mod triggers;
mod value;
mod workflow;
mod yaml;

pub use error::WorkflowError;
pub use expr::{ExprContext, Expression, ExpressionString, JobStatus, Segment};
pub use glob::{Pattern, PatternList};
pub use limits::Limits;
pub use matrix::{MatrixCombo, Strategy};
pub use permissions::{PermissionLevel, Permissions, SCOPES as PERMISSION_SCOPES};
pub use template::TemplateToken;
pub use triggers::{
    DispatchInput, InputType, PullRequestFilter, PushFilter, TriggerDef, TriggerEvent, Triggers,
};
pub use value::Value;
pub use workflow::{Concurrency, JobDef, RunsOn, StepDef, Workflow};
pub use yaml::{Node, NodeKind};
