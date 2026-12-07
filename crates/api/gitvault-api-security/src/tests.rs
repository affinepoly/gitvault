//! Oneshot tests over the in-memory backend. Expected messages come from the
//! legacy files cited in each module.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::platform::clock::Clock;
use gitvault_api::ApiConfig;
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::RepoId;
use gitvault_code_scanning::model::{Dismissal, DismissalRequest};
use gitvault_code_scanning::payload::SarifPayload;
use gitvault_code_scanning::ports::{CodeScanningStore, PullFacts};
use gitvault_code_scanning::upload::{SarifUploads, UploadRequest};
use gitvault_code_scanning::worker::{SarifWorker, SarifWorkerConfig};
use gitvault_core::outbox::UnixMillis;
use gitvault_jobs::{ManualClock as JobClock, Shutdown};
use gitvault_security::code_scanning::DismissedReason;
use gitvault_security::dependabot::{AlertState, DependabotAlert};
use gitvault_security::enablement::RepoSecurityFacts;
use gitvault_security::permissions::{OrgSecurityRole, SecurityActor};
use gitvault_security::push_protection::BypassReason;
use gitvault_security::secret_scanning::{Resolution, SecretScanningAlert};
use gitvault_security::severity::AdvisorySeverity;

use crate::memory::MemSecurityBackend;
use crate::model::*;
use crate::ports::OrgActor;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const NOW: u64 = 1_800_000_000;
const ORG: u64 = 100;
const PRIVATE: u64 = 10;
const PUBLIC: u64 = 11;
const ARCHIVED: u64 = 12;

const ADMIN: u64 = 1;
const WRITER: u64 = 2;
const READER: u64 = 3;
const MANAGER: u64 = 4;
const OUTSIDER: u64 = 5;
const VIEWER: u64 = 6;

#[derive(Debug)]
struct ReadOnly;
impl CredentialGrant for ReadOnly {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, action: Action, _: &RepoFacts) -> bool {
        action == Action::ReadRefs
    }
}

fn rid(id: u64) -> RepoId {
    RepoId::new(id).unwrap()
}

fn repo(id: u64, name: &str, public: bool) -> SecurityRepo {
    SecurityRepo {
        id: rid(id),
        owner_id: ORG,
        owner_login: "acme".into(),
        name: name.into(),
        owner_is_org: true,
        public,
        archived: false,
        default_ref: Some("refs/heads/main".into()),
        facts: RepoSecurityFacts {
            public,
            secret_scanning_available: true,
            token_scanning_user_enabled: true,
            push_protection_user_enabled: true,
            policy_allows_enablement: true,
            ..RepoSecurityFacts::default()
        },
        code_scanning: CodeScanningSetup { usable: true, ..CodeScanningSetup::default() },
        settings: RepoSettings { vulnerability_alerts: true, ..RepoSettings::default() },
        delegated_secret_closures: false,
        innersource: false,
    }
}

const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";
const C3: &str = "3333333333333333333333333333333333333333";
const HEAD: &str = "5555555555555555555555555555555555555555";
const MERGE: &str = "4444444444444444444444444444444444444444";

/// A result of rule `rule` at `src/app.js:line`, identified by `hash`.
fn res(rule: &str, hash: &str, line: u64) -> Value {
    json!({
        "ruleId": rule,
        "message": {"text": "Cross-site scripting"},
        "locations": [{"physicalLocation": {"artifactLocation": {"uri": "src/app.js"}, "region": {"startLine": line, "startColumn": 1, "endColumn": 9}}}],
        "partialFingerprints": {"primaryLocationLineHash": hash}
    })
}

/// One CodeQL run: `js/xss` (error, high) and `js/unused` (warning).
fn codeql(results: Vec<Value>) -> Value {
    json!({"version": "2.1.0", "runs": [{
        "tool": {"driver": {"name": "CodeQL", "version": "2.15.0", "rules": [
            {"id": "js/xss", "name": "XSS", "shortDescription": {"text": "Cross-site scripting"},
             "help": {"text": "<b>raw</b> help"}, "defaultConfiguration": {"level": "error"},
             "properties": {"security-severity": "7.5", "tags": ["security"]}},
            {"id": "js/unused", "name": "Unused", "defaultConfiguration": {"level": "warning"}}
        ]}},
        "automationDetails": {"id": "/language:javascript/"},
        "results": results
    }]})
}

fn field(doc: &Value) -> String {
    SarifPayload::encode(doc.to_string().as_bytes())
}

/// Processes queued uploads, as the worker does.
async fn drain(b: &Arc<MemSecurityBackend>) {
    let clock = JobClock::at(b.clock.now_unix() * 1000);
    let worker = SarifWorker::new(b.code_scanning.clone(), clock, SarifWorkerConfig::new("test"));
    worker.drain(&Shutdown::new()).await.unwrap();
}

/// Uploads through the engine (no HTTP) and processes the upload.
async fn seed_upload(b: &Arc<MemSecurityBackend>, repo: u64, commit: &str, ref_name: &str, doc: Value) -> String {
    b.clock.advance(10);
    let req = UploadRequest { commit_sha: commit.into(), ref_name: ref_name.into(), sarif: field(&doc), ..UploadRequest::default() };
    let id = format!("sarif-{repo}-{}", b.clock.now_unix());
    let now = UnixMillis(b.clock.now_unix() * 1000);
    SarifUploads { env: &*b.code_scanning }.accept(rid(repo), WRITER, id.clone(), req, now).await.unwrap();
    drain(b).await;
    id
}

fn dep_record(repo: u64, number: u64, state: AlertState) -> DependabotRecord {
    let mut alert = DependabotAlert::new(number, Some(AdvisorySeverity::Moderate));
    alert.state = state;
    DependabotRecord {
        repo: rid(repo),
        alert,
        ecosystem: "npm".into(),
        package: "lodash".into(),
        manifest_path: Some("package-lock.json".into()),
        scope: Some("runtime".into()),
        relationship: None,
        ghsa_id: "GHSA-xxxx-yyyy-zzzz".into(),
        cve_id: None,
        summary: "Prototype pollution".into(),
        vulnerable_version_range: Some("< 4.17.21".into()),
        first_patched_version: Some("4.17.21".into()),
        created_at: NOW - 1000 + number,
        updated_at: NOW - 1000 + number,
    }
}

async fn world() -> Arc<MemSecurityBackend> {
    let b = MemSecurityBackend::new(ApiConfig { api_base: API.into(), docs_base: DOCS.into() }, NOW);
    let s = &b.store;
    s.add_org(SecurityOrg { id: ORG, login: "acme".into(), code_scanning_api_enabled: true, secret_scanning_available: true });
    s.add_repo(repo(PRIVATE, "widgets", false));
    let mut public = repo(PUBLIC, "site", true);
    public.code_scanning.usable = false;
    s.add_repo(public);
    let mut archived = repo(ARCHIVED, "old", false);
    archived.archived = true;
    archived.facts.archived = true;
    s.add_repo(archived);
    for (id, login) in [(ADMIN, "admin"), (WRITER, "writer"), (READER, "reader"), (MANAGER, "manager"), (OUTSIDER, "outsider"), (VIEWER, "viewer")] {
        s.add_user(SimpleUser { id, login: login.into(), bot: false, site_admin: false });
        b.tokens.insert(login, id);
    }
    b.tokens.insert_principal("ro-admin", Principal::with_grant(ADMIN, Arc::new(ReadOnly)));
    for r in [PRIVATE, PUBLIC, ARCHIVED] {
        let base = SecurityActor { org_owned: true, ..SecurityActor::default() };
        s.set_actor(rid(r), SecurityActor { user: ADMIN, repo_role: Some(RepoRole::Admin), ..base });
        s.set_actor(rid(r), SecurityActor { user: WRITER, repo_role: Some(RepoRole::Write), ..base });
        s.set_actor(rid(r), SecurityActor { user: READER, repo_role: Some(RepoRole::Read), ..base });
        s.set_actor(rid(r), SecurityActor { user: MANAGER, org_role: Some(OrgSecurityRole::SecurityManager), ..base });
        s.set_actor(rid(r), SecurityActor { user: VIEWER, org_role: Some(OrgSecurityRole::SecurityViewer), ..base });
    }
    s.set_org_actor(ORG, OrgActor { user: MANAGER, admin: false, role: Some(OrgSecurityRole::SecurityManager) });
    s.set_org_actor(ORG, OrgActor { user: ADMIN, admin: true, role: None });

    // Secret scanning: 1 open, 2 resolved as revoked.
    let mut revoked = SecretScanningAlert::new(2, "github_personal_access_token", "b".repeat(64));
    revoked.resolve(Resolution::Revoked, ADMIN, None);
    b.detector.alerts.lock().unwrap().insert(
        rid(PRIVATE),
        vec![SecretScanningAlert::new(1, "aws_access_key_id", "a".repeat(64)), revoked],
    );
    for n in [1, 2] {
        s.secret_meta.lock().unwrap().insert(
            (rid(PRIVATE), n),
            SecretAlertMeta {
                created_at: NOW - 100 + n,
                updated_at: NOW - 100 + n,
                resolved_at: (n == 2).then_some(NOW - 5),
                secret: Some("AKIA...".into()),
                display_name: "AWS Access Key ID".into(),
                provider: Some("Amazon AWS".into()),
                validity: "unknown".into(),
                locations: vec![SecretLocation { path: "config.yml".into(), start_line: 1, end_line: 1, blob_sha: "c".repeat(40), commit_sha: "d".repeat(40), ..SecretLocation::default() }],
                ..SecretAlertMeta::default()
            },
        );
    }
    s.placeholders.lock().unwrap().insert(
        (rid(PRIVATE), "ph1".into()),
        BypassPlaceholder { id: "ph1".into(), actor: WRITER, token_type: "aws_access_key_id".into(), token_signature: "e".repeat(64), expire_at: NOW + 3600 },
    );

    // Dependabot.
    {
        let mut v = s.dependabot.lock().unwrap();
        v.push(dep_record(PRIVATE, 1, AlertState::Open));
        v.push(dep_record(PRIVATE, 2, AlertState::Fixed));
        let mut withdrawn = dep_record(PRIVATE, 3, AlertState::Open);
        withdrawn.vulnerable_version_range = None;
        v.push(withdrawn);
        v.push(dep_record(PRIVATE, 4, AlertState::Dismissed));
    }
    let git = &b.code_scanning.git;
    for r in [PRIVATE, PUBLIC, ARCHIVED] {
        for (c, parents) in [(C1, vec![]), (C2, vec![C1]), (C3, vec![C2]), (HEAD, vec![C1]), (MERGE, vec![C1, HEAD])] {
            git.add_commit(rid(r), c, &parents);
        }
        git.add_ref(rid(r), "refs/heads/main");
        git.add_ref(rid(r), "refs/heads/feature");
    }
    git.pulls.lock().unwrap().insert(
        (rid(PRIVATE), 9),
        PullFacts {
            number: 9,
            head_repo: Some(rid(PRIVATE)),
            head_ref: "feature".into(),
            head_sha: HEAD.into(),
            base_ref: "main".into(),
            base_sha: C1.into(),
            open: true,
        },
    );
    let b = Arc::new(b);

    // Code scanning: 1 open on main, 2 dismissed on main, 3 fixed on a
    // branch; analyses 1 (main), 2 and 3 (feature); the archived repository
    // has the same alerts on main.
    b.clock.set(NOW - 100);
    let main = codeql(vec![res("js/xss", "h1", 3), res("js/xss", "h2", 4)]);
    seed_upload(&b, PRIVATE, C1, "refs/heads/main", main.clone()).await;
    seed_upload(&b, PRIVATE, C2, "refs/heads/feature", codeql(vec![res("js/unused", "h3", 5)])).await;
    seed_upload(&b, PRIVATE, C3, "refs/heads/feature", codeql(vec![])).await;
    seed_upload(&b, ARCHIVED, C1, "refs/heads/main", main).await;
    let store = &b.code_scanning.store;
    let mut dismissed = store.alert(rid(PRIVATE), 2).await.unwrap().unwrap();
    dismissed.dismissal = Some(Dismissal { reason: DismissedReason::WontFix, comment: None, by: ADMIN, at: NOW - 20, approved_by: None });
    store.save_alert(&dismissed).await.unwrap();
    b.clock.set(NOW);
    b
}

struct Res {
    status: u16,
    body: Value,
    raw: String,
    headers: HeaderMap,
}

async fn call(b: &Arc<MemSecurityBackend>, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let app = crate::routes::<MemSecurityBackend>().with_state(b.clone());
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Res { status, body, raw, headers }
}

async fn get(b: &Arc<MemSecurityBackend>, path: &str, token: Option<&str>) -> Res {
    call(b, "GET", path, token, None).await
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string()})
}

fn assert_err(r: &Res, status: u16, message: &str) {
    assert_eq!((r.status, &r.body), (status, &err(status, message)), "{}", r.raw);
}

// ------------------------------------------------------------ authentication

#[tokio::test]
async fn bad_credentials_are_401() {
    let b = world().await;
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", Some("nope")).await, 401, "Bad credentials");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts", Some("nope")).await, 401, "Bad credentials");
}

// ------------------------------------------------------------ code scanning

/// A credential that permits exactly `actions`.
#[derive(Debug)]
struct Allows {
    kind: CredentialKind,
    actions: Vec<Action>,
}

impl CredentialGrant for Allows {
    fn kind(&self) -> CredentialKind {
        self.kind
    }
    fn permits(&self, action: Action, _: &RepoFacts) -> bool {
        self.actions.contains(&action)
    }
}

fn grant(kind: CredentialKind, actions: &[Action]) -> Arc<dyn CredentialGrant> {
    Arc::new(Allows { kind, actions: actions.to_vec() })
}

async fn raw_call(b: &Arc<MemSecurityBackend>, method: &str, path: &str, token: Option<&str>, body: Body, accept: Option<&str>) -> Res {
    let app = crate::routes::<MemSecurityBackend>().with_state(b.clone());
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    if let Some(a) = accept {
        req = req.header("accept", a);
    }
    let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Res { status, body, raw, headers }
}

fn upload_body(commit: &str, ref_name: &str, doc: &Value) -> Value {
    json!({"commit_sha": commit, "ref": ref_name, "sarif": field(doc)})
}

const SARIFS: &str = "/repositories/10/code-scanning/sarifs";

#[tokio::test]
async fn code_scanning_list_filters_sorts_and_paginates() {
    let b = world().await;
    let r = get(&b, "/repositories/10/code-scanning/alerts", Some("writer")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    // Default branch only: alert 3 lives on a feature branch.
    let numbers: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![2, 1]);
    assert!(r.raw.starts_with("[{\"number\":2,\"created_at\":"), "{}", r.raw);
    assert_eq!(r.body[0]["state"], "dismissed");
    assert_eq!(r.body[0]["dismissed_reason"], "won't fix");
    assert_eq!(r.body[0]["dismissed_by"]["login"], "admin");
    assert_eq!(r.body[0]["url"], format!("{API}/repos/acme/widgets/code-scanning/alerts/2"));
    assert_eq!(r.body[0]["html_url"], "https://gitvault.test/acme/widgets/security/code-scanning/2");
    assert_eq!(r.body[0]["rule"]["security_severity_level"], "high");
    // Rule help is returned exactly as uploaded, never rendered.
    assert_eq!(r.body[0]["rule"]["help"], "<b>raw</b> help");
    assert_eq!(r.body[0]["tool"], json!({"name": "CodeQL", "guid": null, "version": "2.15.0"}));
    assert_eq!(r.body[1]["most_recent_instance"]["category"], "/language:javascript/");

    let r = get(&b, "/repositories/10/code-scanning/alerts?state=open&direction=asc", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = get(&b, "/repositories/10/code-scanning/alerts?ref=feature&severity=warning", Some("writer")).await;
    assert_eq!((r.body[0]["number"].clone(), r.body[0]["state"].clone()), (json!(3), json!("fixed")));
    assert!(r.body[0]["fixed_at"].is_string());
    let r = get(&b, "/repositories/10/code-scanning/alerts?ref=feature&state=closed", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);

    let r = get(&b, "/repositories/10/code-scanning/alerts?per_page=1", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let link = r.headers["link"].to_str().unwrap();
    assert!(link.contains("rel=\"next\"") && link.contains("page=2"), "{link}");

    assert_err(
        &get(&b, "/repositories/10/code-scanning/alerts?tool_name=a&tool_guid=b", Some("writer")).await,
        400,
        "Please do not provide both 'tool_name' and 'tool_guid' parameters.",
    );
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts?ref[]=a", Some("writer")).await, 400, "Only one `ref` parameter is allowed.");
    // A repository without analyses.
    b.store.repos.lock().unwrap().get_mut(&rid(PUBLIC)).unwrap().code_scanning.usable = true;
    assert_err(&get(&b, "/repositories/11/code-scanning/alerts", Some("writer")).await, 404, "no analysis found");
}

#[tokio::test]
async fn code_scanning_visibility() {
    let b = world().await;
    // Private repository: anonymous and outsiders get 404.
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", None).await, 404, "Not Found");
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", Some("outsider")).await, 404, "Not Found");
    // Readers see the repository but may not read alerts.
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", Some("reader")).await, 403, "You are not authorized to read code scanning alerts.");
    // Security managers and viewers may.
    assert_eq!(get(&b, "/repositories/10/code-scanning/alerts", Some("manager")).await.status, 200);
    assert_eq!(get(&b, "/repositories/10/code-scanning/alerts", Some("viewer")).await.status, 200);
    // Public repository without code scanning.
    assert_err(
        &get(&b, "/repositories/11/code-scanning/alerts", Some("outsider")).await,
        403,
        "Code scanning is not enabled for this repository. Please enable code scanning in the repository settings.",
    );
    assert_err(&get(&b, "/repositories/999/code-scanning/alerts", Some("admin")).await, 404, "Not Found");
}

#[tokio::test]
async fn code_scanning_get_alert() {
    let b = world().await;
    let r = get(&b, "/repositories/10/code-scanning/alerts/1", Some("writer")).await;
    assert_eq!(r.status, 200);
    assert!(r.raw.starts_with("{\"number\":1,\"created_at\":\"2027-01-15T07:58:30Z"), "{}", r.raw);
    assert_eq!(r.body["state"], "open");
    assert_eq!(r.body["most_recent_instance"]["ref"], "refs/heads/main");
    assert_eq!(r.body["most_recent_instance"]["commit_sha"], C1);
    assert_eq!(r.body["most_recent_instance"]["location"], json!({"path": "src/app.js", "start_line": 3, "end_line": 3, "start_column": 1, "end_column": 9}));
    assert_eq!(r.body["instances_url"], format!("{API}/repos/acme/widgets/code-scanning/alerts/1/instances"));
    // Off the default branch, an undismissed alert has no state.
    let r = get(&b, "/repositories/10/code-scanning/alerts/3", Some("writer")).await;
    assert_eq!((r.body["state"].clone(), r.body["fixed_at"].clone()), (Value::Null, Value::Null));

    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/0", Some("writer")).await, 400, "alert_number must be greater than zero");
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/4294967296", Some("writer")).await, 400, "alert_number must be less than 4294967296");
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/99", Some("writer")).await, 404, "No alert found for alert number 99");
}

#[tokio::test]
async fn code_scanning_dismiss_and_reopen() {
    let b = world().await;
    let path = "/repositories/10/code-scanning/alerts/1";
    let r = call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "false positive", "dismissed_comment": "a\r\nb"}))).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.body["state"], "dismissed");
    assert_eq!(r.body["dismissed_reason"], "false positive");
    assert_eq!(r.body["dismissed_comment"], "a\nb");
    assert_eq!(r.body["dismissed_by"]["login"], "writer");
    assert_eq!(r.body["dismissed_at"], gitvault_api::shared::time::xmlschema(NOW as i64));

    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "false positive"}))).await, 400, "Alert is already dismissed.");
    assert_err(
        &call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "open", "dismissed_reason": "won't fix"}))).await,
        400,
        "Can't set a \"dismissed_reason\" when setting an alert to \"open\"",
    );
    let r = call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "open"}))).await;
    assert_eq!((r.status, r.body["state"].clone(), r.body["dismissed_by"].clone()), (200, json!("open"), Value::Null));
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "open"}))).await, 400, "Alert is already open.");

    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed"}))).await, 400, "Setting an alert to \"dismissed\" requires a \"dismissed_reason\"");
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "nope"}))).await, 400, "Dismissed reason is not valid.");
    assert_err(&call(&b, "PATCH", path, Some("reader"), Some(json!({"state": "open"}))).await, 403, "You are not authorized to write code scanning alerts.");
    // Security viewers read but do not write; security managers write.
    assert_err(&call(&b, "PATCH", path, Some("viewer"), Some(json!({"state": "open"}))).await, 403, "You are not authorized to write code scanning alerts.");
    let r = call(&b, "PATCH", path, Some("manager"), Some(json!({"state": "dismissed", "dismissed_reason": "used in tests"}))).await;
    assert_eq!((r.status, r.body["dismissed_by"]["login"].clone()), (200, json!("manager")));
    assert_err(
        &call(&b, "PATCH", "/repositories/12/code-scanning/alerts/1", Some("writer"), Some(json!({"state": "open"}))).await,
        403,
        "Repository was archived so is read-only.",
    );
    let r = call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "closed"}))).await;
    assert_eq!(r.status, 422);
}

#[tokio::test]
async fn code_scanning_delegated_dismissal_creates_requests() {
    let b = world().await;
    b.store.repos.lock().unwrap().get_mut(&rid(PRIVATE)).unwrap().code_scanning.delegated_dismissal = true;
    let path = "/repositories/10/code-scanning/alerts/1";
    assert_err(
        &call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "won't fix", "dismissed_comment": "x"}))).await,
        400,
        "Delegated alert dismissal is enabled. The alert cannot be dismissed when the create_request parameter is false.",
    );
    let body = json!({"state": "dismissed", "dismissed_reason": "won't fix", "dismissed_comment": "later", "create_request": true});
    let r = call(&b, "PATCH", path, Some("writer"), Some(body.clone())).await;
    assert_eq!((r.status, r.body["state"].clone()), (200, json!("open")));
    assert_eq!(b.code_scanning.store.dismissal_requests().len(), 1);
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(body)).await, 409, "An alert dismissal request already exists.");
    // A pending request blocks reopening a dismissed alert.
    let request = DismissalRequest { repo: rid(PRIVATE), number: 2, requester: WRITER, reason: DismissedReason::FalsePositive, comment: "x".into() };
    assert!(b.code_scanning.store.request_dismissal(request).await.unwrap());
    assert_err(
        &call(&b, "PATCH", "/repositories/10/code-scanning/alerts/2", Some("writer"), Some(json!({"state": "open"}))).await,
        400,
        "The alert cannot be opened when there is a pending dismissal request.",
    );
}

#[tokio::test]
async fn code_scanning_instances_and_analyses() {
    let b = world().await;
    let r = get(&b, "/repositories/10/code-scanning/alerts/1/instances", Some("writer")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body[0]["state"], "open");
    assert_eq!(r.body[0]["location"]["path"], "src/app.js");
    assert_eq!(r.body[0]["analysis_key"], "(default)");
    let r = get(&b, "/repositories/10/code-scanning/alerts/3/instances?ref=feature", Some("writer")).await;
    assert_eq!((r.body[0]["state"].clone(), r.body[0]["commit_sha"].clone()), (json!("fixed"), json!(C3)));
    let r = get(&b, "/repositories/10/code-scanning/alerts/1/instances?ref=refs/heads/other", Some("writer")).await;
    assert_eq!(r.body, json!([]));
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/50/instances", Some("writer")).await, 404, "No alert found");

    let r = get(&b, "/repositories/10/code-scanning/analyses", Some("writer")).await;
    let ids: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, vec![3, 2, 1]);
    assert!(r.raw.starts_with("[{\"ref\":\"refs/heads/feature\",\"commit_sha\":"), "{}", r.raw);
    let deletable: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["deletable"].as_bool().unwrap()).collect();
    assert_eq!(deletable, vec![true, false, true]);
    assert_eq!((r.body[2]["results_count"].clone(), r.body[2]["rules_count"].clone()), (json!(2), json!(2)));
    let r = get(&b, "/repositories/10/code-scanning/analyses?ref=main", Some("writer")).await;
    assert_eq!(r.body[0]["id"], 1);
    let r = get(&b, "/repositories/10/code-scanning/analyses/1", Some("viewer")).await;
    assert_eq!((r.status, r.body["url"].clone()), (200, json!(format!("{API}/repos/acme/widgets/code-scanning/analyses/1"))));
    assert_eq!(r.body["category"], "/language:javascript/");
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses/0", Some("writer")).await, 400, "analysis_id must be greater than zero");
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses/9", Some("writer")).await, 404, "No analysis found for analysis ID 9");
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses", Some("reader")).await, 403, "You are not authorized to read code scanning alerts.");
}

#[tokio::test]
async fn code_scanning_analysis_downloads_as_sarif() {
    let b = world().await;
    let r = raw_call(&b, "GET", "/repositories/10/code-scanning/analyses/1", Some("writer"), Body::empty(), Some("application/sarif+json")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.headers["content-type"], "application/sarif+json");
    assert_eq!(r.body["version"], "2.1.0");
    assert_eq!(r.body["runs"][0]["results"].as_array().unwrap().len(), 2);
    assert_eq!(r.body["runs"][0]["tool"]["driver"]["name"], "CodeQL");
}

#[tokio::test]
async fn code_scanning_org_list() {
    let b = world().await;
    let r = get(&b, "/organizations/100/code-scanning/alerts?state=open", Some("manager")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    // One open alert in repo 10, two in the archived repo 12.
    assert_eq!(r.body.as_array().unwrap().len(), 3);
    assert!(r.body[0]["repository"]["full_name"].as_str().unwrap().starts_with("acme/"));
    assert_err(&get(&b, "/organizations/100/code-scanning/alerts", Some("writer")).await, 404, "Not Found");
    assert_err(&get(&b, "/organizations/999/code-scanning/alerts", Some("manager")).await, 404, "Not Found");
}

#[tokio::test]
async fn code_scanning_upload_is_processed_and_served() {
    let b = world().await;
    let doc = codeql(vec![res("js/xss", "h1", 3), res("js/xss", "h9", 40)]);
    let r = call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(C2, "refs/heads/main", &doc))).await;
    assert_eq!(r.status, 202, "{}", r.raw);
    let id = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 36);
    assert_eq!(r.body, json!({"id": id, "url": format!("{API}/repos/acme/widgets/code-scanning/sarifs/{id}")}));

    let status = format!("{SARIFS}/{id}");
    let r = get(&b, &status, Some("writer")).await;
    assert_eq!(r.body, json!({"processing_status": "pending", "errors": null}));
    drain(&b).await;
    let r = get(&b, &status, Some("viewer")).await;
    assert_eq!(
        r.body,
        json!({"processing_status": "complete", "errors": null, "analyses_url": format!("{API}/repos/acme/widgets/code-scanning/analyses?sarif_id={id}")})
    );
    let r = get(&b, &format!("/repositories/10/code-scanning/analyses?sarif_id={id}"), Some("writer")).await;
    assert_eq!((r.body.as_array().unwrap().len(), r.body[0]["commit_sha"].clone()), (1, json!(C2)));
    // Alert 1 is still open (same fingerprint), alert 2 stays dismissed
    // although this analysis no longer reports it, and a new alert opened.
    let r = get(&b, "/repositories/10/code-scanning/alerts", Some("writer")).await;
    let states: Vec<(u64, String)> =
        r.body.as_array().unwrap().iter().map(|a| (a["number"].as_u64().unwrap(), a["state"].as_str().unwrap().to_owned())).collect();
    assert_eq!(states, vec![(4, "open".into()), (2, "dismissed".into()), (1, "open".into())]);

    // A later upload without alert 1 fixes it; one with it reopens it.
    b.clock.advance(10);
    call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(C3, "refs/heads/main", &codeql(vec![res("js/xss", "h9", 40)])))).await;
    drain(&b).await;
    assert_eq!(get(&b, "/repositories/10/code-scanning/alerts/1", Some("writer")).await.body["state"], "fixed");
    b.clock.advance(10);
    call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(C3, "refs/heads/main", &codeql(vec![res("js/xss", "h1", 3)])))).await;
    drain(&b).await;
    assert_eq!(get(&b, "/repositories/10/code-scanning/alerts/1", Some("writer")).await.body["state"], "open");

    assert_err(&get(&b, &format!("{SARIFS}/nope"), Some("writer")).await, 404, "Upload not found.");
    assert_err(&get(&b, &format!("{SARIFS}/{id}"), Some("reader")).await, 403, "You are not authorized to read the requested SARIF data.");
}

#[tokio::test]
async fn code_scanning_upload_failures_are_reported() {
    let b = world().await;
    // Valid at upload, refused when processed: the status lists the error.
    let doc = codeql(vec![res("js/xss", "h1", 3)]);
    let r = call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(C1, "refs/heads/main", &doc))).await;
    let id = r.body["id"].as_str().unwrap().to_owned();
    let upload = b.code_scanning.store.upload(rid(PRIVATE), &id).await.unwrap().unwrap();
    use gitvault_blobs::BlobStore;
    b.code_scanning.blobs.delete(gitvault_blobs::Namespace::CodeScanning, &upload.blob_oid).await.unwrap();
    drain(&b).await;
    let r = get(&b, &format!("{SARIFS}/{id}"), Some("writer")).await;
    assert_eq!(r.body["processing_status"], "failed");
    assert_eq!(r.body["errors"], json!(["Code Scanning could not process the submitted SARIF file: the uploaded file is no longer stored."]));
}

#[tokio::test]
async fn code_scanning_upload_validation() {
    let b = world().await;
    let doc = codeql(vec![]);
    let post = |body: Value| {
        let b = b.clone();
        async move { call(&b, "POST", SARIFS, Some("writer"), Some(body)).await }
    };
    assert_err(&post(json!({"ref": "refs/heads/main"})).await, 422, "Invalid request.\n\nInvalid input: object is missing required keys: commit_sha, sarif.");
    let mut extra = upload_body(C1, "refs/heads/main", &doc);
    extra["nope"] = json!(1);
    assert_err(&post(extra).await, 422, "Invalid request.\n\nInvalid input: \"nope\" is not a permitted key.");
    let mut bad = upload_body(C1, "refs/heads/main", &doc);
    bad["validate"] = json!("yes");
    assert_err(&post(bad).await, 422, "Invalid request.\n\nInvalid property /validate: `\"yes\"` is not of type `boolean`.");
    assert_err(
        &post(upload_body("xyz", "refs/heads/main", &doc)).await,
        422,
        "Invalid request.\n\nInvalid property /commit_sha: xyz does not match `/^([0-9a-fA-F]{40}(?:[0-9a-fA-F]{24})?)$/`.",
    );
    assert_err(
        &post(upload_body(&"a".repeat(64), "refs/heads/main", &doc)).await,
        422,
        "Invalid request.\n\nInvalid property /commit_sha: commit identifier does not match repository hash algorithm.",
    );
    assert_err(&post(upload_body(C1, "main", &doc)).await, 422, "Invalid request.\n\nInvalid property /ref: main does not match `/^refs\\/(heads|tags|pull)\\/.*$/`.");
    assert_err(&post(upload_body(&"9".repeat(40), "refs/heads/main", &doc)).await, 404, "commit not found");
    assert_err(&post(upload_body(C1, "refs/heads/gone", &doc)).await, 404, "ref 'refs/heads/gone' not found in this repository");
    assert_err(&post(upload_body(C1, "refs/pull/77/head", &doc)).await, 404, "ref is a pull request that could not be found");
    assert_err(&post(upload_body(C1, "refs/pull/9/merge", &doc)).await, 400, "ref is a pull request merge but commit_oid is not a merge commit");

    // Refused documents use the {"msg": ...} body.
    let r = post(json!({"commit_sha": C1, "ref": "refs/heads/main", "sarif": "not base64!"})).await;
    assert_eq!((r.status, r.body.clone()), (400, json!({"msg": "Could not decode SARIF content. Expected Base64 encoded gzip'd file."})));
    let r = post(json!({"commit_sha": C1, "ref": "refs/heads/main", "sarif": ""})).await;
    assert_eq!((r.status, r.body.clone()), (400, json!({"msg": "Empty gzip provided. Expected Base64 encoded gzip'd SARIF file."})));
    let r = post(upload_body(C1, "refs/heads/main", &json!({"version": "2.1.0", "runs": []}))).await;
    assert_eq!((r.status, r.body.clone()), (400, json!({"msg": "Invalid SARIF document: No valid runs found."})));
    let r = post(upload_body(C1, "refs/heads/main", &json!({"version": "2.0.0", "runs": []}))).await;
    assert_eq!(r.status, 400);
    assert!(r.body["msg"].as_str().unwrap().starts_with("Invalid SARIF document: "), "{}", r.raw);
    let mut strict = upload_body(C1, "refs/heads/main", &codeql(vec![json!({"message": {"text": "no rule"}})]));
    strict["validate"] = json!(true);
    assert_eq!(post(strict).await.status, 400);
    assert!(b.code_scanning.store.pending_jobs().is_empty(), "nothing refused is queued");
}

#[tokio::test]
async fn code_scanning_upload_refuses_bombs_and_oversized_bodies() {
    let mut b = world().await;
    // Tighten the document limit so the bomb stays small in tests: 64 MB of
    // zeros compress to about 64 KB; decompression stops at 1 MB.
    Arc::get_mut(Arc::get_mut(&mut b).unwrap().code_scanning_mut()).unwrap().limits.max_sarif_bytes = 1024 * 1024;
    let mut bomb = Vec::new();
    {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(&mut bomb, flate2::Compression::best());
        let chunk = vec![b'0'; 1 << 20];
        for _ in 0..64 {
            gz.write_all(&chunk).unwrap();
        }
        gz.finish().unwrap();
    }
    use base64::Engine;
    let field = base64::engine::general_purpose::STANDARD.encode(&bomb);
    let r = call(&b, "POST", SARIFS, Some("writer"), Some(json!({"commit_sha": C1, "ref": "refs/heads/main", "sarif": field}))).await;
    assert_eq!((r.status, r.body.clone()), (413, json!({"msg": "Invalid SARIF document: Decompressed document exceeds 1 MB."})));

    // A body past the gzip limit is refused while it is read.
    let big = format!("{{\"commit_sha\":\"{C1}\",\"ref\":\"refs/heads/main\",\"sarif\":\"{}\"}}", "A".repeat(15 * 1024 * 1024));
    let r = raw_call(&b, "POST", SARIFS, Some("writer"), Body::from(big), None).await;
    assert_eq!((r.status, r.body.clone()), (413, json!({"msg": "Gzipped SARIF file is too large"})));
    assert!(b.code_scanning.store.pending_jobs().is_empty());
}

#[tokio::test]
async fn code_scanning_upload_refuses_too_many_results() {
    let b = world().await;
    let many: Vec<Value> = (0..25_001).map(|i| json!({"ruleId": "js/xss", "message": {"text": "m"}, "partialFingerprints": {"primaryLocationLineHash": format!("{i}")}})).collect();
    let r = call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(C1, "refs/heads/main", &codeql(many)))).await;
    assert_eq!(r.status, 400, "{}", r.raw);
    assert!(r.body["msg"].as_str().unwrap().contains("the limit is 25000"), "{}", r.raw);
    assert!(b.code_scanning.store.pending_jobs().is_empty());
}

#[tokio::test]
async fn code_scanning_pull_request_uploads_annotate_check_runs() {
    let b = world().await;
    let doc = codeql(vec![res("js/xss", "h1", 3), res("js/xss", "h7", 9)]);
    let r = call(&b, "POST", SARIFS, Some("writer"), Some(upload_body(MERGE, "refs/pull/9/merge", &doc))).await;
    assert_eq!(r.status, 202, "{}", r.raw);
    drain(&b).await;
    let runs = b.code_scanning.checks.runs.lock().unwrap().clone();
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].name.as_str(), runs[0].head_sha.as_str()), ("CodeQL", HEAD));
    let outcome = runs[0].outcome.clone().unwrap();
    assert_eq!(outcome.title, "1 new alert", "alert 1 is already open on main");
    assert_eq!(outcome.annotations[0].start_line, 9);
    // The pull request ref keeps its own state; the default branch is untouched.
    let r = get(&b, "/repositories/10/code-scanning/alerts?pr=9", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert_eq!(get(&b, "/repositories/10/code-scanning/alerts", Some("writer")).await.body.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn code_scanning_delete_analysis_chain() {
    let b = world().await;
    let base = "/repositories/10/code-scanning/analyses";
    assert_err(&call(&b, "DELETE", &format!("{base}/2"), Some("admin"), None).await, 400, "Analysis specified is not deletable.");
    assert_err(&call(&b, "DELETE", &format!("{base}/99"), Some("admin"), None).await, 404, "No analysis found for analysis ID 99");
    assert_err(&call(&b, "DELETE", &format!("{base}/0"), Some("admin"), None).await, 400, "analysis_id must be greater than zero");
    // Writers may dismiss but not delete analyses; security managers may.
    assert_err(&call(&b, "DELETE", &format!("{base}/3"), Some("writer"), None).await, 403, "You are not authorized to delete analyses");
    let r = call(&b, "DELETE", &format!("{base}/3"), Some("manager"), None).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    let next = format!("{API}/repos/acme/widgets/code-scanning/analyses/2");
    assert_eq!(r.body, json!({"next_analysis_url": next, "confirm_delete_url": format!("{next}?confirm_delete")}));
    // Undone: alert 3 is open on the feature branch again.
    let r = get(&b, "/repositories/10/code-scanning/alerts?ref=feature", Some("writer")).await;
    assert_eq!(r.body[0]["state"], "open");
    assert_err(
        &call(&b, "DELETE", &format!("{base}/2"), Some("admin"), None).await,
        400,
        "Analysis is last of its type and deletion may result in the loss of historical alert data. Please specify confirm_delete.",
    );
    let r = call(&b, "DELETE", &format!("{base}/2?confirm_delete"), Some("admin"), None).await;
    assert_eq!(r.body, json!({"next_analysis_url": null, "confirm_delete_url": null}));
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/3", Some("writer")).await, 404, "No alert found for alert number 3");
}

#[tokio::test]
async fn code_scanning_default_setup() {
    let b = world().await;
    let path = "/repositories/10/code-scanning/default-setup";
    let r = get(&b, path, Some("admin")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["state"], "not-configured");
    assert_eq!(get(&b, path, Some("manager")).await.status, 200);
    assert_err(&get(&b, path, Some("writer")).await, 403, "You are not authorized to read code scanning default setup.");
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "configured"}))).await, 403, "You are not authorized to update Code scanning default setup.");
    assert_err(&call(&b, "PATCH", path, Some("admin"), Some(json!({}))).await, 422, "Invalid PATCH request with empty body.");
    let r = call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "not-configured"}))).await;
    assert_eq!((r.status, r.raw.as_str()), (200, ""));
    assert_err(&call(&b, "PATCH", path, Some("admin"), Some(json!({"query_suite": "extended"}))).await, 422, "Repository is currently not configured for default setup.");
    assert_eq!(call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "configured"}))).await.status, 422);
}

/// Who may upload, read, dismiss and delete, by role and credential.
#[tokio::test]
async fn code_scanning_permission_matrix() {
    let b = world().await;
    use Action::{ReadRefs, ReadSecurityEvents, WriteRef, WriteSecurityEvents};
    let classic = CredentialKind::PersonalAccessToken;
    let fine = CredentialKind::FineGrainedToken;
    // Classic tokens: `repo`-like scopes without security_events read the
    // repository but not alerts; security_events reads and writes.
    b.tokens.insert_principal("admin-repo-only", Principal::with_grant(ADMIN, grant(classic, &[ReadRefs, WriteRef])));
    b.tokens.insert_principal("writer-secev", Principal::with_grant(WRITER, grant(classic, &[ReadRefs, ReadSecurityEvents, WriteSecurityEvents])));
    b.tokens.insert_principal("writer-fine-read", Principal::with_grant(WRITER, grant(fine, &[ReadRefs, ReadSecurityEvents])));
    b.tokens.insert_principal("writer-fine-write", Principal::with_grant(WRITER, grant(fine, &[ReadRefs, ReadSecurityEvents, WriteSecurityEvents])));
    b.tokens.insert_principal("admin-secev", Principal::with_grant(ADMIN, grant(classic, &[ReadRefs, ReadSecurityEvents, WriteSecurityEvents])));
    b.tokens.insert_principal("app-write", Principal::Installation { installation_id: 1, bot_id: 900, grant: gitvault_core::auth::Grant(grant(CredentialKind::App, &[ReadRefs, ReadSecurityEvents, WriteSecurityEvents])) });
    b.tokens.insert_principal("app-read", Principal::Installation { installation_id: 2, bot_id: 901, grant: gitvault_core::auth::Grant(grant(CredentialKind::App, &[ReadRefs, ReadSecurityEvents])) });
    b.tokens.insert_principal("app-none", Principal::Installation { installation_id: 3, bot_id: 902, grant: gitvault_core::auth::Grant(grant(CredentialKind::App, &[ReadRefs])) });

    let list = "/repositories/10/code-scanning/alerts";
    let dismiss = |token: &'static str| {
        let b = b.clone();
        async move {
            call(&b, "PATCH", "/repositories/10/code-scanning/alerts/1", Some(token), Some(json!({"state": "dismissed", "dismissed_reason": "won't fix"}))).await.status
        }
    };
    let reopen = |token: &'static str| {
        let b = b.clone();
        async move { call(&b, "PATCH", "/repositories/10/code-scanning/alerts/1", Some(token), Some(json!({"state": "open"}))).await.status }
    };
    let upload = |token: &'static str| {
        let b = b.clone();
        async move { call(&b, "POST", SARIFS, Some(token), Some(upload_body(C1, "refs/heads/main", &codeql(vec![])))).await.status }
    };
    // Reads.
    for (token, status) in [
        (None, 404),
        (Some("outsider"), 404),
        (Some("reader"), 403),
        (Some("viewer"), 200),
        (Some("writer"), 200),
        (Some("admin"), 200),
        (Some("manager"), 200),
        (Some("admin-repo-only"), 403),
        (Some("writer-secev"), 200),
        (Some("writer-fine-read"), 200),
        (Some("app-read"), 200),
        (Some("app-none"), 403),
    ] {
        assert_eq!(get(&b, list, token).await.status, status, "read {token:?}");
    }
    // Uploads and dismissals need write.
    for (token, status) in [
        ("reader", 403),
        ("viewer", 403),
        ("admin-repo-only", 403),
        ("writer-fine-read", 403),
        ("app-read", 403),
        ("writer", 202),
        ("manager", 202),
        ("writer-secev", 202),
        ("writer-fine-write", 202),
        ("app-write", 202),
    ] {
        assert_eq!(upload(token).await, status, "upload {token}");
    }
    for token in ["viewer", "reader", "writer-fine-read", "app-read"] {
        assert_eq!(dismiss(token).await, 403, "dismiss {token}");
    }
    for token in ["writer-secev", "writer-fine-write", "app-write"] {
        assert_eq!(dismiss(token).await, 200, "dismiss {token}");
        assert_eq!(reopen(token).await, 200, "reopen {token}");
    }
    // Deleting needs the deleter role for users and classic tokens, and
    // security_events write for fine-grained tokens and apps.
    let delete = |token: &'static str| {
        let b = b.clone();
        async move { call(&b, "DELETE", "/repositories/10/code-scanning/analyses/1?confirm_delete", Some(token), None).await.status }
    };
    for token in ["writer", "writer-secev", "viewer", "writer-fine-read", "app-read", "admin-repo-only"] {
        assert_eq!(delete(token).await, 403, "delete {token}");
    }
    // Uploads above made a newer main analysis; delete from the newest.
    let newest = |b: Arc<MemSecurityBackend>| async move {
        let all = b.code_scanning.store.analyses(rid(PRIVATE)).await.unwrap();
        all.iter().filter(|a| a.set.ref_name == "refs/heads/main").map(|a| a.id).max().unwrap()
    };
    for token in ["writer-fine-write", "app-write", "admin-secev", "admin", "manager"] {
        drain(&b).await;
        let id = newest(b.clone()).await;
        let r = call(&b, "DELETE", &format!("/repositories/10/code-scanning/analyses/{id}?confirm_delete"), Some(token), None).await;
        assert_eq!(r.status, 200, "delete {token}: {}", r.raw);
    }
}

// ------------------------------------------------------------ secret scanning

#[tokio::test]
async fn secret_scanning_list_and_visibility() {
    let b = world().await;
    let r = get(&b, "/repositories/10/secret-scanning/alerts", Some("admin")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert!(r.raw.starts_with("[{\"number\":2,\"created_at\":"), "{}", r.raw);
    assert_eq!(r.body[0]["resolution"], "revoked");
    assert_eq!(r.body[0]["resolved_by"]["login"], "admin");
    assert_eq!(r.body[1]["provider_slug"], "amazon_aws");
    assert_eq!(r.body[1]["secret"], "AKIA...");
    assert_eq!(r.body[1]["first_location_detected"]["blob_url"], format!("{API}/repos/acme/widgets/git/blobs/{}", "c".repeat(40)));

    let r = get(&b, "/repositories/10/secret-scanning/alerts?state=open&hide_secret=true", Some("viewer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert!(r.body[0].get("secret").is_none());
    let r = get(&b, "/repositories/10/secret-scanning/alerts?resolution=revoked", Some("manager")).await;
    assert_eq!(r.body[0]["number"], 2);

    // Writers cannot see secret alerts: hidden as 404.
    assert_err(&get(&b, "/repositories/10/secret-scanning/alerts", Some("writer")).await, 404, "Not Found");
    assert_err(&get(&b, "/repositories/10/secret-scanning/alerts?state=gone", Some("admin")).await, 400, "State needs to be either 'open' or 'resolved'");
    assert_err(
        &get(&b, "/repositories/10/secret-scanning/alerts?resolution=reopened", Some("admin")).await,
        422,
        "resolution is invalid: it must be one of 'revoked', 'false_positive', 'used_in_tests', 'pattern_deleted', 'pattern_edited' or 'wont_fix'",
    );
    b.store.repos.lock().unwrap().get_mut(&rid(PRIVATE)).unwrap().facts.token_scanning_user_enabled = false;
    assert_err(&get(&b, "/repositories/10/secret-scanning/alerts", Some("admin")).await, 404, "Secret scanning is disabled on this repository.");
}

#[tokio::test]
async fn secret_scanning_get_and_locations() {
    let b = world().await;
    let r = get(&b, "/repositories/10/secret-scanning/alerts/1", Some("admin")).await;
    assert_eq!((r.status, r.body["state"].clone()), (200, json!("open")));
    assert_err(&get(&b, "/repositories/10/secret-scanning/alerts/0", Some("admin")).await, 400, "alert_number is not valid");
    assert_err(&get(&b, "/repositories/10/secret-scanning/alerts/9", Some("admin")).await, 404, "No alert found for alert id 9");
    let r = get(&b, "/repositories/10/secret-scanning/alerts/1/locations", Some("admin")).await;
    assert_eq!(r.body[0]["type"], "commit");
    assert_eq!(r.body[0]["details"]["path"], "config.yml");
}

#[tokio::test]
async fn secret_scanning_resolve_and_reopen() {
    let b = world().await;
    let path = "/repositories/10/secret-scanning/alerts/1";
    let r = call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "resolved", "resolution": "false_positive", "resolution_comment": "test key"}))).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.body["state"], "resolved");
    assert_eq!(r.body["resolution"], "false_positive");
    assert_eq!(r.body["resolved_by"]["login"], "admin");
    assert_eq!(r.body["resolution_comment"], "test key");
    assert_eq!(r.body["resolved_at"], gitvault_api::shared::time::xmlschema(NOW as i64));

    let r = call(&b, "PATCH", path, Some("manager"), Some(json!({"state": "open"}))).await;
    assert_eq!((r.status, r.body["state"].clone(), r.body["resolution"].clone()), (200, json!("open"), Value::Null));

    assert_err(
        &call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "resolved"}))).await,
        422,
        "Setting an alert to \"resolved\" requires a \"resolution\"",
    );
    assert_err(
        &call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "open", "resolution": "revoked"}))).await,
        422,
        "Can't set a \"resolution\" when setting an alert state to \"open\"",
    );
    // Viewers cannot write.
    assert_err(&call(&b, "PATCH", path, Some("viewer"), Some(json!({"state": "open"}))).await, 404, "Not Found");

    b.store.repos.lock().unwrap().get_mut(&rid(PRIVATE)).unwrap().delegated_secret_closures = true;
    assert_err(
        &call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "resolved", "resolution": "revoked"}))).await,
        403,
        "User must be a valid reviewer to resolve alerts in this repository.",
    );
    b.store.closure_reviewers.lock().unwrap().insert((ADMIN, rid(PRIVATE)));
    let r = call(&b, "PATCH", path, Some("admin"), Some(json!({"state": "resolved", "resolution": "revoked"}))).await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn push_protection_bypass() {
    let b = world().await;
    let path = "/repositories/10/secret-scanning/push-protection-bypasses";
    assert_err(
        &call(&b, "POST", path, Some("admin"), Some(json!({"reason": "used_in_tests", "placeholder_id": "ph1"}))).await,
        404,
        "Not Found",
    );
    assert_err(
        &call(&b, "POST", path, Some("writer"), Some(json!({"reason": "used_in_tests", "placeholder_id": "nope"}))).await,
        404,
        "No bypass found for placeholder id nope",
    );
    assert_err(&call(&b, "POST", path, Some("writer"), Some(json!({"placeholder_id": "ph1"}))).await, 422, "Invalid request.\n\n\"reason\" wasn't supplied.");
    assert_err(&call(&b, "POST", path, Some("reader"), Some(json!({"reason": "used_in_tests", "placeholder_id": "ph1"}))).await, 404, "Not Found");

    let r = call(&b, "POST", path, Some("writer"), Some(json!({"reason": "used_in_tests", "placeholder_id": "ph1"}))).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.raw, format!("{{\"reason\":\"used_in_tests\",\"expire_at\":\"{}\",\"token_type\":\"aws_access_key_id\"}}", gitvault_api::shared::time::xmlschema((NOW + 3600) as i64)));
    let allowed = b.detector.allowed.lock().unwrap().clone();
    assert_eq!(allowed, vec![(rid(PRIVATE), WRITER, "e".repeat(64), BypassReason::UsedInTests)]);
}

#[tokio::test]
async fn secret_scanning_org_list() {
    let b = world().await;
    let r = get(&b, "/organizations/100/secret-scanning/alerts?resolution=hidden_by_config", Some("admin")).await;
    assert_eq!((r.status, r.body.clone()), (200, json!([])));
    let r = get(&b, "/organizations/100/secret-scanning/alerts", Some("manager")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert_eq!(r.body[0]["repository"]["full_name"], "acme/widgets");
    assert_err(&get(&b, "/organizations/100/secret-scanning/alerts", Some("reader")).await, 404, "Not Found");
}

// ------------------------------------------------------------ dependabot

#[tokio::test]
async fn dependabot_list_and_access() {
    let b = world().await;
    let r = get(&b, "/repositories/10/dependabot/alerts", Some("writer")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    // Withdrawn alerts are not listed; newest first.
    let numbers: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![4, 2, 1]);
    assert!(r.raw.starts_with("[{\"number\":4,\"state\":\"dismissed\",\"dependency\":"), "{}", r.raw);
    assert_eq!(r.body[2]["security_advisory"]["severity"], "medium");
    assert_eq!(r.body[1]["fixed_at"], r.body[1]["updated_at"]);

    let r = get(&b, "/repositories/10/dependabot/alerts?state=open,fixed&per_page=1", Some("writer")).await;
    assert_eq!(r.body[0]["number"], 2);
    let link = r.headers["link"].to_str().unwrap().to_owned();
    let after = link.split("after=").nth(1).unwrap().split(['&', '>']).next().unwrap().to_owned();
    let r = get(&b, &format!("/repositories/10/dependabot/alerts?state=open,fixed&per_page=1&after={after}"), Some("writer")).await;
    assert_eq!(r.body[0]["number"], 1);
    assert!(r.headers.get("link").is_none());

    assert_err(&get(&b, "/repositories/10/dependabot/alerts?per_page=101", Some("writer")).await, 400, ":per_page must be between 0 and 100");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts?before=a&after=b", Some("writer")).await, 400, "Please do not provide both 'before' and 'after' parameters.");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts", Some("reader")).await, 403, "You are not authorized to perform this operation.");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts", Some("outsider")).await, 404, "Not Found");
    assert_err(&get(&b, "/repositories/12/dependabot/alerts", Some("admin")).await, 403, "Dependabot alerts are not available for archived repositories.");
    b.store.repos.lock().unwrap().get_mut(&rid(PRIVATE)).unwrap().settings.vulnerability_alerts = false;
    assert_err(&get(&b, "/repositories/10/dependabot/alerts", Some("admin")).await, 403, "Dependabot alerts are disabled for this repository.");
}

#[tokio::test]
async fn dependabot_get_and_update() {
    let b = world().await;
    assert_eq!(get(&b, "/repositories/10/dependabot/alerts/1", Some("viewer")).await.status, 200);
    assert_err(&get(&b, "/repositories/10/dependabot/alerts/3", Some("writer")).await, 404, "Alert number 3 has been withdrawn");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts/9", Some("writer")).await, 404, "No alert found for alert number 9");

    let path = "/repositories/10/dependabot/alerts/1";
    let r = call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "tolerable_risk", "dismissed_comment": "ok"}))).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    assert_eq!(r.body["state"], "dismissed");
    assert_eq!(r.body["dismissed_reason"], "tolerable_risk");
    assert_eq!(r.body["dismissed_by"]["login"], "writer");
    assert_eq!(r.body["dismissed_comment"], "ok");
    assert_eq!(r.body["dismissed_at"], gitvault_api::shared::time::xmlschema(b.clock.now_unix() as i64));
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "inaccurate"}))).await, 409, "Alert 1 is already dismissed");
    let r = call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "open"}))).await;
    assert_eq!((r.status, r.body["state"].clone()), (200, json!("open")));
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "open"}))).await, 409, "Alert 1 is already open");
    assert_err(
        &call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed"}))).await,
        400,
        "Setting an alert to 'dismissed' requires a 'dismissed_reason'",
    );
    assert_err(
        &call(&b, "PATCH", "/repositories/10/dependabot/alerts/2", Some("writer"), Some(json!({"state": "open"}))).await,
        409,
        "Fixed alerts cannot be dismissed or reopened",
    );
    assert_err(
        &call(&b, "PATCH", path, Some("viewer"), Some(json!({"state": "dismissed", "dismissed_reason": "inaccurate"}))).await,
        403,
        "You are not authorized to perform this operation.",
    );
    b.store.dependabot_request_required.lock().unwrap().insert((WRITER, rid(PRIVATE)));
    assert_err(
        &call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "inaccurate"}))).await,
        403,
        gitvault_security::dependabot::DIRECT_DISMISSAL_FORBIDDEN_MESSAGE,
    );
}

#[tokio::test]
async fn dependabot_org_list() {
    let b = world().await;
    let r = get(&b, "/organizations/100/dependabot/alerts", Some("manager")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body.as_array().unwrap().len(), 3);
    assert_eq!(r.body[0]["repository"]["full_name"], "acme/widgets");
    assert_err(&get(&b, "/organizations/100/dependabot/alerts", Some("outsider")).await, 404, "Not Found");
}

// ------------------------------------------------------------ settings

#[tokio::test]
async fn vulnerability_alerts_settings() {
    let b = world().await;
    let path = "/repositories/10/vulnerability-alerts";
    assert_eq!(get(&b, path, Some("admin")).await.status, 204);
    assert_eq!(call(&b, "DELETE", path, Some("manager"), None).await.status, 204);
    assert!(!b.store.repo_settings(rid(PRIVATE)).vulnerability_alerts);
    assert_err(&get(&b, path, Some("admin")).await, 404, "Vulnerability alerts are disabled.");
    assert_eq!(call(&b, "PUT", path, Some("admin"), None).await.status, 204);
    assert!(b.store.repo_settings(rid(PRIVATE)).vulnerability_alerts);

    assert_err(&call(&b, "PUT", path, Some("writer"), None).await, 404, "Not Found");
    assert_err(&call(&b, "PUT", path, Some("ro-admin"), None).await, 403, "Resource not accessible by personal access token");
    *b.store.refuse_settings.lock().unwrap() = Some("Dependency graph is required.".into());
    assert_err(&call(&b, "DELETE", path, Some("admin"), None).await, 422, "Dependency graph is required.");
}

#[tokio::test]
async fn automated_security_fixes_settings() {
    let b = world().await;
    let path = "/repositories/10/automated-security-fixes";
    let r = get(&b, path, Some("admin")).await;
    assert_eq!((r.status, r.raw.as_str()), (200, "{\"enabled\":false,\"paused\":false}"));
    assert_eq!(call(&b, "PUT", path, Some("admin"), None).await.status, 204);
    assert!(b.store.repo_settings(rid(PRIVATE)).automated_security_fixes);
    // Security managers manage alerts but not repository administration.
    assert_err(&call(&b, "DELETE", path, Some("manager"), None).await, 404, "Not Found");
    assert_eq!(call(&b, "DELETE", path, Some("admin"), None).await.status, 204);
    b.store.repos.lock().unwrap().get_mut(&rid(PRIVATE)).unwrap().settings.vulnerability_alerts = false;
    assert_err(
        &call(&b, "PUT", path, Some("admin"), None).await,
        422,
        "Vulnerability alerts must be enabled to configure automated security fixes.",
    );
}

#[tokio::test]
async fn private_vulnerability_reporting_settings() {
    let b = world().await;
    assert_err(&get(&b, "/repositories/10/private-vulnerability-reporting", Some("admin")).await, 422, "Repository must be public and not archived");
    let path = "/repositories/11/private-vulnerability-reporting";
    let r = get(&b, path, None).await;
    assert_eq!((r.status, r.raw.as_str()), (200, "{\"enabled\":false}"));
    assert_eq!(call(&b, "PUT", path, Some("manager"), None).await.status, 204);
    assert_eq!(get(&b, path, Some("outsider")).await.body, json!({"enabled": true}));
    assert_err(&call(&b, "DELETE", path, Some("outsider"), None).await, 404, "Not Found");
    assert_eq!(call(&b, "DELETE", path, Some("admin"), None).await.status, 204);
    b.store.repos.lock().unwrap().get_mut(&rid(PUBLIC)).unwrap().innersource = true;
    assert_err(
        &call(&b, "PUT", path, Some("admin"), None).await,
        422,
        "Private Vulnerability Reporting cannot be enabled for innersource repositories",
    );
}
