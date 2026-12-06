//! In-memory [`DependencyGraphBackend`] for tests: the domain's in-memory
//! graph services, per-repository facts, and a table-driven [`RepoGit`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gitvault_core::ids::RepoId;
use gitvault_dependency_graph::memory::{MemGraph, MemVulnerabilities};

use crate::{Comparison, DependencyGraphBackend, FileDelta, GraphSettings, RepoGit, RepoGraphFacts};

/// Comparisons, refs, deltas and pull requests as tables.
#[derive(Default)]
pub struct MemGit {
    /// (repo, base, head) → comparison.
    pub comparisons: Mutex<HashMap<(RepoId, String, String), Comparison>>,
    /// (repo, rev) → qualified ref.
    pub refs: Mutex<HashMap<(RepoId, String), String>>,
    /// (repo, base sha, head sha) → deltas.
    pub deltas: Mutex<HashMap<(RepoId, String, String), Vec<FileDelta>>>,
    /// (repo, head sha) → head repository id of an open pull request.
    pub pulls: Mutex<HashMap<(RepoId, String), u64>>,
}

impl MemGit {
    pub fn add_comparison(&self, repo: RepoId, base: &str, head: &str, c: Comparison) {
        self.comparisons.lock().unwrap().insert((repo, base.into(), head.into()), c);
    }
    pub fn add_deltas(&self, repo: RepoId, base_sha: &str, head_sha: &str, d: Vec<FileDelta>) {
        self.deltas.lock().unwrap().insert((repo, base_sha.into(), head_sha.into()), d);
    }
}

impl RepoGit for MemGit {
    async fn compare(&self, repo: RepoId, base: &str, head: &str) -> Option<Comparison> {
        self.comparisons.lock().unwrap().get(&(repo, base.to_owned(), head.to_owned())).cloned()
    }
    async fn qualified_ref(&self, repo: RepoId, rev: &str) -> Option<String> {
        self.refs.lock().unwrap().get(&(repo, rev.to_owned())).cloned()
    }
    async fn deltas(&self, repo: RepoId, base_sha: &str, head_sha: &str) -> Vec<FileDelta> {
        self.deltas.lock().unwrap().get(&(repo, base_sha.to_owned(), head_sha.to_owned())).cloned().unwrap_or_default()
    }
    async fn open_pull_head_repo(&self, repo: RepoId, head_sha: &str) -> Option<u64> {
        self.pulls.lock().unwrap().get(&(repo, head_sha.to_owned())).copied()
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemDependencyGraph<A> {
    pub api: Arc<A>,
    pub graph: MemGraph,
    pub vulnerabilities: MemVulnerabilities,
    pub git: MemGit,
    pub facts: Mutex<HashMap<RepoId, RepoGraphFacts>>,
    pub settings: GraphSettings,
}

impl<A> MemDependencyGraph<A> {
    pub fn new(api: Arc<A>, now: i64, settings: GraphSettings) -> Self {
        Self {
            api,
            graph: MemGraph::new(now, &settings.web_base),
            vulnerabilities: MemVulnerabilities::default(),
            git: MemGit::default(),
            facts: Mutex::new(HashMap::new()),
            settings,
        }
    }

    pub fn set_facts(&self, repo: RepoId, facts: RepoGraphFacts) {
        self.facts.lock().unwrap().insert(repo, facts);
    }
}

impl<A: gitvault_api::Backend> DependencyGraphBackend for MemDependencyGraph<A> {
    type Api = A;
    type Snapshots = MemGraph;
    type Diffs = MemGraph;
    type Vulnerabilities = MemVulnerabilities;
    type Sbom = MemGraph;
    type Git = MemGit;

    fn api(&self) -> &A {
        &self.api
    }
    fn snapshots(&self) -> &MemGraph {
        &self.graph
    }
    fn diffs(&self) -> &MemGraph {
        &self.graph
    }
    fn vulnerabilities(&self) -> &MemVulnerabilities {
        &self.vulnerabilities
    }
    fn sbom(&self) -> &MemGraph {
        &self.graph
    }
    fn git(&self) -> &MemGit {
        &self.git
    }
    fn settings(&self) -> &GraphSettings {
        &self.settings
    }
    fn repo_facts(&self, repo: RepoId) -> RepoGraphFacts {
        self.facts.lock().unwrap().get(&repo).cloned().unwrap_or_default()
    }
}
