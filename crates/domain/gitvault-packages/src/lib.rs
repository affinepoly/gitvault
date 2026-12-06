//! Packages domain, ported from `packages/artifacts` in legacy:
//!
//! - `Registry::Package` / `Registry::PackageVersion`
//!   (`app/models/registry/package.rb`, `package_version.rb`): the
//!   repository-backed ("v1") registry, where a package belongs to a
//!   repository and inherits its visibility and access;
//! - `PackageRegistry::Package` (`app/models/package_registry/package.rb`)
//!   and the registry metadata service it fronts: the granular ("v2")
//!   registry (containers, and npm/NuGet/RubyGems/Maven after migration),
//!   where a package has its own visibility and package roles, optionally
//!   synced from a linked repository.
//!
//! The rewrite keeps one package model with a [`package::AccessModel`]
//! saying which of the two rule sets applies, because the REST behaviour
//! (status codes, messages, last-version rules) differs between them.
//!
//! Modules:
//! - [`ecosystem`]: package types, the API `package_type` parameter;
//! - [`name`]: name normalization, deletion names and restore tokens;
//! - [`visibility`]: visibility values, the `visibility` filter, visibility
//!   change and creation-default rules;
//! - [`access`]: package roles, inherited vs granular resolution,
//!   credential narrowing, repository role sync;
//! - [`package`]: the package and version records and repository linking;
//! - [`lifecycle`]: delete and restore rules (download-count threshold,
//!   30-day restore window, last-version rules);
//! - [`ports`], [`memory`]: storage, blob storage, registry protocol and
//!   lookup ports with in-memory adapters;
//! - [`error`]: the closed error enum.
//!
//! The registry protocols themselves (npm, Maven, RubyGems, NuGet and OCI
//! pull and push) are not ported; [`ports::BlobStore`] and
//! [`ports::RegistryProtocol`] are the seams for them.

pub mod access;
pub mod ecosystem;
pub mod error;
pub mod lifecycle;
pub mod memory;
pub mod name;
pub mod package;
pub mod ports;
pub mod visibility;

pub use error::PackageError;

/// `registry_packages.id` (v1) or the registry metadata package id (v2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackageId(pub u64);

/// `package_versions.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VersionId(pub u64);

/// A user or organization id (`users.id`; legacy `owner_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OwnerId(pub u64);

/// A user id (actor, author, collaborator).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserId(pub u64);

/// A team id (package collaborator teams).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TeamId(pub u64);

/// Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnixTime(pub i64);

impl UnixTime {
    pub const DAY: i64 = 24 * 60 * 60;
}

pub use gitvault_core::RepoId;
