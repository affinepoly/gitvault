use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_pages::memory::MemPages;
use gitvault_api_pages::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_pages::build::PageBuild;
use gitvault_pages::health::{DomainHealth, HealthOutcome, HealthReport};
use gitvault_pages::policy::RepoPagesFacts;
use gitvault_pages::ports::{OidcClaims, PagesStore};
use gitvault_pages::settings::PagesFlags;
use gitvault_pages::url::UrlFacts;

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemPages<Api>;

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
const WRITER: u64 = 12;
const SHA: &str = "1111111111111111111111111111111111111111";
const DOCS: &str = "https://docs.test/rest";

fn repo_id(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn info(id: u64, name: &str, archived: bool) -> RepoInfo {
    RepoInfo {
        id: repo_id(id),
        owner_login: "octo".into(),
        name: name.into(),
        default_branch: "main".into(),
        archived,
        locked: false,
        merge_queue_enabled: false,
    }
}

fn facts(name: &str) -> RepoPagesFacts {
    RepoPagesFacts {
        owner_id: 1,
        owner_is_org: false,
        owner_spammy: false,
        public: true,
        default_branch: "main".into(),
        primary: false,
        enterprise_managed: false,
        plan_supports_pages: true,
        plan_supports_private_pages: true,
        org_members_can_create_public_pages: true,
        org_members_can_create_private_pages: true,
        can_have_public_pages: true,
        can_have_private_pages: false,
        url: UrlFacts {
            owner_login: "octo".into(),
            repo_name: name.into(),
            primary: false,
            owner_pages_host_name: "gitvault.io".into(),
            inherited_cname: None,
            repo_created_at: 0,
            owner_created_at: 0,
        },
        flags: PagesFlags::default(),
    }
}

fn setup() -> (Arc<B>, Router) {
    let directory = MemDirectory::default();
    directory.insert(info(1, "site", false));
    directory.insert(info(2, "old", true));
    let authz = MemGrants::default();
    for r in [1, 2] {
        for a in [Action::ReadPages, Action::WritePages, Action::AdminPages, Action::AdminRepo] {
            authz.grant(ADMIN, a, repo_id(r));
        }
        authz.grant(READER, Action::ReadPages, repo_id(r));
        authz.grant(WRITER, Action::ReadPages, repo_id(r));
        authz.grant(WRITER, Action::WritePages, repo_id(r));
    }
    let authn = MemTokens::default();
    authn.insert("admin", ADMIN);
    authn.insert("reader", READER);
    authn.insert("writer", WRITER);
    authn.insert_principal("pat", Principal::with_grant(ADMIN, Arc::new(NoScopes)));
    let api = Deps {
        refs: MemRefs::default(),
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
    let b = Arc::new(MemPages::new(api));
    b.facts.set(repo_id(1), facts("site"));
    b.facts.set(repo_id(2), facts("old"));
    b.store.set_owner(repo_id(1), 1);
    b.files.add_branch(repo_id(1), "gh-pages", SHA);
    b.files.add_branch(repo_id(1), "main", "2222222222222222222222222222222222222222");
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, v)
}

async fn call_raw(app: &Router, method: &str, uri: &str, body: Value) -> String {
    let req = Request::builder().method(method).uri(uri).header("authorization", "token admin");
    let res = app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": DOCS, "status": status.to_string()})
}

async fn create(app: &Router) -> Value {
    let (s, _, v) = call(app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"source": {"branch": "gh-pages"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v
}

#[tokio::test]
async fn create_and_get_site() {
    let (b, app) = setup();
    let (s, _, v) = call(&app, "GET", "/repositories/1/pages", Some("reader"), None).await;
    assert_eq!((s, v), (StatusCode::NOT_FOUND, err(404, "Not Found")));

    let v = create(&app).await;
    assert_eq!(
        v,
        json!({
            "url": "https://api.test/repos/octo/site/pages",
            "status": "building",
            "cname": null,
            "custom_404": false,
            "html_url": "http://octo.gitvault.io/site/",
            "build_type": "legacy",
            "source": {"branch": "gh-pages", "path": "/"},
            "public": true,
            "protected_domain_state": null,
            "pending_domain_unverified_at": null
        })
    );
    assert_eq!(v.as_object().unwrap().len(), 10);
    let raw = call_raw(&app, "GET", "/repositories/1/pages", Value::Null).await;
    assert!(raw.starts_with("{\"url\":\"https://api.test/repos/octo/site/pages\",\"status\":"), "{raw}");
    assert_eq!(b.builder.requests.lock().unwrap().len(), 1);

    let (s, _, got) = call(&app, "GET", "/repositories/1/pages", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(got["source"]["branch"], "gh-pages");

    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"build_type": "legacy"}))).await;
    assert_eq!((s, v), (StatusCode::CONFLICT, err(409, "GitVault Pages is already enabled.")));
}

#[tokio::test]
async fn create_rules_and_validation() {
    let (b, app) = setup();
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"source": {"branch": "nope"}}))).await;
    assert_eq!(
        (s, v),
        (StatusCode::UNPROCESSABLE_ENTITY, err(422, "The nope branch must exist before GitVault Pages can be built."))
    );
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({}))).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            err(422, "Invalid request.\n\nInvalid input: data matches no possible input. See `documentation_url`.")
        )
    );
    let (s, _, v) =
        call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"source": {"branch": "gh-pages", "path": "/x"}})))
            .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v["message"],
        "Invalid request.\n\nInvalid property /source/path: `/x` is not a possible value. Must be one of the following: /, /docs."
    );

    b.facts.update(repo_id(1), |f| {
        f.public = false;
        f.plan_supports_pages = false;
    });
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"build_type": "workflow"}))).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            err(422, "Your current plan does not support GitVault Pages for this repository.")
        )
    );
}

#[tokio::test]
async fn workflow_site_uses_default_branch_and_skips_build() {
    let (b, app) = setup();
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("admin"), Some(json!({"build_type": "workflow"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["build_type"], "workflow");
    assert_eq!(v["source"], json!({"branch": "main", "path": "/"}));
    assert_eq!(v["status"], Value::Null);
    assert!(b.builder.requests.lock().unwrap().is_empty());
    // A workflow site has no pages branch, so builds cannot be requested.
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages/builds", Some("writer"), None).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::FORBIDDEN,
            err(403, "The repository does not have a GitVault Pages site. See https://docs.gitvault.com/v3/repos/pages/")
        )
    );
}

#[tokio::test]
async fn access_control() {
    let (_, app) = setup();
    let (s, _, _) = call(&app, "POST", "/repositories/1/pages", Some("reader"), Some(json!({"build_type": "legacy"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages", Some("pat"), Some(json!({"build_type": "legacy"}))).await;
    assert_eq!((s, v), (StatusCode::FORBIDDEN, err(403, "Resource not accessible by personal access token")));
    let (s, _, _) = call(&app, "GET", "/repositories/99/pages", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, v) = call(&app, "POST", "/repositories/2/pages", Some("admin"), Some(json!({"build_type": "legacy"}))).await;
    assert_eq!((s, v), (StatusCode::CONFLICT, err(409, "Repository is archived.")));
    // Reads work on archived repositories.
    let (s, _, _) = call(&app, "GET", "/repositories/2/pages", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_cname_commits_the_file() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"cname": "WWW.Example.com"}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(b.files.file(repo_id(1), "gh-pages", "CNAME"), Some(b"www.example.com".to_vec()));
    assert_eq!(b.cname.messages.lock().unwrap().as_slice(), ["Create CNAME"]);
    let (_, _, v) = call(&app, "GET", "/repositories/1/pages", Some("reader"), None).await;
    assert_eq!(v["cname"], "www.example.com");
    assert_eq!(v["html_url"], "http://www.example.com/");

    // Removing it deletes the file.
    let (s, _, _) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"cname": null}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(b.files.file(repo_id(1), "gh-pages", "CNAME"), None);
    assert_eq!(b.cname.messages.lock().unwrap().last().unwrap(), "Delete CNAME");
}

#[tokio::test]
async fn update_rejections() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"cname": "foo.gitvault.io"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], "Invalid cname");
    assert_eq!(
        v["errors"],
        json!(["You cannot use custom domains ending with gitvault.io, gitvault.com, gitvault.net, gitvault.page, or gitvaultusercontent.com. Instead, create a repository named octo.gitvault.io. See https://docs.gitvault.com/articles/setting-up-your-pages-site-repository/"])
    );
    // Field order as legacy renders it (serde_json::Value sorts keys, so check the raw body).
    let raw = call_raw(&app, "PUT", "/repositories/1/pages", json!({"cname": "foo.gitvault.io"})).await;
    let at = |k: &str| raw.find(&format!("\"{k}\"")).unwrap();
    assert!(at("message") < at("errors") && at("errors") < at("documentation_url") && at("documentation_url") < at("status"));

    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"public": false}))).await;
    assert_eq!(
        (s, v),
        (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Private visibility is not supported for public repositories."))
    );
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"public": true}))).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::BAD_REQUEST,
            err(400, "Private pages is not enabled for this repository. All Pages will be public.")
        )
    );
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"source": "main"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v["message"],
        "Invalid request.\n\nInvalid property /source: `main` is not a possible value. Must be one of the following: gh-pages, master, master /docs."
    );

    b.cname.protected.lock().unwrap().push("gh-pages".into());
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"cname": "example.com"}))).await;
    assert_eq!(
        (s, v),
        (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Unable to commit CNAME because the Pages branch is protected."))
    );

    // HTTPS toggling needs the health check flag and a certificate.
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"https_enforced": true}))).await;
    assert_eq!((s, v), (StatusCode::NOT_FOUND, err(404, "Not Found")));
    b.facts.update(repo_id(1), |f| f.flags.health_check = true);
    let (s, _, v) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"https_enforced": true}))).await;
    assert_eq!((s, v), (StatusCode::NOT_FOUND, err(404, "The certificate does not exist yet")));
}

#[tokio::test]
async fn update_source_and_delete() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, _) =
        call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"source": {"branch": "main", "path": "/docs"}})))
            .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let page = b.store.page(repo_id(1)).unwrap();
    assert_eq!(page.source_ref_name.as_deref(), Some("main"));
    assert_eq!(page.source_dir(), "/docs");

    let (s, _, v) = call(&app, "DELETE", "/repositories/1/pages", Some("admin"), None).await;
    assert_eq!(
        (s, v),
        (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Deactivating GitVault pages for this repository is not allowed."))
    );
    b.files.add_branch(repo_id(3), "x", SHA); // unrelated
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/pages", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// `rebuild_pages`: a build request on a repository with a pages branch but
/// no site creates the site only for an admin (`can_create_page?`); a
/// writer gets the same answer and nothing is created or queued.
#[tokio::test]
async fn build_requests_create_sites_for_admins_only() {
    let (b, app) = setup();
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages/builds", Some("writer"), None).await;
    assert_eq!((s, v["status"].clone()), (StatusCode::CREATED, json!("queued")));
    assert!(b.store.page(repo_id(1)).is_none());
    assert!(b.builder.requests.lock().unwrap().is_empty());
    let (s, _, _) = call(&app, "POST", "/repositories/1/pages/builds", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "POST", "/repositories/1/pages/builds", Some("admin"), None).await;
    assert_eq!(s, StatusCode::CREATED);
    let page = b.store.page(repo_id(1)).expect("an admin's request creates the site");
    assert_eq!(b.builder.requests.lock().unwrap().as_slice(), &[(page.id, Some(ADMIN), false)]);
    // Once it exists, writers queue builds.
    let (s, _, _) = call(&app, "POST", "/repositories/1/pages/builds", Some("writer"), None).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(b.builder.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn builds() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages/builds", Some("writer"), None).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v, json!({"status": "queued", "url": "https://api.test/repos/octo/site/pages/builds/latest"}));

    let page = b.store.page(repo_id(1)).unwrap();
    let mut done = PageBuild::track(page.id, Some(SHA.into()), Some(ADMIN), None, 1_700_000_100);
    done.complete(1234, 1_700_000_200);
    let done = b.store.insert_build(done).await.unwrap();

    let (s, h, v) = call(&app, "GET", "/repositories/1/pages/builds?per_page=1", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v,
        json!([{
            "url": format!("https://api.test/repos/octo/site/pages/builds/{}", done.id),
            "status": "built",
            "error": {"message": null},
            "pusher": null,
            "commit": SHA,
            "duration": 1234,
            "created_at": "2023-11-14T22:15:00Z",
            "updated_at": "2023-11-14T22:16:40Z"
        }])
    );
    let link = h.get("link").unwrap().to_str().unwrap();
    assert!(link.contains("rel=\"next\""), "{link}");

    let (s, _, v) = call(&app, "GET", "/repositories/1/pages/builds/latest", Some("reader"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "built");
    let (s, _, v) = call(&app, "GET", &format!("/repositories/1/pages/builds/{}", done.id), Some("reader"), None).await;
    assert_eq!((s, v["duration"].clone()), (StatusCode::OK, json!(1234)));
    let (s, _, _) = call(&app, "GET", "/repositories/1/pages/builds/abc", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "POST", "/repositories/1/pages/builds", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn health_check() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, _) = call(&app, "GET", "/repositories/1/pages/health", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    b.facts.update(repo_id(1), |f| f.flags.health_check = true);
    let (s, _, v) = call(&app, "GET", "/repositories/1/pages/health", Some("admin"), None).await;
    assert_eq!((s, v), (StatusCode::UNPROCESSABLE_ENTITY, err(422, "There isn't a cname for this page.")));

    let (s, _, _) = call(&app, "PUT", "/repositories/1/pages", Some("admin"), Some(json!({"cname": "example.com"}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, v) = call(&app, "GET", "/repositories/1/pages/health", Some("admin"), None).await;
    assert_eq!((s, v), (StatusCode::ACCEPTED, Value::Null));

    let page = b.store.page(repo_id(1)).unwrap();
    let d = DomainHealth { host: Some("example.com".into()), is_apex_domain: Some(true), ..Default::default() };
    b.health
        .results
        .lock()
        .unwrap()
        .insert(page.id, HealthOutcome::Ready(Box::new(HealthReport { domain: Some(d), alt_domain: None })));
    let (s, _, v) = call(&app, "GET", "/repositories/1/pages/health", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["domain"]["host"], "example.com");
    assert_eq!(v["domain"]["is_apex_domain"], true);
    assert_eq!(v["domain"]["dns_resolves"], Value::Null);
    assert_eq!(v["alt_domain"], Value::Null);
    assert_eq!(v["domain"].as_object().unwrap().len(), 28);
    // Admin only.
    let (s, _, _) = call(&app, "GET", "/repositories/1/pages/health", Some("writer"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

const ARTIFACT: &str =
    "https://pipelines.actions.gitvaultusercontent.com/abc/_apis/pipelines/1/runs/2/artifacts?artifactName=gitvault-pages";

#[tokio::test]
async fn deployments() {
    let (b, app) = setup();
    create(&app).await;
    b.actions.tokens.lock().unwrap().insert(
        "oidc".into(),
        OidcClaims {
            ref_name: "refs/heads/gh-pages".into(),
            sha: SHA.into(),
            event_name: "push".into(),
            run_id: "77".into(),
            environment_node_id: Some("EN_1".into()),
        },
    );
    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployments",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "oidc"})),
    )
    .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::BAD_REQUEST,
            err(400, "Missing both fields `artifact_id` and `artifact_url`. At least one is required to create a deployment.")
        )
    );
    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployments",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "bad", "artifact_url": ARTIFACT})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["message"].as_str().unwrap().starts_with("Invalid actions OIDC token due to invalid signature, validate around "));

    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployments",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "oidc", "artifact_url": ARTIFACT})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({
            "id": SHA,
            "page_url": "http://octo.gitvault.io/site/",
            "status_url": format!("https://api.test/repos/octo/site/pages/deployment/status/{SHA}"),
            "preview_url": ""
        })
    );
    let enqueued = b.deployer.enqueued.lock().unwrap().clone();
    assert_eq!(enqueued.len(), 1);
    assert_eq!(enqueued[0].environment, "gitvault-pages");
    assert_eq!(enqueued[0].ref_name, "gh-pages");
    assert_eq!(b.store.deployments()[0].check_run_id, Some(77));

    let (s, _, v) = call(&app, "GET", &format!("/repositories/1/pages/deployments/{SHA}"), Some("reader"), None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"status": "deployment_queued"})));
    let (s, _, v) = call(&app, "GET", "/repositories/1/pages/deployment/status/unknown", Some("reader"), None).await;
    assert_eq!((s, v), (StatusCode::NOT_FOUND, json!({"status": "not_found"})));

    let (s, _, _) =
        call(&app, "POST", &format!("/repositories/1/pages/deployments/{SHA}/cancel"), Some("writer"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let last = b.deployer.status_updates.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, (SHA.to_string(), "deployment_cancelled".to_string()));

    // A deployment from another branch without environment gates is refused.
    b.actions.tokens.lock().unwrap().get_mut("oidc").unwrap().ref_name = "refs/heads/feature".into();
    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployment",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "oidc", "artifact_url": ARTIFACT})),
    )
    .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::BAD_REQUEST,
            err(
                400,
                "Invalid deployment branch and no branch protection rules set in the environment. Deployments are only allowed from gh-pages"
            )
        )
    );
}

#[tokio::test]
async fn deployment_request_validation() {
    let (b, app) = setup();
    create(&app).await;
    let (s, _, v) = call(&app, "POST", "/repositories/1/pages/deployments", Some("writer"), Some(json!({}))).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            err(422, "Invalid request.\n\nInvalid input: object is missing required keys: pages_build_version, oidc_token.")
        )
    );
    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployments",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "x", "artifact_url": "https://evil.com/_apis/pipelines/1/runs/2/artifacts"})),
    )
    .await;
    assert_eq!((s, v), (StatusCode::BAD_REQUEST, err(400, "Invalid artifact url")));
    *b.deployer.ongoing.lock().unwrap() = Some("other".into());
    b.actions.tokens.lock().unwrap().insert(
        "oidc".into(),
        OidcClaims { ref_name: "refs/heads/gh-pages".into(), environment_node_id: Some("EN_1".into()), ..Default::default() },
    );
    let (s, _, v) = call(
        &app,
        "POST",
        "/repositories/1/pages/deployments",
        Some("writer"),
        Some(json!({"pages_build_version": SHA, "oidc_token": "oidc", "artifact_url": ARTIFACT})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        format!("Deployment request failed for {SHA} due to in progress deployment. Please cancel other first or wait for it to complete.")
    );
}
