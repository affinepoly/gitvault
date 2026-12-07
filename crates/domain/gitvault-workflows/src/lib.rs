//! Actions workflow files, without I/O: a bounded YAML reader and the
//! values expressions work on.
//!
//! # Safety limits
//!
//! [`Limits`] bounds the source size, YAML depth and node count. YAML
//! anchors and aliases are refused outright, so no document expands.

#![deny(missing_docs)]

mod error;
mod limits;
mod value;
mod yaml;

pub use error::WorkflowError;
pub use limits::Limits;
pub use value::Value;
pub use yaml::{Node, NodeKind};
