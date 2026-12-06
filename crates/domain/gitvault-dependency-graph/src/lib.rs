//! Dependency graph domain, ported from the monolith's dependency graph
//! endpoints (`app/api/repository_dependency_graph*.rb`), dependency review
//! (`app/helpers/dependency_review_helper.rb`,
//! `packages/security_products/app/models/dependency_review/`) and the parts
//! of the dependency graph service (vendored `dependency-graph-api`) whose
//! output the API shows: package URLs and SPDX documents.
//!
//! - [`snapshot`]: the submission model (manifests, resolved packages as
//!   package URLs, `direct`/`indirect` relationships, `runtime`/`development`
//!   scopes, detector and job metadata, sha and ref) and [`snapshot::parse_submission`].
//! - [`schema`]: the OpenAPI request validation and its messages.
//! - [`purl`], [`ecosystem`]: package URLs and package managers.
//! - [`manifest_path`]: which paths are manifests (in-process in legacy).
//! - [`review`]: snapshot diffs and the dependency review rows.
//! - [`sbom`], [`license`]: SPDX 2.3 documents.
//! - [`ports`], [`memory`]: the remote services and in-memory adapters.
//!   Manifest parsing (package-lock.json, Cargo.lock, Gemfile.lock, go.sum
//!   and the rest) happens in the dependency graph service in legacy, so it
//!   is only the [`ports::ManifestParser`] port here.

pub mod ecosystem;
pub mod json;
pub mod license;
pub mod manifest_path;
pub mod memory;
pub mod ports;
pub mod purl;
pub mod review;
pub mod sbom;
pub mod schema;
pub mod snapshot;
pub mod time;
