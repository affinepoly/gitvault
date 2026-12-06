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
use gitvault_security::code_scanning::{CodeScanningAlert, CodeScanningAlertState, DismissedReason};
use gitvault_security::dependabot::{AlertState, DependabotAlert};
use gitvault_security::enablement::RepoSecurityFacts;
use gitvault_security::permissions::{OrgSecurityRole, SecurityActor};
use gitvault_security::push_protection::BypassReason;
use gitvault_security::secret_scanning::{Resolution, SecretScanningAlert};
use gitvault_security::severity::{AdvisorySeverity, RuleSeverity, SecuritySeverity};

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
        code_scanning: CodeScanningSetup { usable: true, analysis_exists: true, ..CodeScanningSetup::default() },
        settings: RepoSettings { vulnerability_alerts: true, ..RepoSettings::default() },
        delegated_secret_closures: false,
        innersource: false,
    }
}

fn instance(ref_name: &str) -> AlertInstance {
    AlertInstance {
        ref_name: ref_name.into(),
        analysis_key: ".github/workflows/codeql.yml:analyze".into(),
        category: "/language:javascript".into(),
        commit_sha: "a".repeat(40),
        message: "Cross-site scripting".into(),
        path: "src/app.js".into(),
        start_line: 3,
        end_line: 3,
        start_column: 1,
        end_column: 9,
        ..AlertInstance::default()
    }
}

fn cs_alert(number: u64, state: CodeScanningAlertState) -> CodeScanningAlert {
    CodeScanningAlert {
        number,
        rule_id: "js/xss".into(),
        tool: "CodeQL".into(),
        state,
        severity: Some(RuleSeverity::Error),
        security_severity: Some(SecuritySeverity::High),
        dismissed_reason: (state == CodeScanningAlertState::Dismissed).then_some(DismissedReason::WontFix),
        dismissed_comment: None,
        dismissed_by: (state == CodeScanningAlertState::Dismissed).then_some(ADMIN),
    }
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

fn world() -> Arc<MemSecurityBackend> {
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

    // Code scanning: 1 open on main, 2 dismissed on main, 3 fixed on a branch.
    let mut alerts = vec![
        cs_alert(1, CodeScanningAlertState::Open),
        cs_alert(2, CodeScanningAlertState::Dismissed),
        cs_alert(3, CodeScanningAlertState::Fixed),
    ];
    alerts[2].severity = Some(RuleSeverity::Warning);
    alerts[2].security_severity = None;
    b.engine.alerts.lock().unwrap().insert(rid(PRIVATE), alerts.clone());
    b.engine.alerts.lock().unwrap().insert(rid(ARCHIVED), alerts);
    for (n, r) in [(1, "refs/heads/main"), (2, "refs/heads/main"), (3, "refs/heads/feature")] {
        let mut i = instance(r);
        i.fixed = n == 3;
        let meta = CodeScanningAlertMeta {
            created_at: NOW - 100 + n,
            updated_at: NOW - 100 + n,
            fixed_at: (n == 3).then_some(NOW - 10),
            dismissed_at: (n == 2).then_some(NOW - 20),
            rule_name: "XSS".into(),
            rule_description: "Cross-site scripting".into(),
            tool_version: Some("2.15.0".into()),
            instances: vec![i],
            ..CodeScanningAlertMeta::default()
        };
        s.code_meta.lock().unwrap().insert((rid(PRIVATE), n), meta);
    }
    s.analyses.lock().unwrap().insert(
        rid(PRIVATE),
        vec![
            Analysis { id: 7, ref_name: "refs/heads/main".into(), created_at: NOW - 50, tool_name: "CodeQL".into(), sarif_id: "s7".into(), ..Analysis::default() },
            Analysis { id: 8, ref_name: "refs/heads/feature".into(), created_at: NOW - 40, tool_name: "CodeQL".into(), sarif_id: "s8".into(), ..Analysis::default() },
        ],
    );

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
    Arc::new(b)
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
    let b = world();
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", Some("nope")).await, 401, "Bad credentials");
    assert_err(&get(&b, "/repositories/10/dependabot/alerts", Some("nope")).await, 401, "Bad credentials");
}

// ------------------------------------------------------------ code scanning

#[tokio::test]
async fn code_scanning_list_filters_sorts_and_paginates() {
    let b = world();
    let r = get(&b, "/repositories/10/code-scanning/alerts", Some("writer")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    // Default branch only: alert 3 lives on a feature branch.
    let numbers: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![2, 1]);
    assert!(r.raw.starts_with("{\"number\":2,\"created_at\":") || r.raw.starts_with("[{\"number\":2,\"created_at\":"));
    assert_eq!(r.body[0]["state"], "dismissed");
    assert_eq!(r.body[0]["dismissed_reason"], "won't fix");
    assert_eq!(r.body[0]["dismissed_by"]["login"], "admin");
    assert_eq!(r.body[0]["url"], format!("{API}/repos/acme/widgets/code-scanning/alerts/2"));
    assert_eq!(r.body[0]["html_url"], "https://gitvault.test/acme/widgets/security/code-scanning/2");
    assert_eq!(r.body[0]["rule"]["security_severity_level"], "high");

    let r = get(&b, "/repositories/10/code-scanning/alerts?state=open&direction=asc", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = get(&b, "/repositories/10/code-scanning/alerts?ref=feature&severity=warning", Some("writer")).await;
    assert_eq!(r.body[0]["number"], 3);

    let r = get(&b, "/repositories/10/code-scanning/alerts?per_page=1", Some("writer")).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let link = r.headers["link"].to_str().unwrap();
    assert!(link.contains("rel=\"next\"") && link.contains("page=2"), "{link}");

    assert_err(
        &get(&b, "/repositories/10/code-scanning/alerts?tool_name=a&tool_guid=b", Some("writer")).await,
        400,
        "Please do not provide both 'tool_name' and 'tool_guid' parameters.",
    );
    assert_err(
        &get(&b, "/repositories/10/code-scanning/alerts?ref[]=a", Some("writer")).await,
        400,
        "Only one `ref` parameter is allowed.",
    );
}

#[tokio::test]
async fn code_scanning_visibility() {
    let b = world();
    // Private repository: anonymous and outsiders get 404.
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", None).await, 404, "Not Found");
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts", Some("outsider")).await, 404, "Not Found");
    // Readers see the repository but may not read alerts.
    assert_err(
        &get(&b, "/repositories/10/code-scanning/alerts", Some("reader")).await,
        403,
        "You are not authorized to read code scanning alerts.",
    );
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
    let b = world();
    let r = get(&b, "/repositories/10/code-scanning/alerts/1", Some("writer")).await;
    assert_eq!(r.status, 200);
    assert!(r.raw.starts_with("{\"number\":1,\"created_at\":\"2027-01-15T07:58:21Z"), "{}", r.raw);
    assert_eq!(r.body["state"], "open");
    assert_eq!(r.body["most_recent_instance"]["ref"], "refs/heads/main");
    assert_eq!(r.body["instances_url"], format!("{API}/repos/acme/widgets/code-scanning/alerts/1/instances"));
    // Off the default branch, an undismissed alert has no state.
    let r = get(&b, "/repositories/10/code-scanning/alerts/3", Some("writer")).await;
    assert_eq!((r.body["state"].clone(), r.body["fixed_at"].clone()), (Value::Null, Value::Null));

    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/0", Some("writer")).await, 400, "alert_number must be greater than zero");
    assert_err(
        &get(&b, "/repositories/10/code-scanning/alerts/4294967296", Some("writer")).await,
        400,
        "alert_number must be less than 4294967296",
    );
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/99", Some("writer")).await, 404, "No alert found for alert number 99");
}

#[tokio::test]
async fn code_scanning_dismiss_and_reopen() {
    let b = world();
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

    assert_err(
        &call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed"}))).await,
        400,
        "Setting an alert to \"dismissed\" requires a \"dismissed_reason\"",
    );
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(json!({"state": "dismissed", "dismissed_reason": "nope"}))).await, 400, "Dismissed reason is not valid.");
    assert_err(
        &call(&b, "PATCH", path, Some("reader"), Some(json!({"state": "open"}))).await,
        403,
        "You are not authorized to write code scanning alerts.",
    );
    // Security viewers read but do not write.
    assert_err(
        &call(&b, "PATCH", path, Some("viewer"), Some(json!({"state": "open"}))).await,
        403,
        "You are not authorized to write code scanning alerts.",
    );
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
    let b = world();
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
    assert_eq!(b.store.dismissal_requests.lock().unwrap().len(), 1);
    assert_err(&call(&b, "PATCH", path, Some("writer"), Some(body)).await, 409, "An alert dismissal request already exists.");
    // A pending request blocks reopening a dismissed alert.
    b.store.dismissal_requests.lock().unwrap().push(crate::memory::DismissalRequest {
        repo: rid(PRIVATE),
        number: 2,
        requester: WRITER,
        reason: DismissedReason::FalsePositive,
        comment: "x".into(),
    });
    assert_err(
        &call(&b, "PATCH", "/repositories/10/code-scanning/alerts/2", Some("writer"), Some(json!({"state": "open"}))).await,
        400,
        "The alert cannot be opened when there is a pending dismissal request.",
    );
}

#[tokio::test]
async fn code_scanning_instances_and_analyses() {
    let b = world();
    let r = get(&b, "/repositories/10/code-scanning/alerts/1/instances", Some("writer")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body[0]["state"], "open");
    assert_eq!(r.body[0]["location"]["path"], "src/app.js");
    let r = get(&b, "/repositories/10/code-scanning/alerts/1/instances?ref=refs/heads/other", Some("writer")).await;
    assert_eq!(r.body, json!([]));
    assert_err(&get(&b, "/repositories/10/code-scanning/alerts/50/instances", Some("writer")).await, 404, "No alert found");

    let r = get(&b, "/repositories/10/code-scanning/analyses", Some("writer")).await;
    let ids: Vec<_> = r.body.as_array().unwrap().iter().map(|a| a["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, vec![8, 7]);
    assert!(r.raw.starts_with("[{\"ref\":\"refs/heads/feature\",\"commit_sha\":"), "{}", r.raw);
    let r = get(&b, "/repositories/10/code-scanning/analyses?ref=main", Some("writer")).await;
    assert_eq!(r.body[0]["id"], 7);
    let r = get(&b, "/repositories/10/code-scanning/analyses/7", Some("viewer")).await;
    assert_eq!((r.status, r.body["url"].clone()), (200, json!(format!("{API}/repos/acme/widgets/code-scanning/analyses/7"))));
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses/0", Some("writer")).await, 400, "analysis_id must be greater than zero");
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses/9", Some("writer")).await, 404, "No analysis found for analysis ID 9");
    assert_err(&get(&b, "/repositories/10/code-scanning/analyses", Some("reader")).await, 403, "You are not authorized to read code scanning alerts.");
}

#[tokio::test]
async fn code_scanning_org_list() {
    let b = world();
    let r = get(&b, "/organizations/100/code-scanning/alerts?state=open", Some("manager")).await;
    assert_eq!(r.status, 200, "{}", r.raw);
    // Repo 10 and the archived repo 12 each have an open alert.
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert!(r.body[0]["repository"]["full_name"].as_str().unwrap().starts_with("acme/"));
    assert_err(&get(&b, "/organizations/100/code-scanning/alerts", Some("writer")).await, 404, "Not Found");
    assert_err(&get(&b, "/organizations/999/code-scanning/alerts", Some("manager")).await, 404, "Not Found");
}

// ------------------------------------------------------------ secret scanning

#[tokio::test]
async fn secret_scanning_list_and_visibility() {
    let b = world();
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
    let b = world();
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
    let b = world();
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
    let b = world();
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
    let b = world();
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
    let b = world();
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
    let b = world();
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
    let b = world();
    let r = get(&b, "/organizations/100/dependabot/alerts", Some("manager")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body.as_array().unwrap().len(), 3);
    assert_eq!(r.body[0]["repository"]["full_name"], "acme/widgets");
    assert_err(&get(&b, "/organizations/100/dependabot/alerts", Some("outsider")).await, 404, "Not Found");
}

// ------------------------------------------------------------ settings

#[tokio::test]
async fn vulnerability_alerts_settings() {
    let b = world();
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
    let b = world();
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
    let b = world();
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
