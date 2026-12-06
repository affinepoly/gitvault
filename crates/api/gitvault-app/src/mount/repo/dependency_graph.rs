//! `gitvault-api-dependency-graph`: snapshot submission, SBOM export,
//! dependency review.
//!
//! The remote dependency services are the domain's in-memory graph; the git
//! reads review needs come from the repository's git (`RepoGit` over
//! [`Git`]). The dependency graph and review count as enabled on public
//! repositories (legacy's default; private repositories opt in, which is
//! not modelled).

use std::sync::Arc;

use gitvault_api_dependency_graph::gitvault_dependency_graph::memory::{MemGraph, MemVulnerabilities};
use gitvault_api_dependency_graph::{Comparison, DependencyGraphBackend, FileDelta, GraphSettings, RepoGit, RepoGraphFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RefReader;
use gitvault_core::refs::Oid;
use gitvault_git::compare::{CompareReader, FileStatus, DEFAULT_MAX_FILES};
use gitvault_git::objects::ObjectReader;

use crate::state::{Core, Full, Git};

pub struct Stores {
    pub graph: MemGraph,
    pub vulnerabilities: MemVulnerabilities,
    pub git: CoreGit,
    pub settings: GraphSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        let settings = GraphSettings { web_base: core.config.web_base.clone(), ..GraphSettings::default() };
        Self {
            // The in-memory service's clock is fixed at startup.
            graph: MemGraph::new(super::unix_now(), &settings.web_base),
            vulnerabilities: MemVulnerabilities::default(),
            git: CoreGit(core.clone()),
            settings,
        }
    }
}

/// [`RepoGit`] over the repository's git.
pub struct CoreGit(Arc<Core>);

impl CoreGit {
    fn git(&self) -> &Git {
        &self.0.git
    }
}

impl RepoGit for CoreGit {
    async fn compare(&self, repo: RepoId, base: &str, head: &str) -> Option<Comparison> {
        let base = self.git().resolve_commit(repo, base).await.ok()??;
        let head = self.git().resolve_commit(repo, head).await.ok()??;
        let merge_base = self.git().merge_base(repo, &base, &head).await.ok()?;
        Some(Comparison {
            base_sha: base.as_str().to_owned(),
            head_sha: head.as_str().to_owned(),
            merge_base: merge_base.map(|m| m.as_str().to_owned()),
        })
    }

    async fn qualified_ref(&self, repo: RepoId, rev: &str) -> Option<String> {
        let candidates: Vec<String> = if rev.starts_with("refs/") {
            vec![rev.to_owned()]
        } else {
            vec![format!("refs/heads/{rev}"), format!("refs/tags/{rev}")]
        };
        for name in candidates {
            let refs = self.git().list_refs(repo, &name).await.ok()?;
            if let Some(r) = refs.iter().find(|r| r.name.as_str() == name) {
                return Some(r.name.as_str().to_owned());
            }
        }
        None
    }

    async fn deltas(&self, repo: RepoId, base_sha: &str, head_sha: &str) -> Vec<FileDelta> {
        let (Some(base), Some(head)) = (Oid::new(base_sha), Oid::new(head_sha)) else { return Vec::new() };
        let Ok(files) = self.git().diff_files(repo, &base, &head, DEFAULT_MAX_FILES).await else { return Vec::new() };
        let zero = "0".repeat(40);
        let mut out = Vec::with_capacity(files.len());
        for f in files {
            let old_path = f.old_path.clone().unwrap_or_else(|| f.path.clone());
            let status = match f.status {
                FileStatus::Added => 'A',
                FileStatus::Removed => 'D',
                FileStatus::Modified => 'M',
                FileStatus::Renamed => 'R',
                FileStatus::Copied => 'C',
                FileStatus::Changed => 'T',
            };
            let blob = f.blob.as_ref().map(|o| o.as_str().to_owned()).unwrap_or_else(|| zero.clone());
            let (old_oid, new_oid) = match f.status {
                FileStatus::Added => (zero.clone(), blob),
                FileStatus::Removed => (blob, zero.clone()),
                _ => {
                    let old = match self.git().entry_at(repo, &base, &old_path).await {
                        Ok(Some(e)) => e.oid.as_str().to_owned(),
                        _ => zero.clone(),
                    };
                    (old, blob)
                }
            };
            out.push(FileDelta { status, old_path, old_oid, new_path: f.path, new_oid });
        }
        out
    }

    /// Pull requests are another group's; none is seen here.
    async fn open_pull_head_repo(&self, _repo: RepoId, _head_sha: &str) -> Option<u64> {
        None
    }
}

impl DependencyGraphBackend for Full {
    type Api = Full;
    type Snapshots = MemGraph;
    type Diffs = MemGraph;
    type Vulnerabilities = MemVulnerabilities;
    type Sbom = MemGraph;
    type Git = CoreGit;

    fn api(&self) -> &Full {
        self
    }
    fn snapshots(&self) -> &MemGraph {
        &self.repo.dependency_graph.graph
    }
    fn diffs(&self) -> &MemGraph {
        &self.repo.dependency_graph.graph
    }
    fn vulnerabilities(&self) -> &MemVulnerabilities {
        &self.repo.dependency_graph.vulnerabilities
    }
    fn sbom(&self) -> &MemGraph {
        &self.repo.dependency_graph.graph
    }
    fn git(&self) -> &CoreGit {
        &self.repo.dependency_graph.git
    }
    fn settings(&self) -> &GraphSettings {
        &self.repo.dependency_graph.settings
    }
    fn repo_facts(&self, repo: RepoId) -> RepoGraphFacts {
        let row = super::repo_row(self, repo);
        let public = super::repo_is_public(self, repo);
        RepoGraphFacts {
            dependency_graph_enabled: public,
            dependency_review_enabled: public,
            public,
            owner_id: row.map_or(0, |r| r.owner_id),
            license: None,
            default_oid: None,
        }
    }
}
