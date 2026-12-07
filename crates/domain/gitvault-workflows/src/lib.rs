//! Actions workflow files, without I/O: a bounded YAML reader and the
//! values expressions work on.
//!
//! # Safety limits
//!
//! [`Limits`] bounds the source size, YAML depth and node count. YAML
//! anchors and aliases are refused outright, so no document expands.

#![deny(missing_docs)]

mod error;
mod expr;
mod glob;
mod limits;
mod matrix;
mod permissions;
mod triggers;
mod value;
mod yaml;

pub use error::WorkflowError;
pub use expr::{ExprContext, Expression, ExpressionString, JobStatus, Segment};
pub use glob::{Pattern, PatternList};
pub use limits::Limits;
pub use matrix::{MatrixCombo, Strategy};
pub use permissions::{PermissionLevel, Permissions, SCOPES as PERMISSION_SCOPES};
pub use triggers::{
    DispatchInput, InputType, PullRequestFilter, PushFilter, TriggerDef, TriggerEvent, Triggers,
};
pub use value::Value;
pub use yaml::{Node, NodeKind};
