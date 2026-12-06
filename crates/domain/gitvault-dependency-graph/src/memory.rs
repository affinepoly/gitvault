//! In-memory adapters for every port: a snapshot store that answers
//! creates, reads, diffs and SBOMs from the submissions it holds, package
//! metadata and advisories as plain tables, and static manifests (what the
//! manifest parser would have produced) keyed by commit and path.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::ecosystem::PackageManager;
use crate::manifest_path;
use crate::ports::*;
use crate::review::{diff_graphs, ChangeType, GraphManifest, GraphPackage, PageMetadata, SnapshotDiff, Vulnerability};
use crate::sbom::{generate_spdx, snapshot_dependencies, SbomDependency, SbomInput};
use crate::snapshot::{parse_submission, Manifest, Submission};

/// The message the snapshots service returns for an accepted submission
/// (`components/examples/dependency-graph-create-snapshot-success.yaml`).
pub const SUCCESS_MESSAGE: &str = "Dependency results for the repo have been successfully updated.";

#[derive(Clone, Debug)]
pub struct StoredSnapshot {
    pub id: u64,
    pub repository_id: u64,
    pub created_at: i64,
    pub submission: Submission,
    pub payload: String,
}

/// Package metadata tables, keyed by (purl type, full package name, version).
#[derive(Default)]
pub struct MemPackageMetadata {
    pub licenses: Mutex<HashMap<(String, String, String), String>>,
    pub attributions: Mutex<HashMap<(String, String, String), Vec<String>>>,
    pub ranges: Mutex<HashMap<(String, String, String), Vec<u64>>>,
    pub repos: Mutex<HashMap<(String, String), String>>,
}

fn key(t: &str, n: &str, v: &str) -> (String, String, String) {
    (t.to_owned(), n.to_owned(), v.to_owned())
}

impl MemPackageMetadata {
    pub fn set_license(&self, t: &str, n: &str, v: &str, license: &str) {
        self.licenses.lock().unwrap().insert(key(t, n, v), license.to_owned());
    }
    pub fn set_ranges(&self, t: &str, n: &str, v: &str, ids: Vec<u64>) {
        self.ranges.lock().unwrap().insert(key(t, n, v), ids);
    }
    pub fn set_attributions(&self, t: &str, n: &str, v: &str, a: Vec<String>) {
        self.attributions.lock().unwrap().insert(key(t, n, v), a);
    }
    pub fn set_repo(&self, t: &str, n: &str, nwo: &str) {
        self.repos.lock().unwrap().insert((t.to_owned(), n.to_owned()), nwo.to_owned());
    }
}

impl PackageMetadata for MemPackageMetadata {
    fn license(&self, t: &str, n: &str, v: &str) -> Option<String> {
        self.licenses.lock().unwrap().get(&key(t, n, v)).cloned()
    }
    fn attributions(&self, t: &str, n: &str, v: &str) -> Option<Vec<String>> {
        self.attributions.lock().unwrap().get(&key(t, n, v)).cloned()
    }
    fn vulnerability_range_ids(&self, t: &str, n: &str, v: &str) -> Vec<u64> {
        self.ranges.lock().unwrap().get(&key(t, n, v)).cloned().unwrap_or_default()
    }
    fn repo_nwo(&self, t: &str, n: &str) -> Option<String> {
        self.repos.lock().unwrap().get(&(t.to_owned(), n.to_owned())).cloned()
    }
}

/// Advisories by range id.
#[derive(Default)]
pub struct MemVulnerabilities {
    pub by_range: Mutex<HashMap<u64, Vulnerability>>,
}

impl VulnerabilitySource for MemVulnerabilities {
    async fn for_range_ids(&self, ids: &[u64], _include_innersource: bool) -> HashMap<u64, Vulnerability> {
        let all = self.by_range.lock().unwrap();
        ids.iter().filter_map(|id| all.get(id).map(|v| (*id, v.clone()))).collect()
    }
}

/// The snapshot store, diff and SBOM services over held submissions.
#[derive(Default)]
pub struct MemGraph {
    pub snapshots: Mutex<Vec<StoredSnapshot>>,
    next_id: AtomicU64,
    sbom_seq: AtomicU64,
    clock: AtomicI64,
    pub metadata: MemPackageMetadata,
    /// Static manifests: (commit sha, path) → parsed manifest.
    pub manifests: Mutex<HashMap<(String, String), GraphManifest>>,
    /// When set, every service call fails with it.
    pub failure: Mutex<Option<ServiceError>>,
    /// When set, SBOM generation fails with it.
    pub sbom_failure: Mutex<Option<SbomError>>,
    /// `GitVault.url`, the SBOM namespace base.
    pub namespace_base: Mutex<String>,
}

impl MemGraph {
    pub fn new(now: i64, namespace_base: &str) -> Self {
        let g = Self::default();
        g.clock.store(now, Ordering::SeqCst);
        g.next_id.store(1, Ordering::SeqCst);
        *g.namespace_base.lock().unwrap() = namespace_base.to_owned();
        g
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    pub fn add_manifest(&self, sha: &str, m: GraphManifest) {
        self.manifests.lock().unwrap().insert((sha.to_owned(), m.file_path.clone()), m);
    }

    fn fail(&self) -> Result<(), ServiceError> {
        match self.failure.lock().unwrap().clone() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// The latest submission per (job correlator, detector name), optionally
    /// only those for one commit.
    fn current(&self, repo: u64, sha: Option<&str>) -> Vec<StoredSnapshot> {
        let all = self.snapshots.lock().unwrap();
        let mut latest: Vec<StoredSnapshot> = Vec::new();
        for s in all.iter().filter(|s| s.repository_id == repo && sha.is_none_or(|x| s.submission.sha == x)) {
            let k = (&s.submission.job.correlator, &s.submission.detector.name);
            match latest.iter_mut().find(|e| (&e.submission.job.correlator, &e.submission.detector.name) == k) {
                Some(e) => *e = s.clone(),
                None => latest.push(s.clone()),
            }
        }
        latest
    }

    fn graph_manifest(m: &Manifest) -> GraphManifest {
        let packages: Vec<GraphPackage> = m
            .packages()
            .into_iter()
            .map(|p| GraphPackage {
                name: p.purl.full_package_name(),
                version: p.purl.version.clone().unwrap_or_default(),
                purl: p.raw_purl.clone(),
                scope: p.scope,
            })
            .collect();
        let pm = manifest_path::package_manager(m.file_path())
            .or_else(|| m.packages().first().map(|p| p.purl.package_manager()))
            .unwrap_or(PackageManager::Unknown);
        GraphManifest { file_path: m.file_path().to_owned(), package_manager: pm, packages }
    }

    fn side(&self, repo: u64, sha: &str, files: &[ManifestBlob], snapshots: bool) -> Vec<GraphManifest> {
        let parsed = self.manifests.lock().unwrap();
        let mut out: Vec<GraphManifest> =
            files.iter().filter_map(|f| parsed.get(&(sha.to_owned(), f.path.clone())).cloned()).collect();
        if snapshots {
            for s in self.current(repo, Some(sha)) {
                out.extend(s.submission.manifests.iter().map(Self::graph_manifest));
            }
        }
        out
    }
}

impl SnapshotService for MemGraph {
    async fn create(&self, repo: &RepoRef, payload: SubmissionPayload) -> Result<CreatedSnapshot, ServiceError> {
        self.fail()?;
        let (submission, raw) = match payload {
            SubmissionPayload::Parsed(s) => (*s, None),
            SubmissionPayload::Raw(body) => {
                let s = parse_submission(&body).map_err(|e| ServiceError::Malformed(e.message()))?;
                (s, Some(String::from_utf8_lossy(&body).into_owned()))
            }
        };
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let created_at = self.clock.load(Ordering::SeqCst);
        let payload = raw.unwrap_or_else(|| submission_json(&submission));
        self.snapshots.lock().unwrap().push(StoredSnapshot { id, repository_id: repo.id, created_at, submission, payload });
        Ok(CreatedSnapshot { id, created_at: Some(created_at), result: "SUCCESS".into(), message: SUCCESS_MESSAGE.into() })
    }

    async fn get(&self, repo: &RepoRef, snapshot_id: u64) -> Result<SnapshotRecord, ServiceError> {
        self.fail()?;
        let all = self.snapshots.lock().unwrap();
        let s = all.iter().find(|s| s.repository_id == repo.id && s.id == snapshot_id).ok_or(ServiceError::NotFound)?;
        Ok(SnapshotRecord { snapshot_id: s.id, repository_id: s.repository_id, payload: s.payload.clone() })
    }
}

/// The submission as JSON, keys in schema order.
pub fn submission_json(s: &Submission) -> String {
    use serde_json::{json, Map, Value};
    let meta = |m: &[(String, crate::json::Json)]| Value::Object(m.iter().map(|(k, v)| (k.clone(), v.to_value())).collect::<Map<_, _>>());
    let manifests: Map<String, Value> = s
        .manifests
        .iter()
        .map(|m| {
            let resolved: Map<String, Value> = m
                .resolved
                .iter()
                .map(|d| {
                    let mut o = Map::new();
                    if let Some(p) = &d.package_url {
                        o.insert("package_url".into(), p.clone().into());
                    }
                    if !d.metadata.is_empty() {
                        o.insert("metadata".into(), meta(&d.metadata));
                    }
                    if let Some(r) = d.relationship {
                        o.insert("relationship".into(), r.as_str().into());
                    }
                    if let Some(sc) = d.scope {
                        o.insert("scope".into(), sc.as_str().into());
                    }
                    if !d.dependencies.is_empty() {
                        o.insert("dependencies".into(), d.dependencies.clone().into());
                    }
                    (d.key.clone(), Value::Object(o))
                })
                .collect();
            let mut o = Map::new();
            o.insert("name".into(), m.name.clone().into());
            if let Some(loc) = &m.source_location {
                o.insert("file".into(), json!({ "source_location": loc }));
            }
            if !m.metadata.is_empty() {
                o.insert("metadata".into(), meta(&m.metadata));
            }
            o.insert("resolved".into(), Value::Object(resolved));
            (m.key.clone(), Value::Object(o))
        })
        .collect();
    let mut job = json!({ "id": s.job.id, "correlator": s.job.correlator });
    if let Some(u) = &s.job.html_url {
        job["html_url"] = u.clone().into();
    }
    json!({
        "version": s.version,
        "job": job,
        "sha": s.sha,
        "ref": s.git_ref,
        "detector": { "name": s.detector.name, "version": s.detector.version, "url": s.detector.url },
        "metadata": meta(&s.metadata),
        "manifests": manifests,
        "scanned": s.scanned,
    })
    .to_string()
}

impl DiffSource for MemGraph {
    async fn diff(&self, req: &DiffRequest) -> Result<SnapshotDiff, ServiceError> {
        self.fail()?;
        let head_repo = req.target_repository_id.unwrap_or(req.repo.id);
        let base = self.side(req.repo.id, &req.base_sha, &req.base_files, req.include_dependency_snapshots);
        let head = self.side(head_repo, &req.target_sha, &req.target_files, req.include_dependency_snapshots);
        let mut manifests = diff_graphs(&base, &head, req.decompose_updates);
        for m in &mut manifests {
            let t = m.package_manager.purl_type();
            for d in &mut m.dependencies {
                let v = if d.change_type == ChangeType::Removed { d.base_version.clone() } else { d.target_version.clone() };
                d.license = self.metadata.license(t, &d.name, &v);
                d.vulnerability_range_ids = self.metadata.vulnerability_range_ids(t, &d.name, &v);
                d.repo_nwo = self.metadata.repo_nwo(t, &d.name);
            }
        }
        let mut page_metadata = None;
        if let Some(page) = req.page {
            let per_page = req.per_page.unwrap_or(1000).max(1);
            let last = (manifests.len() as u64).div_ceil(per_page).max(1);
            let start = ((page - 1) * per_page) as usize;
            manifests = manifests.into_iter().skip(start).take(per_page as usize).collect();
            page_metadata = Some(PageMetadata { page, per_page, first: 1, last });
        }
        Ok(SnapshotDiff { manifests, page_metadata, snapshot_warnings: Vec::new() })
    }
}

impl SbomSource for MemGraph {
    async fn sbom(&self, req: &SbomRequest) -> Result<SbomFile, SbomError> {
        if let Some(e) = self.sbom_failure.lock().unwrap().clone() {
            return Err(e);
        }
        let current = self.current(req.repo.id, None);
        let pairs: Vec<(&Manifest, &str)> = current
            .iter()
            .flat_map(|s| s.submission.manifests.iter().map(move |m| (m, s.submission.detector.name.as_str())))
            .collect();
        let (mut snapshot_deps, detectors, paths) = snapshot_dependencies(&pairs);
        // Static manifests at the default branch head, minus the paths snapshots cover.
        let mut deps: Vec<SbomDependency> = Vec::new();
        if let Some(oid) = &req.default_oid {
            let parsed = self.manifests.lock().unwrap();
            let mut ms: Vec<&GraphManifest> =
                parsed.iter().filter(|((sha, path), _)| sha == oid && !paths.contains(path)).map(|(_, m)| m).collect();
            ms.sort_by(|a, b| a.file_path.cmp(&b.file_path));
            for m in ms {
                for p in &m.packages {
                    let exact = (!p.version.is_empty()).then(|| p.version.clone());
                    deps.push(SbomDependency {
                        package_manager: m.package_manager,
                        package_name: p.name.clone(),
                        version_range: exact.as_ref().map(|v| format!("= {v}")).unwrap_or_default(),
                        exact_version: exact,
                        license: None,
                        attributions: None,
                    });
                }
            }
        }
        deps.append(&mut snapshot_deps);
        for d in &mut deps {
            if let Some(v) = &d.exact_version {
                let t = d.package_manager.purl_type();
                d.license = self.metadata.license(t, &d.package_name, v);
                d.attributions = self.metadata.attributions(t, &d.package_name, v);
            }
        }
        let seq = self.sbom_seq.fetch_add(1, Ordering::SeqCst);
        let contents = generate_spdx(&SbomInput {
            repository_name: req.repo.nwo.clone(),
            repository_license: req.license.clone(),
            namespace_base: self.namespace_base.lock().unwrap().clone(),
            dependencies: deps,
            detectors,
            uuid: format!("{seq:016x}"),
            created: self.clock.load(Ordering::SeqCst),
        });
        let (owner, name) = req.repo.nwo.split_once('/').unwrap_or(("", &req.repo.nwo));
        Ok(SbomFile {
            filename: format!("{name}_{owner}_{}.json", req.default_oid.clone().unwrap_or_default()),
            contents,
        })
    }
}
