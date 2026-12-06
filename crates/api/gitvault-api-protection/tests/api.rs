use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_protection::memory::MemProtection;
use gitvault_api_protection::ruleset::RulesetSource;
use gitvault_api_protection::{branch_routes, routes, RepoPolicy, RuleSuite, TeamSummary};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::{ProtectionStore, RepoInfo, RulesetStore};
use gitvault_core::refs::{Oid, RefName};
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemProtection<Api>;

#[derive(Debug)]
struct NoScopes;
impl CredentialGrant for NoScopes {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

const ADMIN: u64 = 10;
const READER: u64 = 11;
const SHA: &str = "1111111111111111111111111111111111111111";

fn repo_info(id: u64, owner: &str, name: &str) -> RepoInfo {
    RepoInfo {
        id: RepoId::new(id).unwrap(),
        owner_login: owner.into(),
        name: name.into(),
        default_branch: "main".into(),
        archived: false,
        locked: false,
        merge_queue_enabled: false,
    }
}

/// Repository 1 `octo/hello` is personal; repository 2 `acme/widgets`
/// belongs to organization 100, owned by ADMIN.
async fn setup() -> (Arc<B>, Router) {
    let r1 = RepoId::new(1).unwrap();
    let r2 = RepoId::new(2).unwrap();
    let directory = MemDirectory::default();
    directory.insert(repo_info(1, "octo", "hello"));
    directory.insert(repo_info(2, "acme", "widgets"));
    let authz = MemGrants::default();
    for r in [r1, r2] {
        authz.grant(ADMIN, Action::ReadRefs, r);
        authz.grant(ADMIN, Action::WriteRef, r);
        authz.grant(ADMIN, Action::AdminRepo, r);
        authz.grant(READER, Action::ReadRefs, r);
    }
    let authn = MemTokens::default();
    authn.insert("admin", ADMIN);
    authn.insert("reader", READER);
    authn.insert_principal("pat", Principal::with_grant(ADMIN, Arc::new(NoScopes)));
    let refs = MemRefs::default();
    for r in [r1, r2] {
        for b in ["main", "dev", "release/1.0", "feature"] {
            refs.set(r, &RefName::new(&format!("refs/heads/{b}")).unwrap(), Oid::new(SHA).unwrap());
        }
    }
    // A branch whose name ends in a protection suffix.
    refs.set(r1, &RefName::new("refs/heads/odd/protection").unwrap(), Oid::new(SHA).unwrap());
    let api = Deps {
        refs,
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz,
        authn,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
    };
    let b = Arc::new(MemProtection::new(api));
    let mut org = Organization::new(OrgId(100), "acme", UserId(ADMIN));
    org.add_member(UserId(READER), MemberRole::Member).unwrap();
    b.orgs.create_org(&org).await.unwrap();
    b.policy.set_repo(r2, RepoPolicy { owner_org: Some(100), supports_evaluate: true, ..RepoPolicy::default() });
    b.rulesets.link_repo(repo_info(2, "acme", "widgets"), Some(100));
    b.rulesets.link_repo(repo_info(1, "octo", "hello"), None);
    b.actors.add_user(ADMIN, "admin");
    b.actors.add_user(READER, "reader");
    b.actors.add_team(
        TeamSummary {
            id: 7,
            node_id: "T_7".into(),
            organization_id: 100,
            org_login: "acme".into(),
            name: "Core".into(),
            slug: "core".into(),
            description: None,
            privacy: "closed".into(),
            notification_setting: "notifications_enabled".into(),
            permission: "push".into(),
            parent: None,
        },
        vec![r2],
    );
    b.actors.org_repos.lock().unwrap().push((100, "widgets".into(), r2));
    let app = routes::<B>().merge(branch_routes::<B>()).with_state(b.clone());
    (b, app)
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": "https://docs.test/rest", "status": status.to_string()})
}

fn full_protection() -> Value {
    json!({
        "required_status_checks": {"strict": true, "contexts": ["ci"]},
        "enforce_admins": true,
        "required_pull_request_reviews": {"dismiss_stale_reviews": true, "required_approving_review_count": 2},
        "restrictions": null
    })
}

// ------------------------------------------------------------ protection

#[tokio::test]
async fn put_then_get_protection_in_legacy_order() {
    let (b, app) = setup().await;
    let (s, _, body) = call(&app, "PUT", "/repositories/1/branches/main/protection", Some("admin"), Some(full_protection())).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let base = "https://api.test/repos/octo/hello/branches/main/protection";
    let expected = format!(
        concat!(
            r#"{{"url":"{b}","required_status_checks":{{"url":"{b}/required_status_checks","strict":true,"contexts":["ci"],"#,
            r#""contexts_url":"{b}/required_status_checks/contexts","checks":[{{"context":"ci","app_id":null}}]}},"#,
            r#""required_pull_request_reviews":{{"url":"{b}/required_pull_request_reviews","dismiss_stale_reviews":true,"#,
            r#""require_code_owner_reviews":false,"require_last_push_approval":false,"required_approving_review_count":2}},"#,
            r#""required_signatures":{{"url":"{b}/required_signatures","enabled":false}},"#,
            r#""enforce_admins":{{"url":"{b}/enforce_admins","enabled":true}},"#,
            r#""required_linear_history":{{"enabled":false}},"allow_force_pushes":{{"enabled":false}},"#,
            r#""allow_deletions":{{"enabled":false}},"block_creations":{{"enabled":false}},"#,
            r#""required_conversation_resolution":{{"enabled":false}},"lock_branch":{{"enabled":false}},"#,
            r#""allow_fork_syncing":{{"enabled":false}}}}"#
        ),
        b = base
    );
    assert_eq!(body, expected);
    let (s, _, got) = call(&app, "GET", "/repositories/1/branches/main/protection", Some("reader"), None).await;
    // Reading protection needs admin.
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(j(&got), err(404, "Not Found"));
    let (s, _, got) = call(&app, "GET", "/repositories/1/branches/main/protection", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(got, expected);
    // What ref updates enforce.
    let core = b.protections.protections(RepoId::new(1).unwrap()).await.unwrap();
    assert_eq!(core.len(), 1);
}

#[tokio::test]
async fn protection_errors() {
    let (_, app) = setup().await;
    let uri = "/repositories/1/branches/main/protection";
    let (s, _, body) = call(&app, "GET", uri, None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{body}");
    let (s, _, body) = call(&app, "GET", uri, Some("bogus"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{body}");
    let (s, _, body) = call(&app, "GET", uri, Some("pat"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{body}");
    let (s, _, body) = call(&app, "GET", uri, Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Branch not protected")));
    let (s, _, body) = call(&app, "GET", "/repositories/1/branches/nope/protection", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Branch not found")));
    let (s, _, body) = call(&app, "PUT", uri, Some("admin"), Some(json!({"enforce_admins": true}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(j(&body)["message"].as_str().unwrap().starts_with("Invalid request.\n\n"), "{body}");
    // Restrictions on a personal repository.
    let mut v = full_protection();
    v["restrictions"] = json!({"users": [], "teams": []});
    let (s, _, body) = call(&app, "PUT", uri, Some("admin"), Some(v)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["errors"], json!(["Only organization repositories can have users and team restrictions"]));
    // Malformed JSON.
    let req = Request::builder().method("PUT").uri(uri).header("authorization", "token admin").body(Body::from("{")).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn plan_and_policy_gates() {
    let (b, app) = setup().await;
    let r1 = RepoId::new(1).unwrap();
    b.policy.set_repo(r1, RepoPolicy { plan_supports_protected_branches: false, ..RepoPolicy::default() });
    let (s, _, body) = call(&app, "GET", "/repositories/1/branches/main/protection", Some("admin"), None).await;
    assert_eq!(
        (s, j(&body)),
        (StatusCode::FORBIDDEN, err(403, "Upgrade to GitVault Pro or make this repository public to enable this feature."))
    );
    b.policy.set_repo(r1, RepoPolicy { can_update_protected_branches: false, ..RepoPolicy::default() });
    let (s, _, body) = call(&app, "PUT", "/repositories/1/branches/main/protection", Some("admin"), Some(full_protection())).await;
    assert_eq!((s, j(&body)), (StatusCode::FORBIDDEN, err(403, "Protected branch updating is disabled on this repository.")));
}

#[tokio::test]
async fn wildcard_rule_is_copied_on_modification() {
    let (b, app) = setup().await;
    let (s, _, body) = call(&app, "PUT", "/repositories/1/branches/release%2F1.0/protection", Some("admin"), Some(full_protection())).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    // Rename the stored rule to a pattern.
    let mut rec = b.protections.all().remove(0);
    rec.name = "release/*".into();
    gitvault_api_protection::ProtectionWriter::save(&b.protections, rec).await.unwrap();
    let (s, _, body) = call(&app, "POST", "/repositories/1/branches/release/1.0/protection/required_signatures", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(j(&body)["enabled"], json!(true));
    let names: Vec<String> = b.protections.all().into_iter().map(|r| r.name).collect();
    assert_eq!(names, vec!["release/*", "release/1.0"]);
}

#[tokio::test]
async fn status_check_contexts() {
    let (_, app) = setup().await;
    call(&app, "PUT", "/repositories/1/branches/main/protection", Some("admin"), Some(full_protection())).await;
    let base = "/repositories/1/branches/main/protection/required_status_checks/contexts";
    let (s, _, body) = call(&app, "POST", base, Some("admin"), Some(json!(["lint"]))).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, r#"["ci","lint"]"#));
    let (s, _, body) = call(&app, "POST", base, Some("admin"), Some(json!({"contexts": ["ci"]}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["errors"], json!([{"resource": "RequiredStatusCheck", "code": "already_exists", "field": "context"}]));
    let (s, _, body) = call(&app, "PUT", base, Some("admin"), Some(json!(["build"]))).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, r#"["build"]"#));
    let (s, _, body) = call(&app, "DELETE", base, Some("admin"), Some(json!(["build"]))).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, "[]"));
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/branches/main/protection/required_status_checks", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, body) = call(&app, "GET", base, Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Required status checks not enabled")));
}

#[tokio::test]
async fn org_restrictions_and_teams() {
    let (_, app) = setup().await;
    let mut v = full_protection();
    v["restrictions"] = json!({"users": ["admin"], "teams": ["core", "missing"]});
    let (s, _, body) = call(&app, "PUT", "/repositories/2/branches/main/protection", Some("admin"), Some(v)).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let r = &j(&body)["restrictions"];
    assert_eq!(r["users"][0]["login"], json!("admin"));
    assert_eq!(r["teams"][0]["slug"], json!("core"));
    assert_eq!(r["teams"][0]["url"], json!("https://api.test/organizations/100/team/7"));
    let base = "/repositories/2/branches/main/protection/restrictions";
    let (s, _, body) = call(&app, "DELETE", &format!("{base}/teams"), Some("admin"), Some(json!({"teams": ["core"]}))).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, "[]"));
    let (s, _, _) = call(&app, "DELETE", base, Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, body) = call(&app, "GET", base, Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Push restrictions not enabled")));
}

#[tokio::test]
async fn reviews_signatures_admins_and_delete() {
    let (b, app) = setup().await;
    call(&app, "PUT", "/repositories/1/branches/main/protection", Some("admin"), Some(full_protection())).await;
    let p = "/repositories/1/branches/main/protection";
    let (s, _, body) =
        call(&app, "PATCH", &format!("{p}/required_pull_request_reviews"), Some("admin"), Some(json!({"dismissal_restrictions": {"users": []}}))).await;
    assert_eq!(
        (s, j(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            err(422, "Dismissal restrictions are supported only for repositories owned by an organization.")
        )
    );
    let (s, _, body) =
        call(&app, "PATCH", &format!("{p}/required_pull_request_reviews"), Some("admin"), Some(json!({"required_approving_review_count": 3}))).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(j(&body)["required_approving_review_count"], json!(3));
    let (s, _, _) = call(&app, "DELETE", &format!("{p}/enforce_admins"), Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, body) = call(&app, "GET", &format!("{p}/enforce_admins"), Some("admin"), None).await;
    assert_eq!(body, r#"{"url":"https://api.test/repos/octo/hello/branches/main/protection/enforce_admins","enabled":false}"#);
    assert_eq!(s, StatusCode::OK);
    let (s, _, _) = call(&app, "DELETE", p, Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(b.protections.all().is_empty());
}

#[tokio::test]
async fn suffix_branch_passes_and_push_control() {
    let (b, _) = setup().await;
    // `odd/protection` is a branch and `odd` is not: the protection route passes.
    let authed = gitvault_api::shared::request::Authed::default();
    let headers = HeaderMap::new();
    let r = gitvault_api_protection::dispatch_branch_suffix(&*b, &axum::http::Method::GET, &authed, &headers, "1", "odd/protection", b"").await;
    assert!(r.is_none());
    let r = gitvault_api_protection::dispatch_branch_suffix(&*b, &axum::http::Method::POST, &authed, &headers, "1", "main/protection", b"").await;
    assert!(r.is_none(), "POST is not defined for /protection");
    let (_, app) = setup().await;
    let (s, _, body) = call(&app, "GET", "/repositories/1/branches/main/push_control", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        format!(
            concat!(
                r#"{{"name":"main","commit":{{"sha":"{sha}","url":"https://api.test/repos/octo/hello/commits/{sha}"}},"#,
                r#""protected":false,"pattern":null,"required_signatures":false,"required_status_checks":[],"#,
                r#""required_approving_review_count":0,"required_linear_history":false,"allow_actor":false,"#,
                r#""allow_deletions":true,"allow_force_pushes":true,"block_creations":false}}"#
            ),
            sha = SHA
        )
    );
}

// --------------------------------------------------------------- rulesets

fn ruleset_body() -> Value {
    json!({
        "name": "main rules",
        "target": "branch",
        "enforcement": "active",
        "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
        "rules": [{"type": "deletion"}, {"type": "non_fast_forward"}],
        "bypass_actors": [{"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"}]
    })
}

#[tokio::test]
async fn repo_ruleset_crud() {
    let (b, app) = setup().await;
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(ruleset_body())).await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    // serde_json sorts keys when parsing: check the raw order.
    assert!(body.starts_with(r#"{"id":1,"name":"main rules","target":"branch","source_type":"Repository","source":"octo/hello","enforcement":"active","conditions":{"ref_name":{"#), "{body}");
    assert!(body.contains(r#""rules":[{"type":"deletion"},{"type":"non_fast_forward"}],"node_id":"RRS_"#), "{body}");
    assert!(body.contains(r#""bypass_actors":[{"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}],"current_user_can_bypass":"always","_links":{"self":{"href":"https://api.test/repos/octo/hello/rulesets/1"},"html":{"href":"https://gitvault.com/octo/hello/rules/1"}}}"#), "{body}");
    // Enforcement follows.
    let core = b.rulesets.rulesets(RepoId::new(1).unwrap()).await.unwrap();
    assert_eq!(core.rulesets.len(), 1);

    // A reader sees it without bypass actors.
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/1", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!body.contains("bypass_actors"));
    assert!(body.contains(r#""current_user_can_bypass":"never""#));

    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j(&body).as_array().unwrap().len(), 1);
    assert!(body.contains(r#""enforcement":"active","node_id":"RRS_"#), "{body}");

    let (s, _, body) = call(&app, "GET", "/repositories/1/rules/branches/main", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        body,
        r#"[{"type":"deletion","ruleset_source_type":"Repository","ruleset_source":"octo/hello","ruleset_id":1},{"type":"non_fast_forward","ruleset_source_type":"Repository","ruleset_source":"octo/hello","ruleset_id":1}]"#
    );
    let (_, _, body) = call(&app, "GET", "/repositories/1/rules/branches/dev", Some("reader"), None).await;
    assert_eq!(body, "[]");

    let (s, _, body) = call(&app, "PUT", "/repositories/1/rulesets/1", Some("admin"), Some(json!({"enforcement": "disabled"}))).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(j(&body)["enforcement"], json!("disabled"));

    let (s, _, _) = call(&app, "DELETE", "/repositories/1/rulesets/1", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/1", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Not Found")));
}

#[tokio::test]
async fn repo_ruleset_validation() {
    let (_, app) = setup().await;
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(json!({"target": "nope"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body)["message"],
        json!("Invalid request.\n\nInvalid input: object is missing required keys: name, enforcement.\nInvalid property /target: `nope` is not a possible value. Must be one of the following: branch, tag, push.")
    );
    let mut v = ruleset_body();
    v["rules"] = json!([{"type": "bogus"}]);
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(v)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["errors"], json!(["Invalid rule 'bogus': rule type is not supported"]));
    let mut v = ruleset_body();
    v["enforcement"] = json!("evaluate");
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(v)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body)["errors"],
        json!(["Enforcement evaluate option is not supported on this plan. Please upgrade to Enterprise to enable it."])
    );
    call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(ruleset_body())).await;
    let mut v = ruleset_body();
    v["name"] = json!("MAIN RULES");
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(v)).await;
    assert_eq!((s, j(&body)["errors"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!(["Name must be unique"])));
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets?targets=branch,nope", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Invalid target found")));
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("reader"), Some(ruleset_body())).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Not Found")));
    let (s, _, _) = call(&app, "POST", "/repositories/1/rulesets", Some("pat"), Some(ruleset_body())).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _, _) = call(&app, "GET", "/repositories/1/rulesets", Some("bogus"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn ruleset_limit() {
    let (b, _) = setup().await;
    let mut inner = Arc::try_unwrap(b).ok().expect("single owner");
    inner.settings.ruleset_limit = 1;
    let b = Arc::new(inner);
    let app = routes::<B>().with_state(b.clone());
    let (s, _, _) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(ruleset_body())).await;
    assert_eq!(s, StatusCode::CREATED);
    let mut v = ruleset_body();
    v["name"] = json!("second");
    let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(v)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body),
        json!({"message": "Validation Failed", "errors": "The ruleset limit has been reached.", "documentation_url": "https://docs.test/rest", "status": "422"})
    );
}

#[tokio::test]
async fn org_rulesets_apply_to_repositories() {
    let (_, app) = setup().await;
    let body = json!({
        "name": "org rules",
        "enforcement": "active",
        "conditions": {
            "ref_name": {"include": ["~ALL"], "exclude": []},
            "repository_name": {"include": ["wid*"], "exclude": []}
        },
        "rules": [{"type": "creation"}]
    });
    let (s, _, resp) = call(&app, "POST", "/organizations/100/rulesets", Some("reader"), Some(body.clone())).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{resp}");
    let (s, _, resp) = call(&app, "POST", "/organizations/100/rulesets", Some("admin"), Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{resp}");
    assert!(resp.contains(r#""source_type":"Organization","source":"acme""#), "{resp}");
    assert!(resp.contains(r#""html":{"href":"https://gitvault.com/organizations/acme/settings/rules/1"}"#), "{resp}");

    let (_, _, resp) = call(&app, "GET", "/repositories/2/rules/branches/dev", Some("reader"), None).await;
    assert_eq!(resp, r#"[{"type":"creation","ruleset_source_type":"Organization","ruleset_source":"acme","ruleset_id":1}]"#);
    let (_, _, resp) = call(&app, "GET", "/repositories/2/rulesets?includes_parents=false", Some("reader"), None).await;
    assert_eq!(resp, "[]");
    let (_, _, resp) = call(&app, "GET", "/repositories/2/rulesets", Some("reader"), None).await;
    assert_eq!(j(&resp)[0]["source"], json!("acme"));
    let (_, _, resp) = call(&app, "GET", "/repositories/1/rules/branches/dev", Some("reader"), None).await;
    assert_eq!(resp, "[]");

    let (s, _, resp) = call(&app, "GET", "/organizations/100/rulesets", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j(&resp).as_array().unwrap().len(), 1);
    let (s, _, _) = call(&app, "DELETE", "/organizations/100/rulesets/1", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "GET", "/organizations/999/rulesets", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ruleset_list_pagination() {
    let (_, app) = setup().await;
    for i in 0..3 {
        let mut v = ruleset_body();
        v["name"] = json!(format!("r{i}"));
        let (s, _, body) = call(&app, "POST", "/repositories/1/rulesets", Some("admin"), Some(v)).await;
        assert_eq!(s, StatusCode::CREATED, "{body}");
    }
    let (s, h, body) = call(&app, "GET", "/repositories/1/rulesets?per_page=2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j(&body).as_array().unwrap().len(), 2);
    assert_eq!(
        h.get("link").unwrap(),
        r#"<https://api.test/repositories/1/rulesets?per_page=2&page=2>; rel="next", <https://api.test/repositories/1/rulesets?per_page=2&page=2>; rel="last""#
    );
}

fn suite(id: u64, result: &str) -> RuleSuite {
    RuleSuite {
        id,
        actor_id: Some(ADMIN),
        actor_name: Some("admin".into()),
        before_sha: SHA.into(),
        after_sha: SHA.into(),
        ref_name: "refs/heads/main".into(),
        repository_id: 1,
        repository_name: "hello".into(),
        pushed_at: 1_700_000_000,
        result: result.into(),
        evaluation_result: None,
        rule_evaluations: Vec::new(),
    }
}

#[tokio::test]
async fn rule_suites() {
    let (b, app) = setup().await;
    let src = RulesetSource::Repository(RepoId::new(1).unwrap());
    for i in 1..=3 {
        b.suites.insert(src, suite(i, if i == 2 { "fail" } else { "pass" }));
    }
    let (s, h, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites?per_page=1&page=2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        format!(
            concat!(
                r#"[{{"id":2,"actor_id":10,"actor_name":"admin","before_sha":"{sha}","after_sha":"{sha}","#,
                r#""ref":"refs/heads/main","repository_id":1,"repository_name":"hello","pushed_at":"2023-11-14T22:13:20Z","result":"fail"}}]"#
            ),
            sha = SHA
        )
    );
    assert_eq!(
        h.get("link").unwrap(),
        concat!(
            r#"<https://api.test/repositories/1/rulesets/rule-suites?per_page=1&page=1>; rel="first", "#,
            r#"<https://api.test/repositories/1/rulesets/rule-suites?per_page=1&page=1>; rel="prev", "#,
            r#"<https://api.test/repositories/1/rulesets/rule-suites?per_page=1&page=3>; rel="next""#
        )
    );
    let (_, _, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites?actor_name=ghost", Some("admin"), None).await;
    assert_eq!(body, "[]");
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites?evaluate_status=x", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Invalid evaluate_status. Must be one of: all, active, evaluate")));
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites/2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(body.ends_with(r#""result":"fail","rule_evaluations":[]}"#), "{body}");
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites/99", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::NOT_FOUND, err(404, "Rule suite not found")));
    let (s, _, _) = call(&app, "GET", "/repositories/1/rulesets/rule-suites", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    *b.suites.fail.lock().unwrap() = Some(StorageError::Unavailable);
    let (s, _, body) = call(&app, "GET", "/repositories/1/rulesets/rule-suites", Some("admin"), None).await;
    assert_eq!(
        (s, j(&body)),
        (StatusCode::REQUEST_TIMEOUT, err(408, "This query timed out. Please adjust your filters or try a shorter time period."))
    );
}

#[tokio::test]
async fn org_rule_suites_need_enterprise() {
    let (b, app) = setup().await;
    b.policy.set_org(100, gitvault_api_protection::OrgPolicy { plan_supports_rulesets: true, plan_supports_enterprise_rulesets: false });
    let (s, _, body) = call(&app, "GET", "/organizations/100/rulesets/rule-suites", Some("admin"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::FORBIDDEN, err(403, "Upgrade to GitVault Enterprise to enable this feature.")));
}
