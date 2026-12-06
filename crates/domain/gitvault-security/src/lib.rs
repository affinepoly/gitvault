//! Security alerts as read models (legacy `packages/security_products`,
//! `secret_scanning`, `code_scanning`, `dependency_graph`, `advanced_security`).
//!
//! Domain only. The analysis engines (code scanning engine, token scanning
//! service, advisory database) are external: they are ports in [`ports`]
//! with in-memory adapters in [`memory`]. This crate owns the Rails-side
//! lifecycle: alert states and their transitions, dismissal/resolution
//! reasons and validation messages, severity ordering, who may view or
//! dismiss alerts, enablement settings and push protection bypass rules.

pub mod code_scanning;
pub mod dependabot;
pub mod enablement;
pub mod error;
pub mod memory;
pub mod permissions;
pub mod ports;
pub mod push_protection;
pub mod secret_scanning;
pub mod severity;

pub use error::{ApiError, SecurityError};

#[cfg(test)]
mod tests;
