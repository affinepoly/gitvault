use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_audit::memory::MemAudit;
use gitvault_api_audit::routes;
use gitvault_audit::entry::{prepare, AuditEvent, Invalidation, Named, NoGeo, RepoRef, RequestContext};
use gitvault_audit::events;
use gitvault_audit::redact::Deployment;
use gitvault_audit::search::{SearchError, Target};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_orgs::{Business, BusinessId, MemberRole, OrgId, OrgStore, Organization, UserId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemAudit<Api>;

#[derive(Debug)]
struct Pat;
impl CredentialGrant for Pat {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

const OWNER: u64 = 10;
const MEMBER: u64 = 11;
const ORG: u64 = 100;
const BIZ: u64 = 5;

fn ctx(actor: u64, login: &str) -> RequestContext {
    RequestContext {
        actor: Some(Named::new(login, actor)),
        actor_ip: Some("88.1.2.3".into()),
        user_agent: Some("curl/8".into()),
        request_id: Some("req".into()),
        from: Some("Api::Repositories#POST".into()),
        ..Default::default()
    }
}

fn org() -> Option<Named> {
    Some(Named::new("acme", ORG))
}
fn biz() -> Option<Named> {
    Some(Named::new("acme-corp", BIZ))
}

/// Inserts an entry `secs_ago` seconds before the backend clock.
fn add(b: &B, mut ev: AuditEvent, id: &str, secs_ago: i64) {
    ev.document_id = Some(id.into());
    let now = b.clock.load(std::sync::atomic::Ordering::SeqCst);
    b.log.insert(prepare(ev.business(biz()), &ctx(OWNER, "octocat"), now - secs_ago * 1000, &NoGeo));
}

async fn setup() -> (Arc<B>, Router) {
    let authn = MemTokens::default();
    authn.insert("owner", OWNER);
    authn.insert("member", MEMBER);
    authn.insert_principal("pat", Principal::with_grant(OWNER, Arc::new(Pat)));
    let api = Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: MemGrants::default(),
        authn,
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
    };
    let b = Arc::new(MemAudit::new(api));
    let mut o = Organization::new(OrgId(ORG), "acme", UserId(OWNER));
    o.add_member(UserId(MEMBER), MemberRole::Member).unwrap();
    o.business = Some(BusinessId(BIZ));
    b.orgs.create_org(&o).await.unwrap();
    let business = Business::new(BusinessId(BIZ), "Acme Corp", "acme-corp", UserId(OWNER)).unwrap();
    b.orgs.create_business(&business).await.unwrap();
    b.enterprise_plan_orgs.lock().unwrap().insert(ORG);

    let private = RepoRef::new("acme/secret", 1, false);
    let public = RepoRef::new("acme/open", 2, true);
    add(&b, events::repo_create(&private, org(), "private"), "a1", 50);
    add(&b, events::repo_create(&public, org(), "public"), "a2", 40);
    add(&b, events::team(Named::new("acme", ORG), "acme/devs", 3, &events::TeamChange::Create), "a3", 30);
    add(&b, events::git_push(&private, org(), None, "refs/heads/main", "0", "1"), "g1", 20);
    add(&b, events::repo_destroy(&private, org(), "private"), "a4", 10);
    let mut hidden = events::repo_rename(&private, org(), "private", "old");
    hidden.document_id = Some("h1".into());
    let mut e = prepare(hidden, &ctx(OWNER, "octocat"), b.now_ms() - 5_000, &NoGeo);
    e.invalid = Some(Invalidation { actor: "staff".into(), reason: "test".into(), at: 1 });
    b.log.insert(e);
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

trait Now {
    fn now_ms(&self) -> i64;
}
impl Now for B {
    fn now_ms(&self) -> i64 {
        self.clock.load(std::sync::atomic::Ordering::SeqCst)
    }
}

async fn get(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method("GET").uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, v)
}

async fn raw(app: &Router, uri: &str, token: &str) -> String {
    let req = Request::builder().uri(uri).header("authorization", format!("token {token}"));
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|e| e["_document_id"].as_str().unwrap().to_owned()).collect()
}

fn err(status: u16, message: &str) -> Value {
    json!({ "message": message, "documentation_url": "https://docs.test/rest", "status": status.to_string() })
}

#[tokio::test]
async fn owner_reads_web_events_newest_first() {
    let (_b, app) = setup().await;
    let (s, h, v) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(ids(&v), ["a4", "a3", "a2", "a1"]);
    assert!(h.get("link").is_none());
    // Field order (from the raw body; `Value` re-sorts keys) and the cloud
    // allowlist: no actor_ip, from or category_type.
    let first = v[0].as_object().unwrap();
    let body = raw(&app, "/organizations/100/audit-log", "owner").await;
    let obj = &body[..body.find('}').unwrap()];
    let mut keys: Vec<&str> = first.keys().map(|k| k.as_str()).collect();
    keys.sort_by_key(|k| obj.find(&format!("\"{k}\":")).unwrap());
    assert_eq!(
        keys,
        [
            "@timestamp", "action", "actor", "actor_id", "actor_is_bot", "business", "business_id", "created_at",
            "_document_id", "operation_type", "org", "org_id", "public_repo", "repo", "repo_id", "request_id",
            "user_agent", "visibility"
        ]
    );
    assert_eq!(first["action"], "repo.destroy");
    assert_eq!(first["operation_type"], "remove");
    assert_eq!(first["actor"], "octocat");
}

#[tokio::test]
async fn cursors_page_both_ways() {
    let (_b, app) = setup().await;
    let (s, h, v) = get(&app, "/organizations/100/audit-log?per_page=2", Some("owner")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(ids(&v), ["a4", "a3"]);
    let link = h["link"].to_str().unwrap().to_owned();
    assert!(link.starts_with("<https://api.test/organizations/100/audit-log?per_page=2&after="), "{link}");
    assert!(link.ends_with("&before=>; rel=\"next\""), "{link}");
    let next = link.trim_start_matches('<').split('>').next().unwrap().trim_start_matches("https://api.test").to_owned();
    let (_, h2, v2) = get(&app, &next, Some("owner")).await;
    assert_eq!(ids(&v2), ["a2", "a1"]);
    let link2 = h2["link"].to_str().unwrap().to_owned();
    assert!(!link2.contains("rel=\"next\""));
    // Existing keys keep their position (Ruby Hash#merge).
    assert!(link2.contains("per_page=2&after=&before=>; rel=\"first\""), "{link2}");
    let prev = link2.split(", ").find(|l| l.ends_with("rel=\"prev\"")).unwrap();
    let prev = prev.trim_start_matches('<').split('>').next().unwrap().trim_start_matches("https://api.test").to_owned();
    let (_, _, v3) = get(&app, &prev, Some("owner")).await;
    assert_eq!(ids(&v3), ["a4", "a3"]);
    let (_, _, asc) = get(&app, "/organizations/100/audit-log?order=asc", Some("owner")).await;
    assert_eq!(ids(&asc), ["a1", "a2", "a3", "a4"]);
    let (s, _, body) = get(&app, "/organizations/100/audit-log?after=%21%21", Some("owner")).await;
    assert_eq!((s, body), (StatusCode::BAD_REQUEST, err(400, "The supplied query is invalid")));
}

#[tokio::test]
async fn include_selects_git_and_web_events() {
    let (_b, app) = setup().await;
    let (_, _, git) = get(&app, "/organizations/100/audit-log?include=git", Some("owner")).await;
    assert_eq!(ids(&git), ["g1"]);
    let push = git[0].as_object().unwrap();
    assert_eq!(push["repository"], "acme/secret");
    assert_eq!(push["repository_public"], false);
    assert!(!push.contains_key("ref"));
    assert!(!push.contains_key("operation_type"));
    let (_, _, all) = get(&app, "/organizations/100/audit-log?include=all", Some("owner")).await;
    assert_eq!(ids(&all), ["a4", "g1", "a3", "a2", "a1"]);
    let (_, _, other) = get(&app, "/organizations/100/audit-log?include=bogus", Some("owner")).await;
    assert_eq!(ids(&other).len(), 4);
}

#[tokio::test]
async fn phrases_filter_and_invalid_phrases_are_400() {
    let (_b, app) = setup().await;
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=action%3Arepo.create", Some("owner")).await;
    assert_eq!(ids(&v), ["a2", "a1"]);
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=action%3Arepo+-repo%3Aacme%2Fopen", Some("owner")).await;
    assert_eq!(ids(&v), ["a4", "a1"]);
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=actor%3Anobody", Some("owner")).await;
    assert_eq!(ids(&v), Vec::<String>::new());
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=created%3A2024-05-20", Some("owner")).await;
    assert_eq!(ids(&v).len(), 4);
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=created%3A%3C2024-05-01", Some("owner")).await;
    assert!(ids(&v).is_empty());
    let (s, _, body) = get(&app, "/organizations/100/audit-log?phrase=created%3A%3E%3D2024-13-99", Some("owner")).await;
    assert_eq!((s, body), (StatusCode::BAD_REQUEST, err(400, "The supplied query is invalid")));
}

#[tokio::test]
async fn owner_only_access() {
    let (b, app) = setup().await;
    let url = "/organizations/100/audit-log";
    let forbid = err(403, "Must have admin rights to Repository.");
    assert_eq!(get(&app, url, Some("member")).await.2, forbid);
    let (s, _, body) = get(&app, url, None).await;
    assert_eq!((s, body), (StatusCode::FORBIDDEN, forbid));
    let (s, _, body) = get(&app, url, Some("pat")).await;
    assert_eq!((s, body), (StatusCode::FORBIDDEN, err(403, "Resource not accessible by personal access token")));
    b.scoped_credentials.lock().unwrap().insert(OWNER);
    assert_eq!(get(&app, url, Some("pat")).await.0, StatusCode::OK);
    let (s, _, body) = get(&app, url, Some("bogus")).await;
    assert_eq!((s, body["message"].clone()), (StatusCode::UNAUTHORIZED, json!("Bad credentials")));
}

#[tokio::test]
async fn not_found_cases() {
    let (b, app) = setup().await;
    let nf = err(404, "Not Found");
    assert_eq!(get(&app, "/organizations/999/audit-log", Some("owner")).await.2, nf);
    assert_eq!(get(&app, "/organizations/acme/audit-log", Some("owner")).await.2, nf);
    // Not on the enterprise plan.
    b.enterprise_plan_orgs.lock().unwrap().clear();
    let (s, _, body) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert_eq!((s, body), (StatusCode::NOT_FOUND, nf.clone()));
    assert_eq!(get(&app, "/enterprises/9/audit-log", Some("owner")).await.2, nf);
}

#[tokio::test]
async fn deployment_switches() {
    let (b, _) = setup().await;
    // Cloud without the query service: no audit log API.
    let mut cloud_off = MemAudit::new(clone_api(&b));
    cloud_off.settings.query_service_enabled = false;
    let (cloud_off, app) = share(cloud_off, &b).await;
    assert_eq!(get(&app, "/organizations/100/audit-log", Some("owner")).await.0, StatusCode::NOT_FOUND);
    drop(cloud_off);
    // A server without git events: web works without the plan check, git is 404.
    let mut server = MemAudit::new(clone_api(&b));
    server.settings.deployment = Deployment::Server;
    server.settings.query_service_enabled = false;
    let (server, app) = share(server, &b).await;
    server.enterprise_plan_orgs.lock().unwrap().clear();
    let (s, _, v) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert_eq!(s, StatusCode::OK);
    // Server deployments show every field, and the IP (can_show_ip) for
    // disclosable entries only.
    let a4 = v[0].as_object().unwrap();
    assert_eq!(a4["from"], "Api::Repositories#POST");
    assert_eq!(a4["actor_ip"], "88.1.2.3");
    let a2 = v[2].as_object().unwrap();
    assert_eq!(a2["_document_id"], "a2");
    assert!(!a2.contains_key("actor_ip"));
    assert_eq!(get(&app, "/organizations/100/audit-log?include=git", Some("owner")).await.0, StatusCode::NOT_FOUND);
}

fn clone_api(_b: &B) -> Api {
    let authn = MemTokens::default();
    authn.insert("owner", OWNER);
    Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: MemGrants::default(),
        authn,
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
    }
}

/// Copies orgs, plan and entries from `from` into `to` and mounts it.
async fn share(to: B, from: &B) -> (Arc<B>, Router) {
    for id in [ORG] {
        let o = from.orgs.get_org(OrgId(id)).await.unwrap();
        to.orgs.create_org(&o).await.unwrap();
    }
    to.orgs.create_business(&from.orgs.get_business(BusinessId(BIZ)).await.unwrap()).await.unwrap();
    to.enterprise_plan_orgs.lock().unwrap().insert(ORG);
    for e in from.log.all() {
        to.log.insert(e);
    }
    let to = Arc::new(to);
    let app = routes::<B>().with_state(to.clone());
    (to, app)
}

#[tokio::test]
async fn ip_disclosure_follows_the_target_setting_and_entry_rules() {
    let (b, app) = setup().await;
    let (_, _, v) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert!(v.as_array().unwrap().iter().all(|e| e.get("actor_ip").is_none()));
    b.ip_disclosure.lock().unwrap().push(Target::Organization(ORG));
    let (_, _, v) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    let ip = |id: &str| v.as_array().unwrap().iter().find(|e| e["_document_id"] == id).unwrap().get("actor_ip").cloned();
    assert_eq!(ip("a1"), Some(json!("88.1.2.3"))); // private repository
    assert_eq!(ip("a2"), None); // public repository
    assert_eq!(ip("a3"), Some(json!("88.1.2.3"))); // no repository; team.create is IP-safe
    // ip: is ignored for organizations.
    let (_, _, v) = get(&app, "/organizations/100/audit-log?phrase=ip%3A9.9.9.9", Some("owner")).await;
    assert_eq!(ids(&v).len(), 4);
    // Managed-user enterprises always disclose.
    b.emu_businesses.lock().unwrap().insert(BIZ);
    let (_, _, v) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert!(v.as_array().unwrap().iter().all(|e| e["actor_ip"] == "88.1.2.3"));
}

#[tokio::test]
async fn enterprise_log() {
    let (b, app) = setup().await;
    let (s, _, v) = get(&app, "/enterprises/5/audit-log", Some("owner")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(ids(&v), ["a4", "a3", "a2", "a1"]);
    assert_eq!(v[0]["business"], "acme-corp");
    assert_eq!(get(&app, "/enterprises/5/audit-log", Some("member")).await.2, err(403, "Must have admin rights to Repository."));
    // IP queries work for enterprises with disclosure.
    b.ip_disclosure.lock().unwrap().push(Target::Business(BIZ));
    let (_, _, v) = get(&app, "/enterprises/5/audit-log?phrase=ip%3A9.9.9.9", Some("owner")).await;
    assert!(ids(&v).is_empty());
    let (_, _, v) = get(&app, "/enterprises/5/audit-log?phrase=ip%3A88.1.2.3+action%3Ateam", Some("owner")).await;
    assert_eq!(ids(&v), ["a3"]);
}

#[tokio::test]
async fn history_limits_and_errors() {
    let (b, app) = setup().await;
    // Five months old: outside the organization's limited history even when
    // asked for, but reachable from the enterprise log.
    add(&b, events::repo_create(&RepoRef::new("acme/old", 9, false), org(), "private"), "old", 150 * 86_400);
    let url = "/organizations/100/audit-log?phrase=created%3A2023-01-01..2024-12-31";
    assert!(!ids(&get(&app, url, Some("owner")).await.2).contains(&"old".to_string()));
    let url = "/enterprises/5/audit-log?phrase=created%3A2023-01-01..2024-12-31";
    assert!(ids(&get(&app, url, Some("owner")).await.2).contains(&"old".to_string()));
    // Default window (three months) hides it from the enterprise too.
    assert!(!ids(&get(&app, "/enterprises/5/audit-log", Some("owner")).await.2).contains(&"old".to_string()));

    *b.log.cost.lock().unwrap() = Some(3);
    let (_, h, _) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert_eq!(h["x-auditlog-query-cost"], "3");
    *b.log.fail.lock().unwrap() = Some(SearchError::RateLimited);
    let (s, _, body) = get(&app, "/organizations/100/audit-log", Some("owner")).await;
    assert_eq!(
        (s, body),
        (StatusCode::TOO_MANY_REQUESTS, err(429, "You can't perform that action at this time. Please try again later."))
    );
    *b.log.fail.lock().unwrap() = Some(SearchError::Unavailable);
    assert_eq!(get(&app, "/organizations/100/audit-log", Some("owner")).await.0, StatusCode::INTERNAL_SERVER_ERROR);
}
