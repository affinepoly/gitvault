//! SPDX 2.3 JSON documents, as the dependency graph service writes them:
//! `DependencyGraph::SBOM::SPDX::Generator`, `SPDXDocument` and `SPDXPackage`
//! (dependency-graph-api `lib/dependency_graph/sbom/spdx/*.rb`), fed by
//! `SBOM::Generator#get_sbom_data_from_snapshots` and `SBOM::Dependency`.

use serde::Serialize;

use crate::ecosystem::PackageManager;
use crate::license::is_valid_expression;
use crate::purl::PackageUrl;
use crate::snapshot::Manifest;

/// `SBOM::Dependency`.
#[derive(Clone, Debug, PartialEq)]
pub struct SbomDependency {
    pub package_manager: PackageManager,
    pub package_name: String,
    /// The pinned version; `None` when only a range is known.
    pub exact_version: Option<String>,
    /// The serialized requirement set, used when there is no exact version.
    pub version_range: String,
    pub license: Option<String>,
    pub attributions: Option<Vec<String>>,
}

/// What the generator needs about the repository and the run.
#[derive(Clone, Debug, PartialEq)]
pub struct SbomInput {
    /// `owner/name`.
    pub repository_name: String,
    /// The repository license's SPDX id, if any.
    pub repository_license: Option<String>,
    /// `GitVault.url`, such as `https://gitvault.com`.
    pub namespace_base: String,
    pub dependencies: Vec<SbomDependency>,
    /// Snapshot detector names, sorted and unique.
    pub detectors: Vec<String>,
    /// `SecureRandom.hex(8)`: 16 hex characters.
    pub uuid: String,
    /// Unix seconds.
    pub created: i64,
}

/// `SPDXPackage.generate_legal_spdx_id`: only alphanumerics, `-` and `.`.
pub fn legal_spdx_id(name: &str) -> String {
    let legal = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    if name.chars().all(legal) {
        return name.to_owned();
    }
    let mut out = String::new();
    let mut in_bad = false;
    for c in name.chars().filter(|&c| c != '@') {
        if legal(c) {
            out.push(c);
            in_bad = false;
        } else if !in_bad {
            out.push('-');
            in_bad = true;
        }
    }
    out
}

/// `strip_gitvault_license_ref` then `Spdx.valid?`.
fn license_concluded(license: Option<&str>) -> Option<String> {
    let l = license?;
    let l = match l {
        "LicenseRef-gitvault-NOASSERTION" => "NOASSERTION",
        "LicenseRef-gitvault-NONE" => "NONE",
        other => other,
    };
    (l != "NOASSERTION" && is_valid_expression(l)).then(|| l.to_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExternalRef {
    reference_category: &'static str,
    reference_locator: String,
    reference_type: &'static str,
}

/// The document package's external ref has `referenceType` before
/// `referenceLocator` (`spdx_document.rb:91-95`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocExternalRef {
    reference_category: &'static str,
    reference_type: &'static str,
    reference_locator: String,
}

#[derive(Serialize)]
struct Package {
    #[serde(rename = "SPDXID")]
    spdx_id: String,
    name: String,
    #[serde(rename = "versionInfo")]
    version_info: String,
    #[serde(rename = "downloadLocation")]
    download_location: &'static str,
    #[serde(rename = "filesAnalyzed")]
    files_analyzed: bool,
    #[serde(rename = "licenseConcluded", skip_serializing_if = "Option::is_none")]
    license_concluded: Option<String>,
    supplier: &'static str,
    #[serde(rename = "externalRefs")]
    external_refs: Vec<ExternalRef>,
    #[serde(rename = "copyrightText", skip_serializing_if = "Option::is_none")]
    copyright_text: Option<String>,
}

#[derive(Serialize)]
struct DocumentPackage {
    #[serde(rename = "SPDXID")]
    spdx_id: String,
    name: String,
    #[serde(rename = "versionInfo")]
    version_info: &'static str,
    #[serde(rename = "downloadLocation")]
    download_location: String,
    #[serde(rename = "licenseDeclared", skip_serializing_if = "Option::is_none")]
    license_declared: Option<String>,
    #[serde(rename = "filesAnalyzed")]
    files_analyzed: bool,
    supplier: &'static str,
    #[serde(rename = "externalRefs", skip_serializing_if = "Option::is_none")]
    external_refs: Option<Vec<DocExternalRef>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum AnyPackage {
    Doc(DocumentPackage),
    Dep(Package),
}

#[derive(Serialize)]
struct CreationInfo {
    created: String,
    creators: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Relationship {
    relationship_type: &'static str,
    spdx_element_id: String,
    related_spdx_element: String,
}

#[derive(Serialize)]
struct Document {
    #[serde(rename = "SPDXID")]
    spdx_id: &'static str,
    #[serde(rename = "spdxVersion")]
    spdx_version: &'static str,
    #[serde(rename = "creationInfo")]
    creation_info: CreationInfo,
    name: String,
    #[serde(rename = "dataLicense")]
    data_license: &'static str,
    #[serde(rename = "documentDescribes")]
    document_describes: Vec<String>,
    #[serde(rename = "documentNamespace")]
    document_namespace: String,
    packages: Vec<AnyPackage>,
    relationships: Vec<Relationship>,
}

const INEXACT_COMMENT: &str = "Exact versions could not be resolved for some packages. For more information: https://docs.gitvault.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/about-the-dependency-graph#dependencies-included.";

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':').next().unwrap_or(host)
}

/// The SPDX JSON document (`SPDXDocument#generate`), serialized.
pub fn generate_spdx(input: &SbomInput) -> String {
    let base = input.namespace_base.trim_end_matches('/');
    let host = host_of(&input.namespace_base);
    let reverse_host: Vec<&str> = host.split('.').rev().collect();
    let name = format!("{}.{}", reverse_host.join("."), input.repository_name);
    let namespace = format!("{base}/{}/dependency_graph/sbom-{}", input.repository_name, input.uuid);

    // Packages unique by package URL, first one wins.
    let mut deps: Vec<(String, &SbomDependency)> = Vec::new();
    for d in &input.dependencies {
        let purl = PackageUrl::for_package(d.package_manager, &d.package_name, d.exact_version.as_deref()).to_purl();
        if !deps.iter().any(|(p, _)| *p == purl) {
            deps.push((purl, d));
        }
    }

    let doc_pkg = DocumentPackage {
        spdx_id: format!("SPDXRef-{}", legal_spdx_id(&name)),
        name: name.clone(),
        version_info: "",
        download_location: format!("git+{base}/{}", input.repository_name),
        license_declared: input
            .repository_license
            .as_deref()
            .filter(|l| *l != "NOASSERTION" && is_valid_expression(l))
            .map(str::to_owned),
        files_analyzed: false,
        supplier: "NOASSERTION",
        external_refs: (host == "gitvault.com").then(|| {
            vec![DocExternalRef {
                reference_category: "PACKAGE-MANAGER",
                reference_type: "purl",
                reference_locator: format!("pkg:gitvault/{}", input.repository_name),
            }]
        }),
    };
    let doc_id = doc_pkg.spdx_id.clone();

    let packages: Vec<Package> = deps
        .iter()
        .map(|(purl, d)| {
            let pm = d.package_manager.name();
            let mut spdx_id = format!("SPDXRef-{pm}-{}", legal_spdx_id(&d.package_name));
            if let Some(v) = &d.exact_version {
                spdx_id = format!("{spdx_id}-{}", legal_spdx_id(v));
            }
            Package {
                spdx_id,
                name: format!("{pm}:{}", d.package_name),
                version_info: d.exact_version.clone().unwrap_or_else(|| d.version_range.clone()),
                download_location: "NOASSERTION",
                files_analyzed: false,
                license_concluded: license_concluded(d.license.as_deref()),
                supplier: "NOASSERTION",
                external_refs: vec![ExternalRef {
                    reference_category: "PACKAGE-MANAGER",
                    reference_locator: purl.clone(),
                    reference_type: "purl",
                }],
                copyright_text: d.attributions.as_ref().filter(|a| !a.is_empty()).map(|a| a.join(", ")),
            }
        })
        .collect();

    let mut creators = vec!["Tool: GitVault.com-Dependency-Graph".to_owned()];
    creators.extend(input.detectors.iter().map(|d| format!("Tool: {d}")));

    let doc = Document {
        spdx_id: "SPDXRef-DOCUMENT",
        spdx_version: "SPDX-2.3",
        creation_info: CreationInfo {
            created: crate::time::iso8601(input.created),
            creators,
            comment: deps.iter().any(|(_, d)| d.exact_version.is_none()).then_some(INEXACT_COMMENT),
        },
        name,
        data_license: "CC0-1.0",
        document_describes: vec![doc_id.clone()],
        document_namespace: namespace,
        relationships: packages
            .iter()
            .map(|p| Relationship {
                relationship_type: "DEPENDS_ON",
                spdx_element_id: doc_id.clone(),
                related_spdx_element: p.spdx_id.clone(),
            })
            .collect(),
        packages: std::iter::once(AnyPackage::Doc(doc_pkg)).chain(packages.into_iter().map(AnyPackage::Dep)).collect(),
    };
    serde_json::to_string(&doc).expect("SPDX documents serialize")
}

/// `get_sbom_data_from_snapshots`: the dependencies of snapshot manifests
/// (pinned: the package URL version is exact), the sorted unique detector
/// names, and the sorted unique manifest paths. `manifests` pairs each
/// manifest with its snapshot's detector name.
pub fn snapshot_dependencies(manifests: &[(&Manifest, &str)]) -> (Vec<SbomDependency>, Vec<String>, Vec<String>) {
    let mut deps = Vec::new();
    for (m, _) in manifests {
        for p in m.packages() {
            let version = p.purl.version.clone().filter(|v| !v.trim().is_empty());
            deps.push(SbomDependency {
                package_manager: p.purl.package_manager(),
                package_name: p.purl.full_package_name(),
                version_range: version.as_ref().map(|v| format!("= {v}")).unwrap_or_default(),
                exact_version: version,
                license: None,
                attributions: None,
            });
        }
    }
    let mut detectors: Vec<String> = manifests.iter().map(|(_, d)| d.to_string()).collect();
    detectors.sort();
    detectors.dedup();
    let mut paths: Vec<String> = manifests.iter().map(|(m, _)| m.file_path().to_owned()).collect();
    paths.sort();
    paths.dedup();
    (deps, detectors, paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spdx_ids() {
        assert_eq!(legal_spdx_id("@actions/core"), "actions-core");
        assert_eq!(legal_spdx_id("com.gitvault.octo/app"), "com.gitvault.octo-app");
        assert_eq!(legal_spdx_id("a b//c"), "a-b-c");
    }

    #[test]
    fn document_shape() {
        let input = SbomInput {
            repository_name: "octo/app".into(),
            repository_license: Some("MIT".into()),
            namespace_base: "https://gitvault.com".into(),
            dependencies: vec![
                SbomDependency {
                    package_manager: PackageManager::Npm,
                    package_name: "@actions/core".into(),
                    exact_version: Some("1.1.9".into()),
                    version_range: "= 1.1.9".into(),
                    license: Some("LicenseRef-gitvault-NONE".into()),
                    attributions: Some(vec!["(c) A".into(), "(c) B".into()]),
                },
                SbomDependency {
                    package_manager: PackageManager::Rust,
                    package_name: "serde".into(),
                    exact_version: None,
                    version_range: "^1.0".into(),
                    license: Some("Bogus".into()),
                    attributions: None,
                },
            ],
            detectors: vec!["octo-detector".into()],
            uuid: "0123456789abcdef".into(),
            created: 0,
        };
        let doc = generate_spdx(&input);
        assert_eq!(
            doc,
            concat!(
                r#"{"SPDXID":"SPDXRef-DOCUMENT","spdxVersion":"SPDX-2.3","creationInfo":{"created":"1970-01-01T00:00:00Z","#,
                r#""creators":["Tool: GitVault.com-Dependency-Graph","Tool: octo-detector"],"comment":"Exact versions could not be resolved for some packages. For more information: https://docs.gitvault.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/about-the-dependency-graph#dependencies-included."},"#,
                r#""name":"com.gitvault.octo/app","dataLicense":"CC0-1.0","documentDescribes":["SPDXRef-com.gitvault.octo-app"],"#,
                r#""documentNamespace":"https://gitvault.com/octo/app/dependency_graph/sbom-0123456789abcdef","packages":["#,
                r#"{"SPDXID":"SPDXRef-com.gitvault.octo-app","name":"com.gitvault.octo/app","versionInfo":"","downloadLocation":"git+https://gitvault.com/octo/app","licenseDeclared":"MIT","filesAnalyzed":false,"supplier":"NOASSERTION","externalRefs":[{"referenceCategory":"PACKAGE-MANAGER","referenceType":"purl","referenceLocator":"pkg:gitvault/octo/app"}]},"#,
                r#"{"SPDXID":"SPDXRef-npm-actions-core-1.1.9","name":"npm:@actions/core","versionInfo":"1.1.9","downloadLocation":"NOASSERTION","filesAnalyzed":false,"licenseConcluded":"NONE","supplier":"NOASSERTION","externalRefs":[{"referenceCategory":"PACKAGE-MANAGER","referenceLocator":"pkg:npm/%40actions/core@1.1.9","referenceType":"purl"}],"copyrightText":"(c) A, (c) B"},"#,
                r#"{"SPDXID":"SPDXRef-rust-serde","name":"rust:serde","versionInfo":"^1.0","downloadLocation":"NOASSERTION","filesAnalyzed":false,"supplier":"NOASSERTION","externalRefs":[{"referenceCategory":"PACKAGE-MANAGER","referenceLocator":"pkg:cargo/serde","referenceType":"purl"}]}],"#,
                r#""relationships":[{"relationshipType":"DEPENDS_ON","spdxElementId":"SPDXRef-com.gitvault.octo-app","relatedSpdxElement":"SPDXRef-npm-actions-core-1.1.9"},"#,
                r#"{"relationshipType":"DEPENDS_ON","spdxElementId":"SPDXRef-com.gitvault.octo-app","relatedSpdxElement":"SPDXRef-rust-serde"}]}"#
            )
        );
    }
}
