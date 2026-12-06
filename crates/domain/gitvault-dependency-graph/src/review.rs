//! Dependency review: the changes between the dependency graphs of two
//! commits.
//!
//! Legacy asks the dependency graph service for a snapshot diff
//! (`GetSnapshotsDiffResponse`, `proto/twirp/v1/dependency_graph_api.proto:289`),
//! wraps it in `DependencyReview::ReviewSummary`
//! (`packages/security_products/app/models/dependency_review/*.rb`), loads
//! vulnerabilities for the advisory range ids the service returned, sorts,
//! and reshapes it into the API rows (`app/helpers/dependency_review_helper.rb:52`).
//!
//! [`diff_graphs`] computes a [`SnapshotDiff`] from two graphs, for adapters
//! that hold the graphs themselves; [`review`] is the monolith side.

use std::collections::HashMap;

use serde::Serialize;

use crate::ecosystem::PackageManager;
use crate::snapshot::Scope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeType {
    Unknown,
    Added,
    Removed,
    Updated,
}

impl ChangeType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Updated => "updated",
        }
    }
}

/// `ManifestDiff.DependencyDiff`.
#[derive(Clone, Debug, PartialEq)]
pub struct DependencyDiff {
    pub name: String,
    pub base_version: String,
    pub target_version: String,
    pub base_purl: String,
    pub target_purl: String,
    pub change_type: ChangeType,
    pub scope: Scope,
    /// `gitvault_vulnerability_range_ids`: advisory ranges this version is in.
    pub vulnerability_range_ids: Vec<u64>,
    pub license: Option<String>,
    /// Source repository `owner/name`, when known.
    pub repo_nwo: Option<String>,
}

/// `GetSnapshotsDiffResponse.ManifestDiff`.
#[derive(Clone, Debug, PartialEq)]
pub struct ManifestDiff {
    pub package_manager: PackageManager,
    pub file_path: String,
    pub dependencies: Vec<DependencyDiff>,
}

/// `ResponsePageMetadata`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMetadata {
    pub page: u64,
    pub per_page: u64,
    pub first: u64,
    pub last: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapshotDiff {
    pub manifests: Vec<ManifestDiff>,
    pub page_metadata: Option<PageMetadata>,
    pub snapshot_warnings: Vec<String>,
}

/// An advisory affecting a dependency (`DependencyReview::Vulnerability`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vulnerability {
    /// `critical`, `high`, `moderate` or `low`.
    pub severity: String,
    pub advisory_ghsa_id: String,
    pub advisory_summary: String,
    pub vulnerable_version_range: String,
    pub first_patched_version: Option<String>,
}

/// One package of a dependency graph at a commit.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphPackage {
    /// Full package name (`PackageUrl#full_package_name`).
    pub name: String,
    pub version: String,
    pub purl: String,
    pub scope: Scope,
}

/// One manifest of a dependency graph at a commit.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphManifest {
    pub file_path: String,
    pub package_manager: PackageManager,
    pub packages: Vec<GraphPackage>,
}

fn dep(p: &GraphPackage, change: ChangeType, base: Option<&GraphPackage>, target: Option<&GraphPackage>) -> DependencyDiff {
    DependencyDiff {
        name: p.name.clone(),
        base_version: base.map(|b| b.version.clone()).unwrap_or_default(),
        target_version: target.map(|t| t.version.clone()).unwrap_or_default(),
        base_purl: base.map(|b| b.purl.clone()).unwrap_or_default(),
        target_purl: target.map(|t| t.purl.clone()).unwrap_or_default(),
        change_type: change,
        scope: p.scope,
        vulnerability_range_ids: Vec::new(),
        license: None,
        repo_nwo: None,
    }
}

/// The changes from `base` to `head`, by manifest path and package name.
/// With `decompose_updates` (the API's mode) a version change is a removal
/// of the old version and an addition of the new one; otherwise it is one
/// `updated` change. Unchanged manifests are left out. Head manifests come
/// first, in order, then manifests only in the base.
pub fn diff_graphs(base: &[GraphManifest], head: &[GraphManifest], decompose_updates: bool) -> Vec<ManifestDiff> {
    let mut out = Vec::new();
    let empty = |m: &GraphManifest| GraphManifest { packages: Vec::new(), ..m.clone() };
    let pairs = head
        .iter()
        .map(|h| (base.iter().find(|b| b.file_path == h.file_path).cloned().unwrap_or_else(|| empty(h)), h.clone()))
        .chain(base.iter().filter(|b| !head.iter().any(|h| h.file_path == b.file_path)).map(|b| (b.clone(), empty(b))));
    for (b, h) in pairs {
        let mut deps = Vec::new();
        for hp in &h.packages {
            match b.packages.iter().find(|bp| bp.name == hp.name) {
                None => deps.push(dep(hp, ChangeType::Added, None, Some(hp))),
                Some(bp) if bp.version == hp.version => {}
                Some(bp) if decompose_updates => {
                    deps.push(dep(bp, ChangeType::Removed, Some(bp), None));
                    deps.push(dep(hp, ChangeType::Added, None, Some(hp)));
                }
                Some(bp) => deps.push(dep(hp, ChangeType::Updated, Some(bp), Some(hp))),
            }
        }
        for bp in b.packages.iter().filter(|bp| !h.packages.iter().any(|hp| hp.name == bp.name)) {
            deps.push(dep(bp, ChangeType::Removed, Some(bp), None));
        }
        if !deps.is_empty() {
            out.push(ManifestDiff { package_manager: h.package_manager, file_path: h.file_path.clone(), dependencies: deps });
        }
    }
    out
}

/// The advisory range ids to look up: added and updated dependencies, and
/// removed ones too with `decompose_updates` (`review_summary.rb:59-61`).
pub fn range_ids(diff: &SnapshotDiff, decompose_updates: bool) -> Vec<u64> {
    let mut ids = Vec::new();
    for d in diff.manifests.iter().flat_map(|m| &m.dependencies) {
        let checked = match d.change_type {
            ChangeType::Added | ChangeType::Updated => true,
            ChangeType::Removed => decompose_updates,
            ChangeType::Unknown => false,
        };
        if checked {
            for id in &d.vulnerability_range_ids {
                if !ids.contains(id) {
                    ids.push(*id);
                }
            }
        }
    }
    ids
}

/// An advisory as the API shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReviewVulnerability {
    pub severity: String,
    pub advisory_ghsa_id: String,
    pub advisory_summary: String,
    pub advisory_url: String,
}

/// One row of `dependency-graph/diff-range`, fields in the legacy order
/// (`dependency_review_helper.rb:58-69`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReviewChange {
    pub change_type: &'static str,
    pub manifest: String,
    pub ecosystem: &'static str,
    pub name: String,
    pub version: Option<String>,
    pub package_url: Option<String>,
    pub license: Option<String>,
    pub source_repository_url: Option<String>,
    pub scope: &'static str,
    pub vulnerabilities: Vec<ReviewVulnerability>,
}

/// `Dependency#todo_cleanup_version`: strip, drop one leading `=`, strip.
fn cleanup_version(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix('=').unwrap_or(v).trim().to_owned()
}

fn severity_weight(s: &str) -> u8 {
    match s {
        "critical" => 0,
        "high" => 1,
        "moderate" => 2,
        _ => 3,
    }
}

fn change_weight(c: ChangeType) -> u8 {
    match c {
        ChangeType::Added => 0,
        ChangeType::Updated => 1,
        _ => 2,
    }
}

/// Join like Ruby `URI.join(base, path)` for a host-root base.
fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

/// The monolith side of a review: attach vulnerabilities, sort each
/// manifest's dependencies (vulnerable first by change type then highest
/// severity, then added, updated, removed, each by name;
/// `manifest.rb:32-69`), and reshape into API rows. `web_base` is
/// `GitVault.url`, for source repository and advisory links.
pub fn review(diff: &SnapshotDiff, vulnerabilities: &HashMap<u64, Vulnerability>, decompose_updates: bool, web_base: &str) -> Vec<ReviewChange> {
    let mut rows = Vec::new();
    for m in &diff.manifests {
        struct D<'a> {
            d: &'a DependencyDiff,
            vulns: Vec<&'a Vulnerability>,
        }
        let checked = |c: ChangeType| matches!(c, ChangeType::Added | ChangeType::Updated) || (c == ChangeType::Removed && decompose_updates);
        let deps: Vec<D> = m
            .dependencies
            .iter()
            .map(|d| {
                let mut vulns: Vec<&Vulnerability> = if checked(d.change_type) {
                    d.vulnerability_range_ids.iter().filter_map(|id| vulnerabilities.get(id)).collect()
                } else {
                    Vec::new()
                };
                vulns.sort_by_key(|v| severity_weight(&v.severity));
                D { d, vulns }
            })
            .collect();
        let by_name = |list: &mut Vec<&D>| list.sort_by(|a, b| a.d.name.cmp(&b.d.name));
        let mut vulnerable: Vec<&D> = deps.iter().filter(|d| !d.vulns.is_empty()).collect();
        by_name(&mut vulnerable);
        vulnerable.sort_by_key(|d| change_weight(d.d.change_type));
        vulnerable.sort_by_key(|d| d.vulns.iter().map(|v| severity_weight(&v.severity)).min().unwrap_or(3));
        let mut ordered = vulnerable;
        for change in [ChangeType::Added, ChangeType::Updated, ChangeType::Removed] {
            let mut group: Vec<&D> = deps.iter().filter(|d| d.vulns.is_empty() && d.d.change_type == change).collect();
            by_name(&mut group);
            ordered.extend(group);
        }
        for D { d, vulns } in ordered {
            let version = if d.target_version.is_empty() { &d.base_version } else { &d.target_version };
            let purl = if d.target_purl.is_empty() { &d.base_purl } else { &d.target_purl };
            rows.push(ReviewChange {
                change_type: d.change_type.as_str(),
                manifest: m.file_path.clone(),
                ecosystem: m.package_manager.review_ecosystem(),
                name: d.name.clone(),
                version: Some(cleanup_version(version)),
                package_url: Some(purl.clone()),
                license: d.license.clone().filter(|l| !l.trim().is_empty() && l != "NOASSERTION"),
                source_repository_url: d.repo_nwo.as_deref().filter(|n| !n.trim().is_empty()).map(|n| join_url(web_base, n)),
                scope: d.scope.as_str(),
                vulnerabilities: vulns
                    .iter()
                    .map(|v| ReviewVulnerability {
                        severity: v.severity.clone(),
                        advisory_ghsa_id: v.advisory_ghsa_id.clone(),
                        advisory_summary: v.advisory_summary.clone(),
                        advisory_url: join_url(web_base, &format!("advisories/{}", v.advisory_ghsa_id)),
                    })
                    .collect(),
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, v: &str) -> GraphPackage {
        GraphPackage { name: name.into(), version: v.into(), purl: format!("pkg:npm/{name}@{v}"), scope: Scope::Runtime }
    }

    fn manifest(path: &str, pkgs: Vec<GraphPackage>) -> GraphManifest {
        GraphManifest { file_path: path.into(), package_manager: PackageManager::Npm, packages: pkgs }
    }

    #[test]
    fn diffs_and_decomposes_updates() {
        let base = [manifest("a/package-lock.json", vec![pkg("left", "1"), pkg("same", "1"), pkg("bump", "1")])];
        let head = [manifest("a/package-lock.json", vec![pkg("same", "1"), pkg("bump", "2"), pkg("new", "1")])];
        let d = diff_graphs(&base, &head, true);
        let got: Vec<_> = d[0].dependencies.iter().map(|x| (x.change_type, x.name.as_str())).collect();
        assert_eq!(
            got,
            [(ChangeType::Removed, "bump"), (ChangeType::Added, "bump"), (ChangeType::Added, "new"), (ChangeType::Removed, "left")]
        );
        assert_eq!(diff_graphs(&base, &head, false)[0].dependencies[0].change_type, ChangeType::Updated);
        assert!(diff_graphs(&base, &base, true).is_empty());
    }

    #[test]
    fn review_sorts_vulnerable_first() {
        let base = [manifest("package-lock.json", vec![pkg("old", "=1.0 ")])];
        let head = [manifest("package-lock.json", vec![pkg("zeta", "1"), pkg("alpha", "1"), pkg("bad", "1")])];
        let mut diff = SnapshotDiff { manifests: diff_graphs(&base, &head, true), ..SnapshotDiff::default() };
        for d in &mut diff.manifests[0].dependencies {
            if d.name == "bad" {
                d.vulnerability_range_ids = vec![7];
                d.license = Some("NOASSERTION".into());
                d.repo_nwo = Some("octo/bad".into());
            }
            if d.name == "alpha" {
                d.license = Some("MIT".into());
            }
        }
        assert_eq!(range_ids(&diff, true), vec![7]);
        let vulns = HashMap::from([(
            7,
            Vulnerability {
                severity: "high".into(),
                advisory_ghsa_id: "GHSA-xxxx-yyyy-zzzz".into(),
                advisory_summary: "Bad".into(),
                vulnerable_version_range: "< 2".into(),
                first_patched_version: Some("2".into()),
            },
        )]);
        let rows = review(&diff, &vulns, true, "https://gitvault.example/");
        let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["bad", "alpha", "zeta", "old"]);
        assert_eq!(rows[0].vulnerabilities[0].advisory_url, "https://gitvault.example/advisories/GHSA-xxxx-yyyy-zzzz");
        assert_eq!(rows[0].source_repository_url.as_deref(), Some("https://gitvault.example/octo/bad"));
        assert_eq!(rows[0].license, None);
        assert_eq!(rows[1].license.as_deref(), Some("MIT"));
        assert_eq!(rows[3].version.as_deref(), Some("1.0"));
        assert_eq!(rows[3].change_type, "removed");
    }
}
