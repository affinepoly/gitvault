//! The checks endpoints through the router with in-memory stores. Expected
//! bodies come from app/api/statuses.rb, check_runs.rb, check_suites.rb,
//! deployments.rb and deployment_statuses.rb.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_checks::memory::MemChecksBackend;
use gitvault_api_checks::{commit_routes, routes};
use gitvault_core::auth::{Action, Authorizer, CredentialGrant, CredentialKind, Decision, Grant, Principal, RepoFacts};
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_core::{Oid, RepoId};
use gitvault_git::compare::{CommitSummary, Signature};

const API: &str = "https://api.gitvault.test";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// `MemGrants` for users; installations in `apps` may read and write.
struct TestAuthz {
    users: MemGrants,
    installations: Mutex<HashSet<u64>>,
}

impl Authorizer for TestAuthz {
    fn decide(&self, p: &Principal, action: Action, repo: RepoId) -> Decision {
        match p {
            Principal::Installation { installation_id, .. } => {
                if self.installations.lock().unwrap().contains(installation_id) {
                    Decision::Allow
                } else {
                    Decision::Deny
                }
            }
            _ => self.users.decide(p, action, repo),
        }
    }
}

#[derive(Debug)]
struct AppGrant;

impl CredentialGrant for AppGrant {
    fn kind(&self) -> CredentialKind {
        CredentialKind::App
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

type Base = Deps<MemRefs, MemDb, MemReconcile, TestAuthz, MemTokens, MemDirectory, MemProtections, MemHooks, MemRulesets>;
type B = MemChecksBackend<Base>;

fn repo(id: u64) -> RepoId {
    RepoId::new(id).unwrap()
}

/// Repo 42 `octo/hello` (private), 43 `octo/public` (public, no grants).
/// Tokens: `writer` (user 1, write on 42), `reader` (user 2, read on 42),
/// `app` (installation 7 of app 70, bot 700), `other-app` (installation 8 of
/// app 80). Both installations may write 42. `main` resolves to SHA.
fn world() -> (Router, Arc<B>) {
    let directory = MemDirectory::default();
    for (id, name) in [(42, "hello"), (43, "public")] {
        directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    let users = MemGrants::default();
    users.grant(1, Action::WriteRef, repo(42));
    users.grant(2, Action::ReadRefs, repo(42));
    users.make_public(repo(43));
    let tokens = MemTokens::default();
    tokens.insert("writer", 1);
    tokens.insert("reader", 2);
    tokens.insert_principal("app", Principal::Installation { installation_id: 7, bot_id: 700, grant: Grant::new(AppGrant) });
    tokens.insert_principal(
        "other-app",
        Principal::Installation { installation_id: 8, bot_id: 800, grant: Grant::new(AppGrant) },
    );
    let base = Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: TestAuthz { users, installations: Mutex::new([7, 8].into_iter().collect()) },
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: MemRulesets::default(),
        config: ApiConfig { api_base: API.into(), docs_base: "https://docs.gitvault.test".into() },
    };
    let b = Arc::new(MemChecksBackend::new(base));
    b.apps.lock().unwrap().extend([(7, 70), (8, 80)]);
    b.public.lock().unwrap().insert(repo(43));
    let sig = Signature { name: "t".into(), email: "t@example.invalid".into(), time: 1_700_000_000 };
    b.commits.insert_summary(
        repo(42),
        CommitSummary {
            oid: Oid::new(SHA).unwrap(),
            tree: Oid::new(&"c".repeat(40)).unwrap(),
            parents: vec![],
            author: sig.clone(),
            committer: sig,
            message: "first".into(),
            signed: false,
        },
    );
    b.commits.insert(repo(42), "main", &Oid::new(SHA).unwrap());
    b.commits.insert(repo(42), "feature/x", &Oid::new(SHA2).unwrap());
    b.commits.insert(repo(43), "main", &Oid::new(SHA).unwrap());
    let app = routes::<B>().merge(commit_routes::<B>()).with_state(b.clone());
    (app, b)
}

struct Res {
    status: StatusCode,
    link: Option<String>,
    body: Value,
    raw: String,
}

async fn call(app: &Router, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map_or(Body::empty(), |b| Body::from(b.to_string()))).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, link, body, raw: String::from_utf8(bytes.to_vec()).unwrap() }
}

/// Top-level keys of a JSON object in wire order.
struct Keys(Vec<String>);

impl<'de> serde::Deserialize<'de> for Keys {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Keys;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Keys, A::Error> {
                let mut out = Vec::new();
                while let Some((k, _)) = m.next_entry::<String, serde::de::IgnoredAny>()? {
                    out.push(k);
                }
                Ok(Keys(out))
            }
        }
        d.deserialize_map(V)
    }
}

fn keys(r: &Res) -> Vec<String> {
    serde_json::from_str::<Keys>(&r.raw).unwrap().0
}

// ------------------------------------------------------------- statuses

#[tokio::test]
async fn create_and_list_statuses() {
    let (app, _) = world();
    let r = call(
        &app,
        "POST",
        &format!("/repositories/42/statuses/{SHA}"),
        Some("writer"),
        Some(json!({"state": "success", "context": "ci", "target_url": "https://ci/1"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["url"], format!("{API}/repos/octo/hello/statuses/{SHA}"));
    assert_eq!(r.body["state"], "success");
    assert_eq!(r.body["context"], "ci");
    assert_eq!(r.body["created_at"], "2023-11-14T22:13:20Z");
    assert!(r.body["node_id"].as_str().unwrap().starts_with("SC_"));
    assert!(r.body.get("creator").is_some());

    // Context defaults to "default".
    let r = call(&app, "POST", &format!("/repositories/42/statuses/{SHA}"), Some("writer"), Some(json!({"state": "pending"}))).await;
    assert_eq!(r.body["context"], "default");

    let r = call(&app, "GET", "/repositories/42/statuses/main?per_page=1", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["context"], "default", "newest first");
    assert_eq!(
        r.link.as_deref(),
        Some(
            "<https://api.gitvault.test/repositories/42/statuses/main?per_page=1&page=2>; rel=\"next\", \
             <https://api.gitvault.test/repositories/42/statuses/main?per_page=1&page=2>; rel=\"last\""
        )
    );

    let r = call(&app, "GET", "/repositories/42/statuses/nope", Some("reader"), None).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::NOT_FOUND, Some("Not Found")));
}

#[tokio::test]
async fn create_status_errors() {
    let (app, _) = world();
    let path = format!("/repositories/42/statuses/{SHA}");
    let r = call(&app, "POST", &path, Some("writer"), Some(json!({"state": "bogus", "context": "ci"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], "Validation Failed");
    assert_eq!(r.body["errors"], "Validation failed: State is not included in the list");
    assert_eq!(keys(&r), ["message", "errors", "documentation_url", "status"]);

    let r = call(&app, "POST", &path, Some("writer"), Some(json!({"state": "success", "context": 5}))).await;
    assert_eq!(r.body["message"], "Invalid value for 'context'. Must be a string.");

    let r = call(&app, "POST", &format!("/repositories/42/statuses/{SHA2}0"), Some("writer"), Some(json!({"state": "success"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], format!("No commit found for SHA: {SHA2}0"));

    let r = call(&app, "POST", &path, Some("writer"), Some(Value::String("x".into()))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Read access is not enough; an unknown token is 401; anonymous on a
    // private repository is 404.
    let r = call(&app, "POST", &path, Some("reader"), Some(json!({"state": "success"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "POST", &path, Some("bogus"), Some(json!({"state": "success"}))).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::UNAUTHORIZED, Some("Bad credentials")));
    let r = call(&app, "GET", "/repositories/42/statuses/main", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn combined_status() {
    let (app, _) = world();
    let path = format!("/repositories/42/statuses/{SHA}");
    for (ctx, state) in [("a", "failure"), ("a", "success"), ("b", "pending")] {
        call(&app, "POST", &path, Some("writer"), Some(json!({"state": state, "context": ctx}))).await;
    }
    let r = call(&app, "GET", "/repositories/42/status/main", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(keys(&r), ["state", "statuses", "sha", "total_count", "repository", "commit_url", "url"]);
    assert_eq!(r.body["state"], "pending");
    assert_eq!(r.body["total_count"], 2);
    assert_eq!(r.body["url"], format!("{API}/repos/octo/hello/commits/{SHA}/status"));
    assert!(r.body["statuses"][0].get("creator").is_none());

    let r = call(&app, "GET", "/repositories/42/status/nope", Some("reader"), None).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::NOT_FOUND, Some("Ref not found")));
}

// ------------------------------------------------------------- check runs

async fn create_run(app: &Router, token: &str, body: Value) -> Res {
    call(app, "POST", "/repositories/42/check-runs", Some(token), Some(body)).await
}

#[tokio::test]
async fn check_run_lifecycle() {
    let (app, _) = world();
    let r = create_run(&app, "app", json!({"name": "build", "head_sha": "main", "output": {"title": "T", "summary": "S"}})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        keys(&r),
        [
            "id", "name", "node_id", "head_sha", "external_id", "url", "html_url", "details_url", "status",
            "conclusion", "started_at", "completed_at", "output", "check_suite", "app", "pull_requests"
        ]
    );
    let id = r.body["id"].as_u64().unwrap();
    assert_eq!(r.body["head_sha"], SHA);
    assert_eq!(r.body["status"], "queued");
    assert_eq!(r.body["external_id"], "");
    assert_eq!(r.body["html_url"], format!("https://gitvault.test/octo/hello/runs/{id}"));
    assert_eq!(r.body["output"]["annotations_url"], format!("{API}/repos/octo/hello/check-runs/{id}/annotations"));

    let r = call(&app, "PATCH", &format!("/repositories/42/check-runs/{id}"), Some("app"), Some(json!({"conclusion": "success"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!((r.body["status"].as_str(), r.body["conclusion"].as_str()), (Some("completed"), Some("success")));
    assert_eq!(r.body["completed_at"], "2023-11-14T22:13:20Z");

    let r = call(&app, "GET", &format!("/repositories/42/check-runs/{id}"), Some("reader"), None).await;
    assert_eq!((r.status, r.body["name"].as_str()), (StatusCode::OK, Some("build")));

    // Another app may not modify it.
    let r = call(&app, "PATCH", &format!("/repositories/42/check-runs/{id}"), Some("other-app"), Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.body["message"], "Invalid app_id `70` - check run can only be modified by the GitVault App that created it.");

    let r = call(&app, "GET", "/repositories/42/check-runs/999", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn check_run_writes_are_app_only() {
    let (app, _) = world();
    // A user who can see the repository is told to use an app.
    let r = create_run(&app, "writer", json!({"name": "b", "head_sha": "main"})).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::FORBIDDEN, Some("You must authenticate via a GitVault App.")));
    // Anonymous on a private repository: 404.
    let r = call(&app, "POST", "/repositories/42/check-runs", None, Some(json!({"name": "b", "head_sha": "main"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Validation.
    let r = create_run(&app, "app", json!({"head_sha": "main"})).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid request.\n\n\"name\" wasn't supplied.")));
    let r = create_run(&app, "app", json!({"name": "b", "head_sha": "nope"})).await;
    assert_eq!(r.body["message"], "No commit found for SHA: nope");
    let r = create_run(&app, "app", json!({"name": "b", "head_sha": "main", "status": "completed"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"resource": "CheckRun", "code": "missing_field", "field": "conclusion"}]));
    let r = create_run(&app, "app", json!({"name": "b", "head_sha": "main", "details_url": "ftp://x"})).await;
    assert_eq!(r.body["errors"][0]["message"], "details_url must use the http or https scheme");
    let r = call(&app, "POST", "/repositories/42/check-runs", Some("app"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn public_repository_read_denied_is_403() {
    let (app, b) = world();
    // Repo 43 is public; the installation has no grant there in this test.
    b.base.authz.installations.lock().unwrap().clear();
    let r = call(&app, "GET", "/repositories/43/commits/main/check-runs", Some("app"), None).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::FORBIDDEN, Some("Must have admin rights to Repository.")));
    // A private repository hides itself instead.
    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs", Some("app"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Anyone can read the public one.
    let r = call(&app, "GET", "/repositories/43/commits/main/check-runs", None, None).await;
    assert_eq!((r.status, r.body["total_count"].as_u64()), (StatusCode::OK, Some(0)));
}

#[tokio::test]
async fn list_runs_for_ref_and_suite() {
    let (app, _) = world();
    for name in ["a", "b", "a"] {
        create_run(&app, "app", json!({"name": name, "head_sha": SHA})).await;
    }
    create_run(&app, "other-app", json!({"name": "c", "head_sha": SHA, "conclusion": "failure"})).await;

    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(keys(&r), ["total_count", "check_runs"]);
    assert_eq!(r.body["total_count"], 3, "latest per name and suite");
    let ids: Vec<u64> = r.body["check_runs"].as_array().unwrap().iter().map(|r| r["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [4, 3, 2]);

    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs?filter=all&per_page=2", Some("reader"), None).await;
    assert_eq!(r.body["total_count"], 4);
    assert_eq!(r.body["check_runs"].as_array().unwrap().len(), 2);
    assert!(r.link.unwrap().contains("rel=\"next\""));

    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs?app_id=80", Some("reader"), None).await;
    assert_eq!(r.body["total_count"], 1);
    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs?status=completed", Some("reader"), None).await;
    assert_eq!(r.body["check_runs"][0]["name"], "c");
    let r = call(&app, "GET", "/repositories/42/commits/main/check-runs?check_name=a&filter=all", Some("reader"), None).await;
    assert_eq!(r.body["total_count"], 2);

    let suite = r.body["check_runs"][0]["check_suite"]["id"].as_u64().unwrap();
    let r = call(&app, "GET", &format!("/repositories/42/check-suites/{suite}/check-runs"), Some("reader"), None).await;
    assert_eq!((r.status, r.body["total_count"].as_u64()), (StatusCode::OK, Some(2)));
    let r = call(&app, "GET", "/repositories/42/check-suites/99/check-runs", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&app, "GET", "/repositories/42/commits/nope/check-runs", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(&app, "GET", "/repositories/42/commits/main", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "get-commit is not this crate's");
}

// ------------------------------------------------------------- check suites

#[tokio::test]
async fn check_suites() {
    let (app, _) = world();
    let r = call(&app, "POST", "/repositories/42/check-suites", Some("app"), Some(json!({"head_sha": "main"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        keys(&r),
        [
            "id", "node_id", "head_branch", "head_sha", "status", "conclusion", "url", "before", "after",
            "pull_requests", "app", "created_at", "updated_at", "rerequestable", "runs_rerequestable",
            "latest_check_runs_count", "check_runs_url", "head_commit", "repository"
        ]
    );
    assert_eq!(r.body["head_commit"]["message"], "first");
    assert_eq!(r.body["repository"], "octo/hello");
    let id = r.body["id"].as_u64().unwrap();
    let r = call(&app, "POST", "/repositories/42/check-suites", Some("app"), Some(json!({"sha": SHA}))).await;
    assert_eq!((r.status, r.body["id"].as_u64()), (StatusCode::OK, Some(id)));

    let r = call(&app, "POST", "/repositories/42/check-suites", Some("writer"), Some(json!({"head_sha": "main"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "POST", "/repositories/42/check-suites", Some("app"), Some(json!({}))).await;
    assert_eq!(r.body["message"], "No commit found for SHA: ");

    create_run(&app, "app", json!({"name": "x", "head_sha": "main"})).await;
    let r = call(&app, "GET", &format!("/repositories/42/check-suites/{id}"), Some("reader"), None).await;
    assert_eq!((r.status, r.body["latest_check_runs_count"].as_u64()), (StatusCode::OK, Some(1)));
    assert_eq!(r.body["check_runs_url"], format!("{API}/repos/octo/hello/check-suites/{id}/check-runs"));

    call(&app, "POST", "/repositories/42/check-suites", Some("other-app"), Some(json!({"head_sha": "main"}))).await;
    let r = call(&app, "GET", "/repositories/42/commits/main/check-suites", Some("reader"), None).await;
    assert_eq!(keys(&r), ["total_count", "check_suites"]);
    assert_eq!(r.body["total_count"], 2);
    let r = call(&app, "GET", "/repositories/42/commits/main/check-suites?check_name=x", Some("reader"), None).await;
    assert_eq!(r.body["total_count"], 1);
    let r = call(&app, "GET", "/repositories/42/commits/nope/check-suites", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "GET", "/repositories/42/check-suites/77", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------- deployments

#[tokio::test]
async fn deployments_crud() {
    let (app, _) = world();
    let r = call(
        &app,
        "POST",
        "/repositories/42/deployments",
        Some("writer"),
        Some(json!({"ref": "main", "payload": {"a": 1}, "required_contexts": []})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        keys(&r),
        [
            "url", "id", "node_id", "task", "original_environment", "environment", "description", "created_at",
            "updated_at", "statuses_url", "repository_url", "creator", "sha", "ref", "payload",
            "transient_environment", "production_environment", "performed_via_gitvault_app"
        ]
    );
    assert_eq!(r.body["task"], "deploy");
    assert_eq!(r.body["environment"], "production");
    assert_eq!(r.body["production_environment"], false);
    assert_eq!(r.body["payload"], json!({"a": 1}));
    assert!(r.body["node_id"].as_str().unwrap().starts_with("DE_"));
    let id = r.body["id"].as_u64().unwrap();

    let r = call(
        &app,
        "POST",
        "/repositories/42/deployments",
        Some("writer"),
        Some(json!({"ref": "feature/x", "environment": "staging", "required_contexts": []})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);

    let r = call(&app, "GET", "/repositories/42/deployments?per_page=1", Some("reader"), None).await;
    assert_eq!(r.body[0]["environment"], "staging");
    assert!(r.link.unwrap().contains("page=2>; rel=\"next\""));
    let r = call(&app, "GET", "/repositories/42/deployments?environment=production", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);

    let r = call(&app, "GET", &format!("/repositories/42/deployments/{id}"), Some("reader"), None).await;
    assert_eq!((r.status, r.body["payload"]["a"].as_u64()), (StatusCode::OK, Some(1)));

    let r = call(&app, "DELETE", &format!("/repositories/42/deployments/{id}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "DELETE", &format!("/repositories/42/deployments/{id}"), Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(&app, "GET", &format!("/repositories/42/deployments/{id}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deployment_errors() {
    let (app, _) = world();
    let r = call(&app, "POST", "/repositories/42/deployments", Some("writer"), Some(json!({"ref": "nope"}))).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("No ref found for: nope")));

    // Required contexts default to every reported context; a failing one is a 409.
    call(&app, "POST", &format!("/repositories/42/statuses/{SHA}"), Some("writer"), Some(json!({"state": "failure", "context": "ci"}))).await;
    let r = call(&app, "POST", "/repositories/42/deployments", Some("writer"), Some(json!({"ref": "main"}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["message"], "Conflict: Commit status checks failed for main.");
    assert_eq!(
        r.body["errors"],
        json!([{"contexts": [{"context": "ci", "state": "failure"}], "resource": "Deployment", "field": "required_contexts", "code": "invalid"}])
    );
    let r = call(&app, "POST", "/repositories/42/deployments", Some("writer"), Some(json!({"ref": "main", "task": ""}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = call(
        &app,
        "POST",
        "/repositories/42/deployments",
        Some("writer"),
        Some(json!({"ref": "main", "task": "", "required_contexts": []})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["message"], "task is too short (minimum is 1 character)");
}

#[tokio::test]
async fn deployment_statuses() {
    let (app, b) = world();
    let r = call(&app, "POST", "/repositories/42/deployments", Some("writer"), Some(json!({"ref": "main", "required_contexts": []}))).await;
    let d1 = r.body["id"].as_u64().unwrap();
    let base = format!("/repositories/42/deployments/{d1}/statuses");

    let r = call(&app, "POST", &base, Some("writer"), Some(json!({"state": "success", "target_url": "https://log"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["log_url"], "https://log");
    assert_eq!(r.body["target_url"], "https://log");
    assert_eq!(r.body["description"], "");
    assert_eq!(r.body["environment"], "production");
    let sid = r.body["id"].as_u64().unwrap();

    let r = call(&app, "POST", &base, Some("writer"), Some(json!({"state": "nope"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["errors"],
        json!([{"resource": "DeploymentStatus", "code": "custom", "field": "state", "message": "state is not included in the list"}])
    );
    let r = call(&app, "POST", &base, Some("writer"), Some(json!({"state": "success", "log_url": "ftp://x"}))).await;
    assert_eq!(r.body["errors"][0]["message"], "target_url must use http(s) scheme");
    let r = call(&app, "POST", &base, Some("reader"), Some(json!({"state": "success"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&app, "GET", &format!("{base}/{sid}"), Some("reader"), None).await;
    assert_eq!((r.status, r.body["state"].as_str()), (StatusCode::OK, Some("success")));
    let r = call(&app, "GET", &format!("{base}/999"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "GET", "/repositories/42/deployments/999/statuses", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A newer deployment in the same environment makes the first inactive.
    b.set_now(1_700_000_100);
    let r = call(&app, "POST", "/repositories/42/deployments", Some("writer"), Some(json!({"ref": "main", "required_contexts": []}))).await;
    let d2 = r.body["id"].as_u64().unwrap();
    call(&app, "POST", &format!("/repositories/42/deployments/{d2}/statuses"), Some("writer"), Some(json!({"state": "success"}))).await;
    let r = call(&app, "GET", &format!("{base}?per_page=1"), Some("reader"), None).await;
    assert_eq!(r.body[0]["state"], "inactive");
    assert!(r.link.unwrap().contains("rel=\"last\""));

    // The active deployment shares its environment, so it cannot be deleted.
    let r = call(&app, "DELETE", &format!("/repositories/42/deployments/{d2}"), Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["errors"],
        json!(["We cannot delete an active deployment unless it is the only deployment in a given environment."])
    );
}
