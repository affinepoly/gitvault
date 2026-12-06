//! Ports. In legacy every one of these is a remote service the monolith
//! calls over Twirp: the dependency snapshots service (DS-API, behind
//! dependency-graph-api's `DependencySnapshotService`), the snapshot diff
//! (`DependencyReview::SnapshotClient`), SBOM generation
//! (`DependencyGraph::Sbomer`), package metadata (licenses, attributions,
//! advisory ranges) and manifest parsing. Advisories come from the
//! security products' advisory database (`DependencyGraph::VulnerabilitiesQuery`);
//! an adapter over `gitvault-security` belongs behind [`VulnerabilitySource`].

use std::collections::HashMap;
use std::future::Future;

use crate::review::{GraphManifest, SnapshotDiff, Vulnerability};
use crate::snapshot::Submission;

/// Failures of a dependency graph service call, as legacy's Twirp client
/// raises them (`DependencyGraph::BaseTwirpClient::*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    NotFound,
    BadRequest(String),
    /// Validation failure in the service (shown as 422).
    Malformed(String),
    Timeout,
    CircuitBroken,
    NotConfigured,
    /// Connection failures and other transient errors.
    Unavailable,
    Other(String),
}

/// Repository facts the services are told about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub id: u64,
    /// `owner/name`.
    pub nwo: String,
    pub owner_id: u64,
    pub public: bool,
}

/// What the monolith forwards: the validated submission (with the body it
/// came from), or with the `dependency_graph_no_monolith_parsing` flag only
/// the raw body.
#[derive(Clone, Debug, PartialEq)]
pub enum SubmissionPayload {
    Parsed { submission: Box<Submission>, body: Vec<u8> },
    Raw(Vec<u8>),
}

/// `CreateDependencySnapshotResponse`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedSnapshot {
    pub id: u64,
    /// Unix seconds, when the service sets it.
    pub created_at: Option<i64>,
    /// `SUCCESS`, `ACCEPTED` or `INVALID`.
    pub result: String,
    pub message: String,
}

/// `GetDependencySnapshotResponse`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRecord {
    pub snapshot_id: u64,
    pub repository_id: u64,
    /// The stored submission as JSON; empty when there is none.
    pub payload: String,
}

/// The dependency snapshots service.
pub trait SnapshotService: Send + Sync {
    fn create<'a>(&'a self, repo: &'a RepoRef, payload: SubmissionPayload) -> impl Future<Output = Result<CreatedSnapshot, ServiceError>> + Send + 'a;
    fn get<'a>(&'a self, repo: &'a RepoRef, snapshot_id: u64) -> impl Future<Output = Result<SnapshotRecord, ServiceError>> + Send + 'a;
}

/// A changed manifest blob (`manifest_changes`, `dependency_review_helper.rb:139`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestBlob {
    pub path: String,
    pub blob_id: String,
}

/// `SnapshotClient#get_snapshots_diff` arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRequest {
    pub repo: RepoRef,
    pub base_sha: String,
    pub target_sha: String,
    /// Changed manifests on each side.
    pub base_files: Vec<ManifestBlob>,
    pub target_files: Vec<ManifestBlob>,
    pub decompose_updates: bool,
    pub include_dependency_snapshots: bool,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
    /// The fork whose submissions to use for the head side.
    pub target_repository_id: Option<u64>,
    pub base_ref: Option<String>,
    pub head_ref: Option<String>,
}

/// The snapshot diff service.
pub trait DiffSource: Send + Sync {
    fn diff<'a>(&'a self, req: &'a DiffRequest) -> impl Future<Output = Result<SnapshotDiff, ServiceError>> + Send + 'a;
}

/// Advisories by advisory range id (`VulnerabilitiesQuery.vulnerabilities_for_range_ids`).
pub trait VulnerabilitySource: Send + Sync {
    fn for_range_ids<'a>(&'a self, ids: &'a [u64], include_innersource: bool) -> impl Future<Output = HashMap<u64, Vulnerability>> + Send + 'a;
}

/// Package release metadata the graph joins in (`PackageRelease`, `Attribution`).
pub trait PackageMetadata: Send + Sync {
    /// The release license, as stored (may be `LicenseRef-gitvault-*`).
    fn license(&self, purl_type: &str, name: &str, version: &str) -> Option<String>;
    fn attributions(&self, purl_type: &str, name: &str, version: &str) -> Option<Vec<String>>;
    /// Advisory range ids the release falls in.
    fn vulnerability_range_ids(&self, purl_type: &str, name: &str, version: &str) -> Vec<u64>;
    /// Source repository `owner/name`.
    fn repo_nwo(&self, purl_type: &str, name: &str) -> Option<String>;
}

/// `DependencyGraph::SBOM::SBOMFile`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SbomFile {
    pub filename: String,
    /// An SPDX JSON document.
    pub contents: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SbomError {
    /// `SBOMRequestError`, with its message.
    Request(String),
    /// `SBOMTimeoutError`.
    Timeout(String),
}

impl SbomError {
    pub fn message(&self) -> &str {
        match self {
            Self::Request(m) | Self::Timeout(m) => m,
        }
    }
}

/// Repository facts the SBOM needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SbomRequest {
    pub repo: RepoRef,
    /// SPDX id of the repository license.
    pub license: Option<String>,
    pub default_oid: Option<String>,
}

/// `DependencyGraph::SBOM.get_sbom_for_repository`.
pub trait SbomSource: Send + Sync {
    fn sbom<'a>(&'a self, req: &'a SbomRequest) -> impl Future<Output = Result<SbomFile, SbomError>> + Send + 'a;
}

/// Reads a manifest file into a graph manifest. Legacy does this in the
/// dependency graph service (its `parsers/` and `package_manager_adapters/`
/// for package-lock.json, Cargo.lock, Gemfile.lock, go.mod and the rest),
/// never in the monolith, so it stays a port with no implementation here.
pub trait ManifestParser: Send + Sync {
    fn parse(&self, path: &str, contents: &[u8]) -> Option<GraphManifest>;
}
