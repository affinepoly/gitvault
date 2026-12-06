//! Domain core for the GitVault rewrite.
//!
//! - `ids`: `RepoId` and `RepoScope` (fundamental 02).
//! - `refs`: `RefName`, `Oid`, `UpdateRef` (fundamental 01).
//! - `auth`: principals, actions, and the authorizer and authenticator ports (fundamental 07).
//! - `error`: the error model (fundamental 04).
//! - `ports` and `service`: the `UpdateRef` ordering (fundamentals 01, 07, 08).
//! - `rulesets`: repository rulesets, evaluated with classic protections.
//! - `outbox`: the versioned outbox envelope and the relay (fundamental 08).
//! - `memory`: in-memory adapters for tests.

pub mod auth;
pub mod error;
pub mod extract;
pub mod ids;
pub mod memory;
pub mod outbox;
pub mod ports;
pub mod protection;
pub mod refs;
pub mod rulesets;
pub mod service;

#[cfg(test)]
mod tests_service;

pub use error::{ErrorKind, GitError, ServiceError, StorageError};
pub use ids::{shard_for, RepoId, RepoScope, Shard, ShardCount};
pub use refs::{
    ObjectType, Oid, PullRequestMerge, RefName, RefNameError, ReviewVerdict, UpdateRef, UpdateRefError, WriteOrigin,
};
pub use service::{authorize, Authorized, UpdateRefService, Updated};
