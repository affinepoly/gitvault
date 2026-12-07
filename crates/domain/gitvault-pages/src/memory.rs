//! In-memory adapters for every port, for tests and development.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

use crate::build::{sort_builds, PageBuild};
use crate::certificate::Certificate;
use crate::deployment::PageDeployment;
use crate::health::HealthOutcome;
use crate::policy::RepoPagesFacts;
use crate::ports::*;
use crate::protected_domain::{ProtectedDomain, VerifyStatus};
use crate::site::{BuildStatus, Page};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct PagesState {
    pages: BTreeMap<u64, Page>,
    /// owner id per repository, for `cname_owner`.
    owners: HashMap<u64, u64>,
    builds: BTreeMap<u64, PageBuild>,
    deployments: BTreeMap<u64, PageDeployment>,
    next_page: u64,
    next_build: u64,
    next_deployment: u64,
}

/// [`PagesStore`] in memory. `set_owner` records repository owners for the
/// cname uniqueness lookup.
#[derive(Default)]
pub struct MemPagesStore {
    state: Mutex<PagesState>,
    /// Unix seconds used for build timestamps set by the store.
    pub now: Mutex<i64>,
}

impl MemPagesStore {
    pub fn set_owner(&self, repo: RepoId, owner_id: u64) {
        lock(&self.state).owners.insert(repo.get(), owner_id);
    }

    pub fn page(&self, repo: RepoId) -> Option<Page> {
        lock(&self.state).pages.values().find(|p| p.repo_id == repo).cloned()
    }

    pub fn builds(&self, page_id: u64) -> Vec<PageBuild> {
        let mut b: Vec<PageBuild> = lock(&self.state).builds.values().filter(|b| b.page_id == page_id).cloned().collect();
        sort_builds(&mut b);
        b
    }

    pub fn deployments(&self) -> Vec<PageDeployment> {
        lock(&self.state).deployments.values().cloned().collect()
    }
}

impl PagesStore for MemPagesStore {
    async fn page_for_repo(&self, repo: RepoId) -> Result<Option<Page>, StorageError> {
        Ok(self.page(repo))
    }

    async fn page_by_cname(&self, cname: &str) -> Result<Option<Page>, StorageError> {
        Ok(lock(&self.state).pages.values().find(|p| p.cname.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(cname))).cloned())
    }

    async fn insert_page(&self, mut page: Page) -> Result<Page, StorageError> {
        let mut s = lock(&self.state);
        if s.pages.values().any(|p| p.repo_id == page.repo_id) {
            return Err(StorageError::Conflict { table: "pages" });
        }
        s.next_page += 1;
        page.id = s.next_page;
        s.pages.insert(page.id, page.clone());
        Ok(page)
    }

    async fn update_page(&self, page: &Page) -> Result<(), StorageError> {
        let mut s = lock(&self.state);
        if let Some(c) = page.cname.as_ref() {
            if s.pages.values().any(|p| p.id != page.id && p.cname.as_ref() == Some(c)) {
                return Err(StorageError::Conflict { table: "pages" });
            }
        }
        s.pages.insert(page.id, page.clone());
        Ok(())
    }

    async fn delete_page(&self, page_id: u64) -> Result<bool, StorageError> {
        let mut s = lock(&self.state);
        s.builds.retain(|_, b| b.page_id != page_id);
        s.deployments.retain(|_, d| d.page_id != page_id);
        Ok(s.pages.remove(&page_id).is_some())
    }

    async fn cname_owner(&self, cnames: &[String], exclude_page: u64) -> Result<Option<u64>, StorageError> {
        let s = lock(&self.state);
        Ok(s
            .pages
            .values()
            .find(|p| p.id != exclude_page && p.cname.as_ref().is_some_and(|c| cnames.contains(c)))
            .map(|p| s.owners.get(&p.repo_id.get()).copied().unwrap_or(0)))
    }

    async fn list_builds(&self, page_id: u64, offset: u64, limit: u64) -> Result<(Vec<PageBuild>, u64), StorageError> {
        let all = self.builds(page_id);
        let total = all.len() as u64;
        Ok((all.into_iter().skip(offset as usize).take(limit as usize).collect(), total))
    }

    async fn get_build(&self, page_id: u64, id: u64) -> Result<Option<PageBuild>, StorageError> {
        Ok(lock(&self.state).builds.get(&id).filter(|b| b.page_id == page_id).cloned())
    }

    async fn insert_build(&self, mut build: PageBuild) -> Result<PageBuild, StorageError> {
        let mut s = lock(&self.state);
        s.next_build += 1;
        build.id = s.next_build;
        s.builds.insert(build.id, build.clone());
        Ok(build)
    }

    async fn update_build(&self, build: &PageBuild) -> Result<(), StorageError> {
        lock(&self.state).builds.insert(build.id, build.clone());
        Ok(())
    }

    async fn deployment_for_ref(&self, page_id: u64, ref_name: &str) -> Result<Option<PageDeployment>, StorageError> {
        let s = lock(&self.state);
        let mut v: Vec<&PageDeployment> =
            s.deployments.values().filter(|d| d.page_id == page_id && d.ref_name == ref_name).collect();
        v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(v.first().map(|d| (*d).clone()))
    }

    async fn deployment_by_id(&self, page_id: u64, id: u64) -> Result<Option<PageDeployment>, StorageError> {
        Ok(lock(&self.state).deployments.get(&id).filter(|d| d.page_id == page_id).cloned())
    }

    async fn deployment_by_revision(&self, page_id: u64, revision: &str) -> Result<Option<PageDeployment>, StorageError> {
        Ok(lock(&self.state)
            .deployments
            .values()
            .find(|d| d.page_id == page_id && d.revision.as_deref() == Some(revision))
            .cloned())
    }

    async fn insert_deployment(&self, mut d: PageDeployment) -> Result<PageDeployment, StorageError> {
        let mut s = lock(&self.state);
        s.next_deployment += 1;
        d.id = s.next_deployment;
        if d.token.is_empty() {
            d.token = format!("{:010x}", 0x5eed_0000_u64 + d.id);
        }
        s.deployments.insert(d.id, d.clone());
        Ok(d)
    }

    async fn update_deployment(&self, d: &PageDeployment) -> Result<(), StorageError> {
        lock(&self.state).deployments.insert(d.id, d.clone());
        Ok(())
    }
}

/// [`PagesRepoFacts`] from a map.
#[derive(Default)]
pub struct MemRepoFacts {
    facts: Mutex<HashMap<u64, RepoPagesFacts>>,
}

impl MemRepoFacts {
    pub fn set(&self, repo: RepoId, f: RepoPagesFacts) {
        lock(&self.facts).insert(repo.get(), f);
    }

    pub fn update(&self, repo: RepoId, f: impl FnOnce(&mut RepoPagesFacts)) {
        if let Some(x) = lock(&self.facts).get_mut(&repo.get()) {
            f(x);
        }
    }
}

impl PagesRepoFacts for MemRepoFacts {
    async fn facts(&self, repo: RepoId) -> Result<Option<RepoPagesFacts>, StorageError> {
        Ok(lock(&self.facts).get(&repo.get()).cloned())
    }
}

/// [`CertificateStore`] in memory.
#[derive(Default)]
pub struct MemCertificates {
    certs: Mutex<HashMap<String, Certificate>>,
}

impl MemCertificates {
    pub fn put(&self, c: Certificate) {
        lock(&self.certs).insert(c.domain.clone(), c);
    }
}

impl CertificateStore for MemCertificates {
    async fn by_domain(&self, domain: &str) -> Result<Option<Certificate>, StorageError> {
        Ok(lock(&self.certs).get(domain).cloned())
    }
}

/// [`ProtectedDomainStore`] in memory.
#[derive(Default)]
pub struct MemProtectedDomains {
    domains: Mutex<Vec<ProtectedDomain>>,
}

impl ProtectedDomainStore for MemProtectedDomains {
    async fn find(&self, owner_id: u64, name: &str) -> Result<Option<ProtectedDomain>, StorageError> {
        Ok(lock(&self.domains).iter().find(|d| d.owner.id == owner_id && d.name == name).cloned())
    }

    async fn protecting(&self, names: &[String]) -> Result<Vec<ProtectedDomain>, StorageError> {
        Ok(lock(&self.domains).iter().filter(|d| d.state.protects() && names.contains(&d.name)).cloned().collect())
    }

    async fn save(&self, mut d: ProtectedDomain) -> Result<ProtectedDomain, StorageError> {
        let mut v = lock(&self.domains);
        if d.id == 0 {
            d.id = v.len() as u64 + 1;
            v.push(d.clone());
        } else if let Some(x) = v.iter_mut().find(|x| x.id == d.id) {
            *x = d.clone();
        }
        Ok(d)
    }
}

/// [`DnsTxtResolver`] answering from a map of `key -> token`.
#[derive(Default)]
pub struct MemDns {
    pub records: Mutex<HashMap<String, String>>,
}

impl DnsTxtResolver for MemDns {
    async fn verify_challenge(&self, key: &str, token: &str) -> VerifyStatus {
        match lock(&self.records).get(key) {
            Some(t) if t == token => VerifyStatus::Verified,
            Some(_) => VerifyStatus::DnsRecordNotFound,
            None => VerifyStatus::NoDomain,
        }
    }
}

#[derive(Default, Clone)]
struct Branch {
    tip: String,
    files: BTreeMap<String, Vec<u8>>,
}

/// [`PagesFiles`] in memory: branches with a tip id and files.
#[derive(Default)]
pub struct MemPagesFiles {
    branches: Mutex<HashMap<(u64, String), Branch>>,
    commits: Mutex<Vec<(u64, String)>>,
}

impl MemPagesFiles {
    pub fn add_branch(&self, repo: RepoId, name: &str, tip: &str) {
        lock(&self.branches).insert((repo.get(), name.into()), Branch { tip: tip.into(), files: BTreeMap::new() });
        lock(&self.commits).push((repo.get(), tip.into()));
    }

    pub fn add_commit(&self, repo: RepoId, sha: &str) {
        lock(&self.commits).push((repo.get(), sha.into()));
    }

    pub fn put_file(&self, repo: RepoId, branch: &str, path: &str, data: &[u8]) {
        if let Some(b) = lock(&self.branches).get_mut(&(repo.get(), branch.into())) {
            b.files.insert(path.into(), data.to_vec());
        }
    }

    pub fn remove_file(&self, repo: RepoId, branch: &str, path: &str) {
        if let Some(b) = lock(&self.branches).get_mut(&(repo.get(), branch.into())) {
            b.files.remove(path);
        }
    }

    pub fn file(&self, repo: RepoId, branch: &str, path: &str) -> Option<Vec<u8>> {
        lock(&self.branches).get(&(repo.get(), branch.into())).and_then(|b| b.files.get(path).cloned())
    }
}

impl PagesFiles for MemPagesFiles {
    async fn branch_exists(&self, repo: RepoId, branch: &str) -> Result<bool, StorageError> {
        Ok(lock(&self.branches).contains_key(&(repo.get(), branch.into())))
    }

    async fn read_file(&self, repo: RepoId, branch: &str, path: &str) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.file(repo, branch, path))
    }

    async fn commit_exists(&self, repo: RepoId, sha: &str) -> Result<bool, StorageError> {
        Ok(lock(&self.commits).iter().any(|(r, s)| *r == repo.get() && s == sha))
    }

    async fn branch_tip(&self, repo: RepoId, branch: &str) -> Result<Option<String>, StorageError> {
        Ok(lock(&self.branches).get(&(repo.get(), branch.into())).map(|b| b.tip.clone()))
    }
}

/// [`CnameCommitter`] writing into [`MemPagesFiles`]. Branches in
/// `protected` refuse the commit.
pub struct MemCnameCommitter {
    pub files: Arc<MemPagesFiles>,
    pub protected: Mutex<Vec<String>>,
    pub messages: Mutex<Vec<String>>,
}

impl MemCnameCommitter {
    pub fn new(files: Arc<MemPagesFiles>) -> Self {
        Self { files, protected: Mutex::new(Vec::new()), messages: Mutex::new(Vec::new()) }
    }
}

impl CnameCommitter for MemCnameCommitter {
    async fn commit(
        &self,
        _principal: &Principal,
        repo: RepoId,
        branch: &str,
        path: &str,
        content: Option<&str>,
        message: &str,
    ) -> Result<(), CnameCommitError> {
        if lock(&self.protected).iter().any(|b| b == branch) {
            return Err(CnameCommitError::Protected);
        }
        match content {
            Some(c) => self.files.put_file(repo, branch, path, c.as_bytes()),
            None => self.files.remove_file(repo, branch, path),
        }
        lock(&self.messages).push(message.to_owned());
        Ok(())
    }
}

/// [`PagesBuilder`] that records a building [`PageBuild`] in the store and
/// marks the page `building`.
pub struct MemPagesBuilder {
    pub store: Arc<MemPagesStore>,
    pub requests: Mutex<Vec<(u64, Option<u64>, bool)>>,
}

impl MemPagesBuilder {
    pub fn new(store: Arc<MemPagesStore>) -> Self {
        Self { store, requests: Mutex::new(Vec::new()) }
    }
}

impl PagesBuilder for MemPagesBuilder {
    async fn rebuild(&self, repo: RepoId, page_id: u64, actor_id: Option<u64>, skip_build: bool) -> Result<(), StorageError> {
        lock(&self.requests).push((page_id, actor_id, skip_build));
        if skip_build {
            return Ok(());
        }
        let now = *lock(&self.store.now);
        self.store.insert_build(PageBuild::track(page_id, None, actor_id, None, now)).await?;
        if let Some(mut p) = self.store.page(repo) {
            p.status = Some(BuildStatus::Building);
            self.store.update_page(&p).await?;
        }
        Ok(())
    }
}

/// [`HealthChecker`] with canned outcomes; unknown pages are `Queued`.
#[derive(Default)]
pub struct MemHealth {
    pub results: Mutex<HashMap<u64, HealthOutcome>>,
}

impl HealthChecker for MemHealth {
    async fn check(&self, page_id: u64, _cname: &str) -> Result<HealthOutcome, StorageError> {
        Ok(lock(&self.results).get(&page_id).cloned().unwrap_or(HealthOutcome::Queued))
    }
}

/// [`PagesDeployer`] recording calls. `ongoing` overrides the id
/// `request_deployment` answers; `statuses` holds `get_status` answers.
#[derive(Default)]
pub struct MemDeployer {
    pub reject_urls: Mutex<bool>,
    pub ongoing: Mutex<Option<String>>,
    pub statuses: Mutex<HashMap<String, String>>,
    pub enqueued: Mutex<Vec<DeployPayload>>,
    pub status_updates: Mutex<Vec<(String, String)>>,
    pub cleared: Mutex<Vec<String>>,
}

impl PagesDeployer for MemDeployer {
    async fn validate_url(&self, _url: &str, _repo: RepoId) -> Result<bool, DeployerError> {
        Ok(!*lock(&self.reject_urls))
    }

    async fn request_deployment(&self, deployment_id: &str, _repo: RepoId, _ref: &str) -> Result<String, DeployerError> {
        Ok(lock(&self.ongoing).clone().unwrap_or_else(|| deployment_id.to_owned()))
    }

    async fn update_status(&self, deployment_id: &str, _repo: RepoId, status: &str) -> Result<(), DeployerError> {
        lock(&self.status_updates).push((deployment_id.into(), status.into()));
        lock(&self.statuses).insert(deployment_id.into(), status.into());
        Ok(())
    }

    async fn get_status(&self, deployment_id: &str, _repo: RepoId, _owner: u64) -> Result<String, DeployerError> {
        Ok(lock(&self.statuses).get(deployment_id).cloned().unwrap_or_else(|| "not_found".into()))
    }

    async fn clear_status(&self, deployment_id: &str, _repo: RepoId) -> Result<(), DeployerError> {
        lock(&self.cleared).push(deployment_id.into());
        lock(&self.statuses).remove(deployment_id);
        Ok(())
    }

    async fn enqueue(&self, payload: DeployPayload) -> Result<(), DeployerError> {
        lock(&self.enqueued).push(payload);
        Ok(())
    }
}

/// [`ActionsBridge`] from maps: tokens to claims, artifact ids, gated
/// environments and `pull_request_target` runs.
#[derive(Default)]
pub struct MemActions {
    pub tokens: Mutex<HashMap<String, OidcClaims>>,
    pub artifacts: Mutex<HashMap<String, bool>>,
    pub gated_environments: Mutex<Vec<String>>,
    pub pr_target_runs: Mutex<HashMap<String, (String, String)>>,
}

impl ActionsBridge for MemActions {
    async fn validate_oidc(&self, token: Option<&str>, _repo: RepoId) -> Result<OidcClaims, String> {
        let Some(t) = token else { return Err("missing token".into()) };
        lock(&self.tokens).get(t).cloned().ok_or_else(|| "invalid signature".into())
    }

    async fn artifact(&self, _repo: RepoId, artifact_id: &str) -> Option<bool> {
        lock(&self.artifacts).get(artifact_id).copied()
    }

    async fn environment_has_gates(&self, _repo: RepoId, env: Option<&str>) -> Result<bool, EnvironmentError> {
        match env {
            None | Some("") => Err(EnvironmentError::Missing),
            Some(e) if !e.starts_with("EN_") => Err(EnvironmentError::NotEnvironment),
            Some(e) => Ok(lock(&self.gated_environments).iter().any(|g| g == e)),
        }
    }

    async fn pull_request_target(&self, _repo: RepoId, run_id: &str) -> Option<(String, String)> {
        lock(&self.pr_target_runs).get(run_id).cloned()
    }
}
