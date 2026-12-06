use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_dependency_graph::memory::MemDependencyGraph;
use gitvault_api_dependency_graph::{routes, Comparison, FileDelta, GraphSettings, RepoGraphFacts};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_dependency_graph::ecosystem::PackageManager;
use gitvault_dependency_graph::ports::{SbomError, ServiceError};
use gitvault_dependency_graph::review::{GraphManifest, GraphPackage, Vulnerability};
use gitvault_dependency_graph::snapshot::Scope;

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemDependencyGraph<Api>;

const MONA: u64 = 1;
const READER: u64 = 2;
const T0: i64 = 1_700_000_000;
const DOCS: &str = "https://docs.example.com";
const SHA: &str = "ce587453ced02b1526dfb4cb910479d431683101";

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

#[derive(Debug)]
struct Kind(CredentialKind);
impl CredentialGrant for Kind {
    fn kind(&self) -> CredentialKind {
        self.0
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

fn setup_with(settings: GraphSettings) -> (Arc<B>, Router) {
    let api = Api {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: MemGrants::default(),
        authn: MemTokens::default(),
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.example.com".into(), docs_base: DOCS.into() },
    };
    api.authn.insert("mona", MONA);
    api.authn.insert("reader", READER);
    api.authn.insert_principal("fg", Principal::with_grant(MONA, Arc::new(Kind(CredentialKind::FineGrainedToken))));
    for (id, name) in [(10, "app"), (11, "secret"), (12, "off")] {
        api.directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
        api.authz.grant(MONA, Action::WriteRef, repo(id));
    }
    api.authz.make_public(repo(10));
    api.authz.grant(READER, Action::ReadRefs, repo(11));
    let b = Arc::new(MemDependencyGraph::new(Arc::new(api), T0, settings));
    for id in [10, 11] {
        b.set_facts(
            repo(id),
            RepoGraphFacts {
                dependency_graph_enabled: true,
                dependency_review_enabled: true,
                public: id == 10,
                owner_id: 7,
                license: Some("MIT".into()),
                default_oid: Some(SHA.into()),
            },
        );
    }
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

fn setup() -> (Arc<B>, Router) {
    setup_with(GraphSettings { web_base: "https://gitvault.com".into(), ..GraphSettings::default() })
}

struct Res {
    status: u16,
    headers: HeaderMap,
    text: String,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

async fn call(r: &Router, method: &str, uri: &str, token: Option<&str>, body: &str) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = r.clone().oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res { status, headers, text: String::from_utf8(bytes.to_vec()).unwrap() }
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string()})
}

fn submission(sha: &str, correlator: &str, packages: &[(&str, &str)]) -> String {
    let resolved: serde_json::Map<String, Value> = packages
        .iter()
        .map(|(name, purl)| (name.to_string(), json!({"package_url": purl, "relationship": "direct", "scope": "runtime"})))
        .collect();
    json!({
        "version": 0,
        "sha": sha,
        "ref": "refs/heads/main",
        "job": {"correlator": correlator, "id": "run-1"},
        "detector": {"name": "octo-detector", "version": "0.0.1", "url": "https://example.com/detector"},
        "scanned": "2022-06-14T20:25:00Z",
        "manifests": {"package-lock.json": {"name": "package-lock.json", "file": {"source_location": "src/package-lock.json"}, "resolved": resolved}}
    })
    .to_string()
}

const SNAP: &str = "/repositories/11/dependency-graph/snapshots";

#[tokio::test]
async fn create_and_get_snapshot() {
    let (_b, r) = setup();
    let body = submission(SHA, "wf_job", &[("tunnel", "pkg:/npm/tunnel@0.0.6")]);
    let res = call(&r, "POST", SNAP, Some("mona"), &body).await;
    assert_eq!(res.status, 201);
    assert_eq!(
        res.text,
        r#"{"id":1,"created_at":"2023-11-14T22:13:20Z","result":"SUCCESS","message":"Dependency results for the repo have been successfully updated."}"#
    );

    let res = call(&r, "GET", &format!("{SNAP}/1"), Some("reader"), "").await;
    assert_eq!(res.status, 200);
    // The stored submission comes back as submitted.
    assert_eq!(res.text, format!(r#"{{"snapshot_id":1,"repository_id":11,"snapshot":{body}}}"#));
    assert_eq!(res.json()["snapshot"]["manifests"]["package-lock.json"]["resolved"]["tunnel"]["package_url"], "pkg:/npm/tunnel@0.0.6");

    let res = call(&r, "GET", &format!("{SNAP}/99"), Some("reader"), "").await;
    assert_eq!((res.status, res.json()), (404, err(404, "Resource was not found")));
    // `to_i` of a non-numeric id is 0.
    assert_eq!(call(&r, "GET", &format!("{SNAP}/abc"), Some("reader"), "").await.status, 404);
}

#[tokio::test]
async fn create_validation_errors() {
    let (_b, r) = setup();
    let res = call(&r, "POST", SNAP, Some("mona"), "{").await;
    assert_eq!((res.status, res.json()), (400, err(400, "Problems parsing JSON")));
    let res = call(&r, "POST", SNAP, Some("mona"), r#"{"version":0,"sha":"short","ref":"main","extra":1}"#).await;
    assert_eq!(
        (res.status, res.json()),
        (
            422,
            err(
                422,
                "Invalid request.\n\n\
                 Invalid property /sha: At least 40 characters are allowed; 5 were supplied.\n\
                 Invalid property /ref: main does not match `/^refs\\//`.\n\
                 Invalid input: object is missing required keys: detector, job, scanned.\n\
                 Invalid input: \"extra\" is not a permitted key."
            )
        )
    );
}

#[tokio::test]
async fn create_access_and_enablement() {
    let (b, r) = setup();
    let body = submission(SHA, "c", &[]);
    assert_eq!(call(&r, "POST", SNAP, Some("reader"), &body).await.json(), err(404, "Not Found"));
    let res = call(&r, "POST", SNAP, Some("fg"), &body).await;
    assert_eq!((res.status, res.json()), (403, err(403, "Resource not accessible by personal access token")));
    assert_eq!(call(&r, "POST", "/repositories/10/dependency-graph/snapshots", None, &body).await.status, 404);
    assert_eq!(call(&r, "POST", "/repositories/999/dependency-graph/snapshots", Some("mona"), &body).await.status, 404);

    // Access is checked before enablement, which is checked before the body.
    let res = call(&r, "POST", "/repositories/12/dependency-graph/snapshots", Some("mona"), "{").await;
    assert_eq!(
        res.json(),
        json!({
            "message": "The Dependency graph is disabled for this repository. Please enable it before submitting snapshots.",
            "documentation_url": format!("{DOCS}/code-security/supply-chain-security/understanding-your-software-supply-chain/configuring-the-dependency-graph"),
            "status": "404"
        })
    );
    assert_eq!(call(&r, "GET", "/repositories/12/dependency-graph/snapshots/1", Some("mona"), "").await.json(), err(404, "Not Found"));

    *b.graph.failure.lock().unwrap() = Some(ServiceError::Malformed("Invalid manifest".into()));
    assert_eq!(call(&r, "POST", SNAP, Some("mona"), &body).await.json(), err(422, "Invalid manifest"));
    *b.graph.failure.lock().unwrap() = Some(ServiceError::Timeout);
    assert_eq!(
        call(&r, "POST", SNAP, Some("mona"), &body).await.json(),
        err(500, "An error occurred while processing your request. Please try again later.")
    );
}

#[tokio::test]
async fn snapshots_disabled_on_enterprise_without_env() {
    let (_b, r) = setup_with(GraphSettings { enterprise: true, ..GraphSettings::default() });
    let res = call(&r, "POST", SNAP, Some("mona"), &submission(SHA, "c", &[])).await;
    assert_eq!(res.status, 404);
}

#[tokio::test]
async fn raw_payload_mode_skips_monolith_validation() {
    let (_b, r) = setup_with(GraphSettings { no_monolith_parsing: true, ..GraphSettings::default() });
    // The snapshots service validates instead, and its errors are 422s.
    let res = call(&r, "POST", SNAP, Some("mona"), "{}").await;
    assert_eq!(res.status, 422);
    assert!(res.json()["message"].as_str().unwrap().starts_with("Invalid request.\n\nInvalid input: object is missing"));
    assert_eq!(call(&r, "POST", SNAP, Some("mona"), &submission(SHA, "c", &[])).await.status, 201);
}

#[tokio::test]
async fn export_sbom() {
    let (b, r) = setup();
    b.graph.metadata.set_license("npm", "@actions/core", "1.1.9", "MIT");
    let body = submission(SHA, "c", &[("@actions/core", "pkg:/npm/%40actions/core@1.1.9"), ("loose", "pkg:npm/loose")]);
    assert_eq!(call(&r, "POST", "/repositories/10/dependency-graph/snapshots", Some("mona"), &body).await.status, 201);

    let res = call(&r, "GET", "/repositories/10/dependency-graph/sbom", None, "").await;
    assert_eq!(res.status, 200);
    assert!(res.text.starts_with(r#"{"sbom":{"SPDXID":"SPDXRef-DOCUMENT","spdxVersion":"SPDX-2.3","creationInfo":{"#));
    let sbom = &res.json()["sbom"];
    assert_eq!(sbom["name"], "com.gitvault.octo/app");
    assert_eq!(sbom["creationInfo"]["creators"], json!(["Tool: GitVault.com-Dependency-Graph", "Tool: octo-detector"]));
    assert_eq!(sbom["documentNamespace"], "https://gitvault.com/octo/app/dependency_graph/sbom-0000000000000000");
    let pkgs = sbom["packages"].as_array().unwrap();
    assert_eq!(pkgs.len(), 3);
    assert_eq!(pkgs[0]["licenseDeclared"], "MIT");
    assert_eq!(pkgs[1]["SPDXID"], "SPDXRef-npm-actions-core-1.1.9");
    assert_eq!(pkgs[1]["licenseConcluded"], "MIT");
    assert_eq!(pkgs[2]["name"], "npm:loose");
    assert_eq!(sbom["relationships"].as_array().unwrap().len(), 2);
    assert_eq!(res.headers["deprecation"], "Tue, 12 May 2026 00:00:00 GMT");
    assert_eq!(res.headers["sunset"], "Fri, 13 Nov 2026 00:00:00 GMT");
    assert_eq!(
        res.headers["link"],
        "<https://gitvault.blog/changelog/2026-05-12-synchronous-sbom-api-deprecated>; rel=\"deprecation\"; type=\"text/html\", \
         <https://api.example.com/repos/octo/app/dependency-graph/sbom/generate-report>; rel=\"alternate\""
    );

    assert_eq!(call(&r, "GET", "/repositories/11/dependency-graph/sbom", None, "").await.json(), err(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/repositories/12/dependency-graph/sbom", Some("mona"), "").await.status, 404);
    *b.graph.sbom_failure.lock().unwrap() = Some(SbomError::Timeout("Could not generate SBOM in time. Please try again.".into()));
    assert_eq!(
        call(&r, "GET", "/repositories/11/dependency-graph/sbom", Some("reader"), "").await.json(),
        err(500, "Could not generate SBOM in time. Please try again.")
    );
}

const BASE: &str = "1111111111111111111111111111111111111111";
const HEAD: &str = "2222222222222222222222222222222222222222";
const MB: &str = "3333333333333333333333333333333333333333";

fn pkg(name: &str, v: &str) -> GraphPackage {
    GraphPackage { name: name.into(), version: v.into(), purl: format!("pkg:npm/{name}@{v}"), scope: Scope::Runtime }
}

fn review_setup() -> (Arc<B>, Router) {
    let (b, r) = setup();
    b.git.add_comparison(repo(11), "main", "feature", Comparison { base_sha: BASE.into(), head_sha: HEAD.into(), merge_base: Some(MB.into()) });
    b.git.add_deltas(
        repo(11),
        MB,
        HEAD,
        vec![
            FileDelta { status: 'M', old_path: "package-lock.json".into(), old_oid: "a".into(), new_path: "package-lock.json".into(), new_oid: "b".into() },
            FileDelta { status: 'M', old_path: "README.md".into(), old_oid: "c".into(), new_path: "README.md".into(), new_oid: "d".into() },
        ],
    );
    let m = |pkgs| GraphManifest { file_path: "package-lock.json".into(), package_manager: PackageManager::Npm, packages: pkgs };
    b.graph.add_manifest(MB, m(vec![pkg("lodash", "4.17.20"), pkg("gone", "1.0.0")]));
    b.graph.add_manifest(HEAD, m(vec![pkg("lodash", "4.17.21"), pkg("left-pad", "1.3.0")]));
    b.graph.metadata.set_ranges("npm", "lodash", "4.17.20", vec![5]);
    b.graph.metadata.set_license("npm", "left-pad", "1.3.0", "WTFPL");
    b.graph.metadata.set_repo("npm", "lodash", "lodash/lodash");
    b.vulnerabilities.by_range.lock().unwrap().insert(
        5,
        Vulnerability {
            severity: "high".into(),
            advisory_ghsa_id: "GHSA-35jh-r3h4-6jhm".into(),
            advisory_summary: "Command Injection in lodash".into(),
            vulnerable_version_range: "< 4.17.21".into(),
            first_patched_version: Some("4.17.21".into()),
        },
    );
    (b, r)
}

const CMP: &str = "/repositories/11/dependency-graph/compare/main...feature";

#[tokio::test]
async fn dependency_review_rows() {
    let (_b, r) = review_setup();
    let res = call(&r, "GET", CMP, Some("reader"), "").await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.json(),
        json!([
            {"change_type": "removed", "manifest": "package-lock.json", "ecosystem": "npm", "name": "lodash", "version": "4.17.20",
             "package_url": "pkg:npm/lodash@4.17.20", "license": null, "source_repository_url": "https://gitvault.com/lodash/lodash",
             "scope": "runtime", "vulnerabilities": [{"severity": "high", "advisory_ghsa_id": "GHSA-35jh-r3h4-6jhm",
             "advisory_summary": "Command Injection in lodash", "advisory_url": "https://gitvault.com/advisories/GHSA-35jh-r3h4-6jhm"}]},
            {"change_type": "added", "manifest": "package-lock.json", "ecosystem": "npm", "name": "left-pad", "version": "1.3.0",
             "package_url": "pkg:npm/left-pad@1.3.0", "license": "WTFPL", "source_repository_url": null, "scope": "runtime", "vulnerabilities": []},
            {"change_type": "added", "manifest": "package-lock.json", "ecosystem": "npm", "name": "lodash", "version": "4.17.21",
             "package_url": "pkg:npm/lodash@4.17.21", "license": null, "source_repository_url": "https://gitvault.com/lodash/lodash",
             "scope": "runtime", "vulnerabilities": []},
            {"change_type": "removed", "manifest": "package-lock.json", "ecosystem": "npm", "name": "gone", "version": "1.0.0",
             "package_url": "pkg:npm/gone@1.0.0", "license": null, "source_repository_url": null, "scope": "runtime", "vulnerabilities": []}
        ])
    );
    assert!(res.headers.get("link").is_none());
}

#[tokio::test]
async fn dependency_review_pagination() {
    let (b, r) = review_setup();
    b.graph.add_manifest(MB, GraphManifest { file_path: "b/package-lock.json".into(), package_manager: PackageManager::Npm, packages: vec![] });
    b.graph.add_manifest(HEAD, GraphManifest { file_path: "b/package-lock.json".into(), package_manager: PackageManager::Npm, packages: vec![pkg("x", "1")] });
    b.git.add_deltas(
        repo(11),
        MB,
        HEAD,
        vec![
            FileDelta { status: 'M', old_path: "package-lock.json".into(), old_oid: "a".into(), new_path: "package-lock.json".into(), new_oid: "b".into() },
            FileDelta { status: 'A', old_path: "b/package-lock.json".into(), old_oid: "0".into(), new_path: "b/package-lock.json".into(), new_oid: "e".into() },
        ],
    );
    let res = call(&r, "GET", &format!("{CMP}?per_page=1"), Some("reader"), "").await;
    assert_eq!(res.json().as_array().unwrap().len(), 4);
    assert_eq!(
        res.headers["link"],
        "<https://api.example.com/repositories/11/dependency-graph/compare/main...feature?per_page=1&page=2>; rel=\"next\", \
         <https://api.example.com/repositories/11/dependency-graph/compare/main...feature?per_page=1&page=2>; rel=\"last\""
    );
    let res = call(&r, "GET", &format!("{CMP}?per_page=1&page=2"), Some("reader"), "").await;
    assert_eq!(res.json()[0]["manifest"], "b/package-lock.json");
}

#[tokio::test]
async fn dependency_review_snapshots_and_errors() {
    let (b, r) = review_setup();
    // Without changed manifests there is nothing to compare...
    b.git.add_deltas(repo(11), MB, HEAD, vec![]);
    let res = call(&r, "GET", CMP, Some("reader"), "").await;
    assert_eq!((res.status, res.text.as_str()), (200, "[]"));
    // ...unless submitted snapshots are included.
    let body = submission(HEAD, "c", &[("tunnel", "pkg:npm/tunnel@0.0.6")]);
    assert_eq!(call(&r, "POST", SNAP, Some("mona"), &body).await.status, 201);
    let res = call(&r, "GET", &format!("{CMP}?includes_dependency_snapshots=true"), Some("reader"), "").await;
    assert_eq!(res.json()[0]["name"], "tunnel");
    assert_eq!(res.json()[0]["manifest"], "src/package-lock.json");

    *b.graph.failure.lock().unwrap() = Some(ServiceError::BadRequest("base_sha is invalid".into()));
    let q = format!("{CMP}?includes_dependency_snapshots=true");
    assert_eq!(call(&r, "GET", &q, Some("reader"), "").await.json(), err(400, "base_sha is invalid"));
    *b.graph.failure.lock().unwrap() = Some(ServiceError::NotConfigured);
    assert_eq!(call(&r, "GET", &q, Some("reader"), "").await.json(), err(500, "Dependency graph service is misconfigured."));
    *b.graph.failure.lock().unwrap() = Some(ServiceError::Timeout);
    assert_eq!(call(&r, "GET", &q, Some("reader"), "").await.json(), err(503, "Dependency graph service timed out. Please try again later."));
    *b.graph.failure.lock().unwrap() = Some(ServiceError::CircuitBroken);
    assert_eq!(
        call(&r, "GET", &q, Some("reader"), "").await.json(),
        err(503, "Dependency graph service is temporarily unavailable. Please try again later.")
    );
    *b.graph.failure.lock().unwrap() = Some(ServiceError::NotFound);
    assert_eq!(call(&r, "GET", &q, Some("reader"), "").await.text, "[]");
}

#[tokio::test]
async fn dependency_review_access() {
    let (b, r) = review_setup();
    assert_eq!(call(&r, "GET", "/repositories/10/dependency-graph/compare/a...b", None, "").await.json(), err(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/repositories/11/dependency-graph/compare/a...b", Some("fg"), "").await.status, 404);
    assert_eq!(call(&r, "GET", "/repositories/11/dependency-graph/compare/main", Some("reader"), "").await.status, 404);
    assert_eq!(call(&r, "GET", "/repositories/11/dependency-graph/compare/main...nope", Some("reader"), "").await.json(), err(400, "Bad Request"));
    let mut f = b.repo_facts_for_test(11);
    f.dependency_review_enabled = false;
    b.set_facts(repo(11), f);
    assert_eq!(call(&r, "GET", CMP, Some("reader"), "").await.json(), err(403, "Forbidden"));
}

trait FactsExt {
    fn repo_facts_for_test(&self, id: u64) -> RepoGraphFacts;
}

impl FactsExt for B {
    fn repo_facts_for_test(&self, id: u64) -> RepoGraphFacts {
        self.facts.lock().unwrap().get(&repo(id)).cloned().unwrap()
    }
}
