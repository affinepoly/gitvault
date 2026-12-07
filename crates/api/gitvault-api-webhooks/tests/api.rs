use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_webhooks::memory::{Dispatched, MemWebhooks};
use gitvault_api_webhooks::{routes, Delivery, DeliveryError};
use gitvault_core::auth::account::AccountLevel;
use gitvault_core::auth::{AccountFacts, AccountScope, Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemWebhooks<Api>;

/// A token that permits nothing.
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

async fn setup() -> (Arc<B>, Router) {
    let repo = RepoId::new(1).unwrap();
    let directory = MemDirectory::default();
    directory.insert(RepoInfo {
        id: repo,
        owner_login: "octo".into(),
        name: "hello".into(),
        default_branch: "main".into(),
        archived: false,
        locked: false,
        merge_queue_enabled: false,
    });
    let authz = MemGrants::default();
    authz.grant(ADMIN, Action::AdminRepo, repo);
    authz.grant(READER, Action::ReadRefs, repo);
    let authn = MemTokens::default();
    authn.insert("admin", ADMIN);
    authn.insert("reader", READER);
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
    let b = Arc::new(MemWebhooks::new(api));
    let mut org = Organization::new(OrgId(100), "acme", UserId(ADMIN));
    org.add_member(UserId(READER), MemberRole::Member).unwrap();
    b.orgs.create_org(&org).await.unwrap();
    let app = routes::<B>().with_state(b.clone());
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

async fn create_repo_hook(app: &Router, url: &str) -> Value {
    let (s, _, body) = call(
        app,
        "POST",
        "/repositories/1/hooks",
        Some("admin"),
        Some(json!({"config": {"url": url, "content_type": "json", "secret": "s3cret"}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    j(&body)
}

#[tokio::test]
async fn create_repo_hook_returns_legacy_body_with_masked_secret() {
    let (_, app) = setup().await;
    let (s, _, body) = call(
        &app,
        "POST",
        "/repositories/1/hooks",
        Some("admin"),
        Some(json!({"config": {"url": "https://example.com/h", "content_type": "json", "secret": "s3cret"}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        body,
        concat!(
            r#"{"type":"Repository","id":1,"name":"web","active":true,"events":["push"],"#,
            r#""config":{"content_type":"json","insecure_ssl":"0","secret":"********","url":"https://example.com/h"},"#,
            r#""updated_at":"2023-11-14T22:13:20Z","created_at":"2023-11-14T22:13:20Z","#,
            r#""url":"https://api.test/repos/octo/hello/hooks/1","#,
            r#""test_url":"https://api.test/repos/octo/hello/hooks/1/test","#,
            r#""ping_url":"https://api.test/repos/octo/hello/hooks/1/pings","#,
            r#""deliveries_url":"https://api.test/repos/octo/hello/hooks/1/deliveries","#,
            r#""last_response":{"code":null,"status":"unused","message":null}}"#
        )
    );
    assert!(!body.contains("s3cret"));
}

#[tokio::test]
async fn create_validation_errors() {
    let (_, app) = setup().await;
    let (s, _, body) = call(&app, "POST", "/repositories/1/hooks", Some("admin"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body),
        json!({"message": "Validation Failed",
               "errors": [{"resource": "Hook", "code": "custom", "field": "url", "message": "url cannot be blank"}],
               "documentation_url": "https://docs.test/rest", "status": "422"})
    );

    let (s, _, body) = call(&app, "POST", "/repositories/1/hooks", Some("admin"), Some(json!({"name": "jenkins"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["errors"], json!([{"value": "jenkins", "resource": "Hook", "field": "name", "code": "invalid"}]));

    let (s, _, body) =
        call(&app, "POST", "/repositories/1/hooks", Some("admin"), Some(json!({"events": "push", "active": 1}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body)["message"],
        "Invalid request.\n\nFor 'properties/events', \"push\" is not an array.\nFor 'properties/active', 1 is not a boolean."
    );

    let (_, _, body) = call(
        &app,
        "POST",
        "/repositories/1/hooks",
        Some("admin"),
        Some(json!({"events": ["package_v2"], "config": {"url": "https://e.com"}})),
    )
    .await;
    assert!(j(&body)["message"].as_str().unwrap().starts_with("As of June 2021"));

    let (s, _, body) = call(
        &app,
        "POST",
        "/repositories/1/hooks",
        Some("admin"),
        Some(json!({"events": ["installation"], "config": {"url": "http://localhost/x"}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let errs = j(&body)["errors"].clone();
    assert_eq!(
        errs[0]["message"],
        "url is not supported because it isn't reachable over the public Internet (localhost)"
    );
    assert_eq!(errs[1]["message"], "These events are not allowed for this hook: installation");

    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks", Some("admin"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let req = Request::post("/repositories/1/hooks").header("authorization", "token admin").body(Body::from("{")).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn access_control() {
    let (_, app) = setup().await;
    create_repo_hook(&app, "https://example.com/h").await;
    for (token, path, want) in [
        (Some("reader"), "/repositories/1/hooks", StatusCode::NOT_FOUND),
        (None, "/repositories/1/hooks", StatusCode::NOT_FOUND),
        (Some("admin"), "/repositories/2/hooks", StatusCode::NOT_FOUND),
        (Some("admin"), "/repositories/1/hooks/99", StatusCode::NOT_FOUND),
        (Some("admin"), "/repositories/1/hooks/abc", StatusCode::NOT_FOUND),
        (Some("bogus"), "/repositories/1/hooks", StatusCode::UNAUTHORIZED),
        (Some("pat"), "/repositories/1/hooks/1", StatusCode::FORBIDDEN),
        (Some("reader"), "/organizations/100/hooks", StatusCode::NOT_FOUND),
        (Some("admin"), "/organizations/101/hooks", StatusCode::NOT_FOUND),
        // A credential that does not disclose the organization: 404.
        (Some("pat"), "/organizations/100/hooks", StatusCode::NOT_FOUND),
    ] {
        let (s, _, body) = call(&app, "GET", path, token, None).await;
        assert_eq!(s, want, "{token:?} {path}: {body}");
    }
    let (_, _, body) = call(&app, "GET", "/repositories/1/hooks/1", Some("pat"), None).await;
    assert_eq!(j(&body)["message"], "Resource not accessible by personal access token");
    let (_, _, body) = call(&app, "GET", "/repositories/1/hooks", Some("bogus"), None).await;
    assert_eq!(j(&body)["message"], "Bad credentials");
}

#[tokio::test]
async fn list_paginates_with_link_header() {
    let (_, app) = setup().await;
    for i in 0..3 {
        create_repo_hook(&app, &format!("https://e{i}.example.com/h")).await;
    }
    let (s, h, body) = call(&app, "GET", "/repositories/1/hooks?per_page=2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let v = j(&body);
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["id"], 1);
    assert_eq!(
        h["link"],
        "<https://api.test/repositories/1/hooks?per_page=2&page=2>; rel=\"next\", \
         <https://api.test/repositories/1/hooks?per_page=2&page=2>; rel=\"last\""
    );
    let (_, h, body) = call(&app, "GET", "/repositories/1/hooks?per_page=2&page=2", Some("admin"), None).await;
    assert_eq!(j(&body).as_array().unwrap().len(), 1);
    assert!(h["link"].to_str().unwrap().contains("rel=\"first\""));
}

#[tokio::test]
async fn update_config_and_delete() {
    let (b, app) = setup().await;
    create_repo_hook(&app, "https://example.com/h").await;

    let (s, _, body) =
        call(&app, "PATCH", "/repositories/1/hooks/1", Some("admin"), Some(json!({"add_events": ["create", "push"]}))).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(j(&body)["events"], json!(["push", "create"]));
    let (_, _, body) =
        call(&app, "POST", "/repositories/1/hooks/1", Some("admin"), Some(json!({"remove_events": ["push"], "active": false}))).await;
    let v = j(&body);
    assert_eq!((v["events"].clone(), v["active"].clone()), (json!(["create"]), json!(false)));

    let (s, _, body) = call(&app, "GET", "/repositories/1/hooks/1/config", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, r#"{"content_type":"json","insecure_ssl":"0","secret":"********","url":"https://example.com/h"}"#);

    let (s, _, body) = call(
        &app,
        "PATCH",
        "/repositories/1/hooks/1/config",
        Some("admin"),
        Some(json!({"url": "https://new.example.com", "insecure_ssl": "1"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(
        j(&body),
        json!({"content_type": "json", "insecure_ssl": "1", "secret": "********", "url": "https://new.example.com"})
    );
    assert_eq!(b.hooks.all()[0].hook.secret(), Some("s3cret"));

    let (s, _, body) =
        call(&app, "PATCH", "/repositories/1/hooks/1/config", Some("admin"), Some(json!({"foo": 1, "insecure_ssl": 0}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body)["message"],
        "Invalid request.\n\n\"foo\" is not a permitted key.\nFor 'properties/insecure_ssl', 0 is not a string."
    );
    let (_, _, body) =
        call(&app, "PATCH", "/repositories/1/hooks/1/config", Some("admin"), Some(json!({"url": "not a uri"}))).await;
    assert_eq!(j(&body)["message"], "Invalid request.\n\nFor 'properties/url', \"not a uri\" is not a valid uri.");
    let (s, _, body) =
        call(&app, "PATCH", "/repositories/1/hooks/1/config", Some("admin"), Some(json!({"url": "ftp://x.example.com"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["errors"][0]["message"], "url scheme is invalid");

    let (s, _, body) = call(&app, "PUT", "/repositories/1/hooks/1/config", Some("admin"), Some(json!({"url": "https://p.example.com"}))).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(j(&body), json!({"content_type": "form", "insecure_ssl": "0", "url": "https://p.example.com"}));

    let (s, _, body) = call(&app, "DELETE", "/repositories/1/hooks/1", Some("admin"), None).await;
    assert_eq!((s, body.as_str()), (StatusCode::NO_CONTENT, ""));
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/hooks/1", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ping_and_test() {
    let (b, app) = setup().await;
    create_repo_hook(&app, "https://example.com/h").await;
    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks/1/pings", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks/1/tests", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks/1/test", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, body) = call(&app, "POST", "/repositories/1/hooks/1/pings", Some("admin"), Some(json!({"x": 1}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(j(&body)["message"], "Invalid request.\n\n\"x\" is not a permitted key.");
    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks/2/pings", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // The first ping is the one sent on create.
    assert_eq!(
        *b.dispatcher.sent.lock().unwrap(),
        [Dispatched::Ping(1), Dispatched::Ping(1), Dispatched::TestPush(1), Dispatched::TestPush(1)]
    );
}

fn delivery(id: u64, code: u16) -> Delivery {
    Delivery {
        id,
        guid: format!("0b989ba4-242f-11e5-81e1-c7b6966d25{id:02}"),
        delivered_at: 1_700_000_000,
        redelivery: false,
        duration: 0.27,
        status: "OK".into(),
        status_code: code,
        event: "push".into(),
        action: None,
        installation_id: None,
        repository_id: Some(1),
        throttled_at: None,
        url: "https://example.com/h".into(),
        request_headers: vec![("X-GitVault-Event".into(), "push".into())],
        request_payload: json!({"ref": "refs/heads/main"}),
        response_headers: vec![("Content-Type".into(), "text/plain".into())],
        response_payload: Some("ok".into()),
    }
}

#[tokio::test]
async fn deliveries_list_get_redeliver() {
    let (b, app) = setup().await;
    create_repo_hook(&app, "https://example.com/h").await;
    for i in 1..=3 {
        b.deliveries.insert(1, delivery(i, 200));
    }
    let (s, h, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries?per_page=2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let v = j(&body);
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["id"], 3);
    assert!(body.starts_with(r#"[{"id":3,"guid":"#));
    assert!(body.contains(r#""repository_id":1,"throttled_at":null}"#));
    assert_eq!(h["link"], "<https://api.test/repositories/1/hooks/1/deliveries?per_page=2&cursor=c2>; rel=\"next\"");

    let (_, h, _) = call(&app, "GET", "/repositories/1/hooks/1/deliveries?cursor=c2&per_page=2", Some("admin"), None).await;
    assert_eq!(h["link"], "<https://api.test/repositories/1/hooks/1/deliveries?cursor=c0&per_page=2>; rel=\"prev\"");

    let (s, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries?since=2020-01-01&guid=x", Some("admin"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(j(&body)["message"].as_str().unwrap().contains("does not match"));
    let (_, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries?since=2020-01-01&repo_id=1", Some("admin"), None).await;
    assert_eq!(
        j(&body)["message"],
        "Invalid request.\n\n\"since\" is not a permitted key.\n\"repo_id\" is not a permitted key."
    );
    let (_, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries?page=2", Some("admin"), None).await;
    assert_eq!(j(&body)["message"], "Invalid request.\n\n\"page\" is not a permitted key.");

    let (s, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries/2", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let v = j(&body);
    assert_eq!(v["request"], json!({"headers": {"X-GitVault-Event": "push"}, "payload": {"ref": "refs/heads/main"}}));
    assert_eq!(v["response"], json!({"headers": {"Content-Type": "text/plain"}, "payload": "ok"}));
    assert_eq!(v["url"], "https://example.com/h");
    let (s, _, _) = call(&app, "GET", "/repositories/1/hooks/1/deliveries/9", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "GET", "/repositories/1/hooks/1/deliveries/x", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, _, _) = call(&app, "POST", "/repositories/1/hooks/1/deliveries/2/attempts", Some("admin"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert_eq!(*b.dispatcher.sent.lock().unwrap(), [Dispatched::Ping(1), Dispatched::Redeliver { hook: 1, delivery: 2 }]);

    *b.deliveries.fail.lock().unwrap() = Some(DeliveryError::Unavailable);
    let (s, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries", Some("admin"), None).await;
    assert_eq!((s, j(&body)["message"].clone()), (StatusCode::INTERNAL_SERVER_ERROR, json!("Something went wrong.")));
    *b.deliveries.fail.lock().unwrap() = Some(DeliveryError::Rejected { status: 400, message: "bad cursor".into() });
    let (s, _, body) = call(&app, "GET", "/repositories/1/hooks/1/deliveries", Some("admin"), None).await;
    assert_eq!((s, j(&body)["message"].clone()), (StatusCode::BAD_REQUEST, json!("bad cursor")));
}

#[tokio::test]
async fn org_hooks() {
    let (_, app) = setup().await;
    let (s, _, body) = call(&app, "POST", "/organizations/100/hooks", Some("admin"), Some(json!({"config": {"url": "https://e.com"}}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        j(&body)["errors"],
        json!([{"resource": "Hook", "code": "missing_field", "field": "name"},
               {"resource": "Hook", "code": "custom", "message": "Name can only be set to 'web' or 'email'."}])
    );

    let (s, _, body) = call(
        &app,
        "POST",
        "/organizations/100/hooks",
        Some("admin"),
        Some(json!({"name": "web", "events": ["push", "pull_request"], "config": {"url": "https://e.com", "secret": "x"}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    assert_eq!(
        body,
        concat!(
            r#"{"type":"Organization","id":1,"name":"web","active":true,"events":["push","pull_request"],"#,
            r#""config":{"content_type":"form","insecure_ssl":"0","secret":"********","url":"https://e.com"},"#,
            r#""updated_at":"2023-11-14T22:13:20Z","created_at":"2023-11-14T22:13:20Z","#,
            r#""url":"https://api.test/orgs/acme/hooks/1","ping_url":"https://api.test/orgs/acme/hooks/1/pings","#,
            r#""deliveries_url":"https://api.test/orgs/acme/hooks/1/deliveries"}"#
        )
    );
    let (s, _, body) = call(&app, "GET", "/organizations/100/hooks", Some("admin"), None).await;
    assert_eq!((s, j(&body).as_array().unwrap().len()), (StatusCode::OK, 1));

    let (s, _, body) = call(&app, "PATCH", "/organizations/100/hooks/1", Some("admin"), Some(json!({"events": ["create"]}))).await;
    assert_eq!((s, j(&body)["events"].clone()), (StatusCode::OK, json!(["create"])));
    let (s, _, body) = call(&app, "POST", "/organizations/100/hooks/1/config", Some("admin"), Some(json!({"content_type": "json"}))).await;
    assert_eq!((s, j(&body)["content_type"].clone()), (StatusCode::OK, json!("json")));
    let (s, _, _) = call(&app, "POST", "/organizations/100/hooks/1/pings", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "GET", "/organizations/100/hooks/1/deliveries", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, body) = call(&app, "GET", "/organizations/100/hooks/1/deliveries/1?x=1", Some("admin"), None).await;
    assert_eq!((s, j(&body)["message"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("Invalid request.\n\n\"x\" is not a permitted key.")));
    let (s, _, _) = call(&app, "GET", "/organizations/100/hooks/1", Some("reader"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "DELETE", "/organizations/100/hooks/1", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "GET", "/organizations/100/hooks/1/config", Some("admin"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// An installation on organization `org` with `organization_hooks` at
/// `level` (`None`: no hook permission).
#[derive(Debug)]
struct OrgInstallation {
    org: u64,
    level: Option<AccountLevel>,
}
impl CredentialGrant for OrgInstallation {
    fn kind(&self) -> CredentialKind {
        CredentialKind::App
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
    fn permits_account(&self, scope: &AccountScope, account: &AccountFacts) -> bool {
        let rank = |l: AccountLevel| match l {
            AccountLevel::Read => 0,
            AccountLevel::Write => 1,
            AccountLevel::Admin => 2,
        };
        let Some(have) = self.level else { return false };
        account.id == self.org
            && matches!(scope.permission, Some(("organization_hooks", need)) if rank(have) >= rank(need))
    }
    fn discloses_account(&self, account: &AccountFacts) -> bool {
        account.id == self.org
    }
}

/// `organization_hooks` for installations: read passes the reads but
/// `hooks.editable_by` hides every hook from it; write sees and changes
/// them; no permission is a 403 with the app message; another
/// organization's installation is a 404.
#[tokio::test]
async fn org_hooks_for_installations() {
    let (b, app) = setup().await;
    let install = |id: u64, org: u64, level: Option<AccountLevel>| Principal::Installation {
        installation_id: id,
        bot_id: 900 + id,
        grant: Grant::new(OrgInstallation { org, level }),
    };
    b.api.authn.insert_principal("i-read", install(1, 100, Some(AccountLevel::Read)));
    b.api.authn.insert_principal("i-write", install(2, 100, Some(AccountLevel::Write)));
    b.api.authn.insert_principal("i-none", install(3, 100, None));
    b.api.authn.insert_principal("i-other", install(4, 555, Some(AccountLevel::Write)));
    let hook = json!({"name": "web", "config": {"url": "https://e.com"}});
    let (s, _, body) = call(&app, "POST", "/organizations/100/hooks", Some("i-write"), Some(hook.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{body}");

    let (s, _, body) = call(&app, "GET", "/organizations/100/hooks", Some("i-write"), None).await;
    assert_eq!((s, j(&body).as_array().unwrap().len()), (StatusCode::OK, 1));
    let (s, _, body) = call(&app, "GET", "/organizations/100/hooks", Some("i-read"), None).await;
    assert_eq!((s, j(&body)), (StatusCode::OK, json!([])));
    let (s, _, _) = call(&app, "GET", "/organizations/100/hooks/1", Some("i-read"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let forbidden = json!("Resource not accessible by integration");
    let (s, _, body) = call(&app, "POST", "/organizations/100/hooks", Some("i-read"), Some(hook)).await;
    assert_eq!((s, j(&body)["message"].clone()), (StatusCode::FORBIDDEN, forbidden.clone()));
    let (s, _, body) = call(&app, "GET", "/organizations/100/hooks", Some("i-none"), None).await;
    assert_eq!((s, j(&body)["message"].clone()), (StatusCode::FORBIDDEN, forbidden));
    let (s, _, _) = call(&app, "GET", "/organizations/100/hooks", Some("i-other"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "DELETE", "/organizations/100/hooks/1", Some("i-write"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}
