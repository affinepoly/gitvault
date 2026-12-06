//! Dependency graph endpoints.
//!
//! Ported from `app/api/repository_dependency_graph.rb` (submission),
//! `repository_dependency_graph_sbom.rb` (SBOM export) and
//! `repository_dependency_graph_diff.rb` (dependency review). The domain
//! (snapshot model and validation, review rows, SPDX) is
//! `gitvault_dependency_graph`; the remote services legacy calls are its
//! ports, plus [`RepoGit`] for the git reads review needs.
//!
//! Paths are the legacy internal ones. Mount with
//! `.merge(gitvault_api_dependency_graph::routes::<B>().with_state(backend))`.

mod handlers;
pub mod memory;

/// The domain crate, for embedders that name its service types.
pub use gitvault_dependency_graph;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_core::ids::RepoId;
use gitvault_dependency_graph::ports::{DiffSource, SbomSource, SnapshotService, VulnerabilitySource};

/// Per-repository facts the endpoints check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoGraphFacts {
    /// `Repository#dependency_graph_enabled?`.
    pub dependency_graph_enabled: bool,
    /// `Repository#dependency_review_enabled?`.
    pub dependency_review_enabled: bool,
    pub public: bool,
    pub owner_id: u64,
    /// SPDX id of the detected repository license.
    pub license: Option<String>,
    /// Head of the default branch.
    pub default_oid: Option<String>,
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct GraphSettings {
    /// `GitVault.enterprise?`.
    pub enterprise: bool,
    /// `DEPENDENCY_SNAPSHOTS_ENABLED=1` (only read on enterprise).
    pub snapshots_enabled_on_enterprise: bool,
    /// The `dependency_graph_no_monolith_parsing` flag: forward the raw
    /// body without validating it.
    pub no_monolith_parsing: bool,
    /// `GitVault.api_deprecation_headers_enabled?`.
    pub deprecation_headers: bool,
    /// `GitVault.url`, for advisory and source repository links.
    pub web_base: String,
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self {
            enterprise: false,
            snapshots_enabled_on_enterprise: false,
            no_monolith_parsing: false,
            deprecation_headers: true,
            web_base: "https://gitvault.com".into(),
        }
    }
}

/// `repo.comparison(base, head)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub base_sha: String,
    pub head_sha: String,
    pub merge_base: Option<String>,
}

/// One delta of a diff summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDelta {
    /// `A`, `D`, `M`, `R`, ...
    pub status: char,
    pub old_path: String,
    pub old_oid: String,
    pub new_path: String,
    pub new_oid: String,
}

/// The git reads dependency review needs.
pub trait RepoGit: Send + Sync {
    /// Resolve revisions; `None` on any error (legacy is "best effort").
    fn compare<'a>(&'a self, repo: RepoId, base: &'a str, head: &'a str) -> impl Future<Output = Option<Comparison>> + Send + 'a;
    /// `repo.refs.find(rev)&.qualified_name`.
    fn qualified_ref<'a>(&'a self, repo: RepoId, rev: &'a str) -> impl Future<Output = Option<String>> + Send + 'a;
    /// `GitVault::Diff.new(repo, base, head).summary.deltas`.
    fn deltas<'a>(&'a self, repo: RepoId, base_sha: &'a str, head_sha: &'a str) -> impl Future<Output = Vec<FileDelta>> + Send + 'a;
    /// `head_repository_id` of the open pull request into `repo` whose head
    /// is `head_sha`.
    fn open_pull_head_repo<'a>(&'a self, repo: RepoId, head_sha: &'a str) -> impl Future<Output = Option<u64>> + Send + 'a;
}

/// What the handlers need.
pub trait DependencyGraphBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Snapshots: SnapshotService;
    type Diffs: DiffSource;
    type Vulnerabilities: VulnerabilitySource;
    type Sbom: SbomSource;
    type Git: RepoGit;

    fn api(&self) -> &Self::Api;
    fn snapshots(&self) -> &Self::Snapshots;
    fn diffs(&self) -> &Self::Diffs;
    fn vulnerabilities(&self) -> &Self::Vulnerabilities;
    fn sbom(&self) -> &Self::Sbom;
    fn git(&self) -> &Self::Git;
    fn settings(&self) -> &GraphSettings;
    fn repo_facts(&self, repo: RepoId) -> RepoGraphFacts;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: DependencyGraphBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // dependency-graph/create-repository-snapshot
        .route("/repositories/{id}/dependency-graph/snapshots", post(create_snapshot::<B>))
        // internal (get a snapshot)
        .route("/repositories/{id}/dependency-graph/snapshots/{snapshot_id}", get(get_snapshot::<B>))
        // dependency-graph/export-sbom
        .route("/repositories/{id}/dependency-graph/sbom", get(export_sbom::<B>))
        // dependency-graph/diff-range
        .route("/repositories/{id}/dependency-graph/compare/{basehead}", get(compare::<B>))
}
