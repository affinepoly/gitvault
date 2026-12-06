use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_search::memory::{MemRepo, MemSearch};
use gitvault_api_search::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts as CoreFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_search::documents::{issue_document, repository_document, user_document, IssueInput, RepoFacts, RepositoryInput, UserInput};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemSearch<Api>;

const MONA: i64 = 1;
const OCTO: i64 = 10;

#[derive(Debug)]
struct Fine;
impl CredentialGrant for Fine {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, _: Action, _: &CoreFacts) -> bool {
        true
    }
}

fn setup() -> Router {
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
        config: ApiConfig { api_base: "https://api.example.com".into(), docs_base: "https://docs.example.com".into() },
    };
    api.authn.insert("mona", MONA as u64);
    api.authn.insert_principal("fg", Principal::with_grant(MONA as u64, Arc::new(Fine)));
    let b = MemSearch::new(Arc::new(api));
    b.world.users.lock().unwrap().extend([("mona".to_string(), MONA), ("octo".to_string(), OCTO)]);
    let repos = [(100, "app", true), (101, "secret", false)];
    for (id, name, public) in repos {
        b.world.repos.lock().unwrap().push(MemRepo { id, owner: "octo".into(), owner_id: OCTO, name: name.into(), public });
        b.engine.index(
            repository_document(&RepositoryInput {
                id,
                name: name.into(),
                name_with_owner: format!("octo/{name}"),
                network_id: id,
                owner_id: OCTO,
                created_at: "2019-05-01T00:00:00Z".into(),
                updated_at: "2020-05-01T00:00:00Z".into(),
                public,
                visibility: if public { "public" } else { "private" }.into(),
                stargazer_count: id - 99,
                searchable: true,
                ..RepositoryInput::default()
            })
            .unwrap(),
        );
    }
    b.world.grants.lock().unwrap().insert((MONA, 101));
    // 45 public issues and one private.
    for n in 1..=46 {
        let repo_id = if n == 46 { 101 } else { 100 };
        b.engine.index(
            issue_document(&IssueInput {
                id: n,
                title: format!("crash number {n}"),
                body: "boom".into(),
                author_id: MONA,
                repo: RepoFacts { id: repo_id, network_id: repo_id, public: repo_id == 100, has_issues: true, ..RepoFacts::default() },
                state: "open".into(),
                number: n,
                created_at: format!("2020-01-01T00:00:{:02}Z", n % 60),
                updated_at: "2020-02-01T10:00:00Z".into(),
                ..IssueInput::default()
            })
            .unwrap(),
        );
    }
    b.engine.index(
        user_document(&UserInput {
            id: MONA,
            login: "mona".into(),
            followers: 3,
            created_at: "2015-01-01T00:00:00Z".into(),
            searchable: true,
            ..Default::default()
        })
        .unwrap(),
    );
    routes::<B>().with_state(Arc::new(b))
}

async fn get(r: &Router, uri: &str, token: Option<&str>) -> Response<Body> {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    r.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap()
}

async fn text(res: Response<Body>) -> String {
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

async fn body(res: Response<Body>) -> Value {
    serde_json::from_str(&text(res).await).unwrap()
}

fn link(res: &Response<Body>) -> Option<String> {
    res.headers().get("link").map(|v| v.to_str().unwrap().to_owned())
}

#[tokio::test]
async fn repositories_public_and_private() {
    let r = setup();
    let res = get(&r, "/search/repositories?q=org:octo&sort=stars&order=asc", None).await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers().get("cache-control").unwrap(), "no-cache");
    assert_eq!(text(res).await, r#"{"total_count":1,"incomplete_results":false,"items":[{"id":100,"type":"repository","score":1.0}]}"#);
    let v = body(get(&r, "/search/repositories?q=org:octo&sort=stars&order=asc", Some("mona")).await).await;
    assert_eq!(v["total_count"], 2);
    assert_eq!(v["items"][0]["id"], 100);
    // A narrowing credential searches public data only.
    let v = body(get(&r, "/search/repositories?q=org:octo", Some("fg")).await).await;
    assert_eq!(v["total_count"], 1);
}

#[tokio::test]
async fn issues_pagination_links() {
    let r = setup();
    let res = get(&r, "/search/issues?q=crash&per_page=20&page=2", None).await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        link(&res).as_deref(),
        Some(r#"<https://api.example.com/search/issues?q=crash&per_page=20&page=1>; rel="prev", <https://api.example.com/search/issues?q=crash&per_page=20&page=3>; rel="next", <https://api.example.com/search/issues?q=crash&per_page=20&page=3>; rel="last", <https://api.example.com/search/issues?q=crash&per_page=20&page=1>; rel="first""#)
    );
    let v = body(res).await;
    assert_eq!(v["total_count"], 45);
    assert_eq!(v["items"].as_array().unwrap().len(), 20);
    let v = body(get(&r, "/search/issues?q=crash", Some("mona")).await).await;
    assert_eq!(v["total_count"], 46);
}

#[tokio::test]
async fn result_window_cap() {
    let r = setup();
    let res = get(&r, "/search/issues?q=crash&page=35", None).await;
    assert_eq!(res.status(), 422);
    assert_eq!(
        text(res).await,
        r#"{"message":"Only the first 1000 search results are available","documentation_url":"https://docs.example.com/v3/search/","status":"422"}"#
    );
    assert_eq!(get(&r, "/search/issues?q=crash&page=34", None).await.status(), 200);
}

#[tokio::test]
async fn users() {
    let r = setup();
    let v = body(get(&r, "/search/users?q=mona", None).await).await;
    assert_eq!(v["total_count"], 1);
    assert_eq!(v["items"][0], json!({"id": 1, "type": "user", "score": 1.0}));
}

#[tokio::test]
async fn q_validation() {
    let r = setup();
    for uri in ["/search/users", "/search/users?q=", "/search/repositories?q=+++"] {
        let res = get(&r, uri, None).await;
        assert_eq!(res.status(), 422, "{uri}");
        assert_eq!(
            text(res).await,
            r#"{"message":"Validation Failed","errors":[{"resource":"Search","field":"q","code":"missing"}],"documentation_url":"https://docs.example.com/v3/search","status":"422"}"#
        );
    }
    let res = get(&r, "/search/issues?q=%FF", None).await;
    assert_eq!(res.status(), 422);
    assert_eq!(body(res).await["errors"][0]["code"], "unprocessable");

    let res = get(&r, "/search/issues?q=repo:octo/secret", None).await;
    assert_eq!(res.status(), 422);
    let t = text(res).await;
    assert!(t.starts_with(r#"{"message":"Validation Failed","errors":[{"message":""#), "{t}");
    assert!(t.ends_with(r#"","resource":"Search","field":"q","code":"invalid"}],"documentation_url":"https://docs.example.com/v3/search/","status":"422"}"#), "{t}");
}

#[tokio::test]
async fn bad_credentials() {
    let r = setup();
    let res = get(&r, "/search/users?q=mona", Some("nope")).await;
    assert_eq!(res.status(), 401);
    assert_eq!(body(res).await["message"], "Bad credentials");
}
