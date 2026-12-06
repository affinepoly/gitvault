use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_moderation::memory::MemModeration;
use gitvault_api_moderation::{routes, Ability};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_moderation::interaction::RepoRef;
use gitvault_moderation::{Account, AccountId, AccountKind, RepoId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemModeration<Api>;

const MONA: u64 = 1;
const HUBOT: u64 = 2;
const MALLORY: u64 = 3;
const SPAMMER: u64 = 4;
const ORG: u64 = 50;
const PUBLIC: u64 = 10;
const PRIVATE: u64 = 11;
const T0: i64 = 1_700_000_000;
const DOCS: &str = "https://docs.example.com/rest";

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

fn setup() -> (Arc<B>, Router) {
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
    api.authn.insert("mona", MONA);
    api.authn.insert("hubot", HUBOT);
    api.authn.insert_principal("fg", Principal::with_grant(MONA, Arc::new(Kind(CredentialKind::FineGrainedToken))));
    api.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: gitvault_core::auth::Grant::new(Kind(CredentialKind::App)) },
    );
    for (id, name) in [(PUBLIC, "app"), (PRIVATE, "secret")] {
        api.directory.insert(RepoInfo {
            id: gitvault_core::ids::RepoId::new(id).unwrap(),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    let b = Arc::new(MemModeration::new(Arc::new(api), T0));
    for (id, login, kind) in [
        (MONA, "mona", AccountKind::User),
        (HUBOT, "hubot", AccountKind::User),
        (MALLORY, "mallory", AccountKind::User),
        (SPAMMER, "spammer", AccountKind::User),
        (ORG, "octo", AccountKind::Organization),
    ] {
        let mut a = Account::new(id, login, kind);
        a.spammy = id == SPAMMER;
        b.directory.add(a);
        b.lookups.users.lock().unwrap().insert(AccountId(id), format!(r#"{{"login":"{login}","id":{id}}}"#));
    }
    b.directory.add_member(ORG, HUBOT);
    for (id, private) in [(PUBLIC, false), (PRIVATE, true)] {
        b.lookups
            .repositories
            .lock()
            .unwrap()
            .insert(RepoId(id), RepoRef { id: RepoId(id), owner: AccountId(ORG), owner_is_org: true, private });
    }
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

struct Res {
    status: StatusCode,
    link: Option<String>,
    text: String,
    body: Value,
}

async fn call(r: &Router, method: &str, path: &str, token: Option<&str>, body: &str) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = r.clone().oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    Res { status, link, text, body }
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": DOCS, "status": status.to_string()})
}

fn with_errors(status: u16, message: &str, errors: &str) -> Value {
    json!({"message": message, "errors": errors, "documentation_url": DOCS, "status": status.to_string()})
}

#[tokio::test]
async fn user_blocks() {
    let (_b, r) = setup();
    let m = Some("mona");

    let res = call(&r, "GET", "/user/blocks", None, "").await;
    assert_eq!((res.status, res.body), (StatusCode::UNAUTHORIZED, err(401, "Requires authentication")));
    let res = call(&r, "GET", "/user/blocks", Some("inst"), "").await;
    assert_eq!(res.body, err(403, "Resource not accessible by integration"));
    let res = call(&r, "PUT", "/user/blocks/hubot", Some("fg"), "").await;
    assert_eq!(res.body, err(403, "Resource not accessible by personal access token"));

    assert_eq!(call(&r, "PUT", "/user/blocks/hubot", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "PUT", "/user/blocks/spammer", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "PUT", "/user/blocks/mallory", m, "{\"ignored\":1}").await.status, StatusCode::NO_CONTENT);
    let res = call(&r, "PUT", "/user/blocks/HUBOT", m, "").await;
    assert_eq!((res.status, res.body), (StatusCode::UNPROCESSABLE_ENTITY, err(422, "Blocked user has already been blocked")));
    assert_eq!(call(&r, "PUT", "/user/blocks/mona", m, "").await.body, err(422, "Blocked user cannot be the blocking user"));
    assert_eq!(call(&r, "PUT", "/user/blocks/octo", m, "").await.body, err(422, "Blocked user is not a user"));
    assert_eq!(call(&r, "PUT", "/user/blocks/nobody", m, "").await.body, err(404, "Not Found"));
    assert_eq!(call(&r, "PUT", "/user/blocks/hubot", m, "{").await.body, err(400, "Problems parsing JSON"));

    // Spammy accounts are left out of the list and the check.
    let res = call(&r, "GET", "/user/blocks?per_page=1", m, "").await;
    assert_eq!(res.body, json!([{"login": "hubot", "id": 2}]));
    assert!(res.link.unwrap().contains("rel=\"next\""));
    let res = call(&r, "GET", "/user/blocks", m, "").await;
    assert_eq!(res.body, json!([{"login": "hubot", "id": 2}, {"login": "mallory", "id": 3}]));
    assert_eq!(call(&r, "GET", "/user/blocks/hubot", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", "/user/blocks/spammer", m, "").await.body, err(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/user/blocks/mona", m, "").await.status, StatusCode::NOT_FOUND);

    let res = call(&r, "DELETE", "/user/blocks/hubot", m, "{\"x\":1}").await;
    assert_eq!(res.body, err(422, "Invalid request.\n\n\"x\" is not a permitted key."));
    assert_eq!(call(&r, "DELETE", "/user/blocks/hubot", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "DELETE", "/user/blocks/hubot", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", "/user/blocks/hubot", m, "").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn org_blocks() {
    let (b, r) = setup();
    let m = Some("mona");
    assert_eq!(call(&r, "GET", "/organizations/50/blocks", m, "").await.body, err(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/organizations/50/blocks", None, "").await.status, StatusCode::UNAUTHORIZED);
    b.lookups.grant(MONA, Ability::ReadOrgBlocks(AccountId(ORG)));
    b.lookups.grant(MONA, Ability::ManageOrgBlocks(AccountId(ORG)));
    assert_eq!(call(&r, "GET", "/organizations/50/blocks", m, "").await.body, json!([]));
    assert_eq!(call(&r, "GET", "/organizations/1/blocks", m, "").await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "GET", "/organizations/x/blocks", m, "").await.status, StatusCode::NOT_FOUND);

    let res = call(&r, "PUT", "/organizations/50/blocks/hubot", m, "").await;
    assert_eq!(res.body, err(422, "Blocked user is an organization member"));
    assert!(res.text.starts_with(r#"{"message":"Blocked user is an organization member","documentation_url""#));
    assert_eq!(call(&r, "PUT", "/organizations/50/blocks/mallory", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", "/organizations/50/blocks", m, "").await.body, json!([{"login": "mallory", "id": 3}]));
    assert_eq!(call(&r, "GET", "/organizations/50/blocks/mallory", m, "").await.status, StatusCode::NO_CONTENT);
    let block = &b.blocks.all()[0];
    assert_eq!((block.blocker, block.actor, block.expires_at), (AccountId(ORG), Some(AccountId(ORG)), None));
    assert_eq!(call(&r, "DELETE", "/organizations/50/blocks/mallory", m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", "/organizations/50/blocks/mallory", m, "").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn repository_and_org_limits() {
    let (b, r) = setup();
    let m = Some("mona");
    let path = "/repositories/10/interaction-limits";

    // Public repository without the ability: 403 (forbid); private: 404.
    assert_eq!(call(&r, "GET", path, m, "").await.body, err(403, "Must have admin rights to Repository."));
    assert_eq!(call(&r, "GET", "/repositories/11/interaction-limits", m, "").await.body, err(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/repositories/99/interaction-limits", m, "").await.status, StatusCode::NOT_FOUND);

    for repo in [PUBLIC, PRIVATE] {
        b.lookups.grant(MONA, Ability::ReadRepoInteractionLimits(RepoId(repo)));
        b.lookups.grant(MONA, Ability::SetRepoInteractionLimits(RepoId(repo)));
    }
    let res = call(&r, "GET", "/repositories/11/interaction-limits", m, "").await;
    assert_eq!(
        (res.status, res.body),
        (
            StatusCode::METHOD_NOT_ALLOWED,
            with_errors(405, "Server Error", "Interaction limits are not available for private repositories.")
        )
    );
    assert_eq!(call(&r, "GET", path, m, "").await.body, json!({}));

    let res = call(&r, "PUT", path, m, r#"{"limit":"everyone"}"#).await;
    assert_eq!(
        res.body,
        err(
            422,
            "Invalid request.\n\neveryone is not a member of [\"existing_users\", \"contributors_only\", \"collaborators_only\"]."
        )
    );
    let res = call(&r, "PUT", path, m, r#"{"limit":"contributors_only","expiry":"one_week"}"#).await;
    assert_eq!(res.status, StatusCode::OK);
    let body = json!({"limit": "contributors_only", "origin": "repository", "expires_at": "2023-11-21T22:13:20Z"});
    assert_eq!(res.body, body);
    // Field order.
    assert_eq!(res.text, r#"{"limit":"contributors_only","origin":"repository","expires_at":"2023-11-21T22:13:20Z"}"#);
    assert_eq!(call(&r, "GET", path, m, "").await.body, body);

    // Organization limit.
    let org = "/organizations/50/interaction-limits";
    assert_eq!(call(&r, "GET", org, m, "").await.body, err(403, "Must have admin rights to Repository."));
    b.lookups.grant(MONA, Ability::ReadOrgInteractionLimits(AccountId(ORG)));
    b.lookups.grant(MONA, Ability::SetOrgInteractionLimits(AccountId(ORG)));
    let res = call(&r, "PUT", org, m, r#"{"limit":"existing_users"}"#).await;
    assert_eq!(res.body, json!({"limit": "existing_users", "origin": "organization", "expires_at": "2023-11-15T22:13:20Z"}));
    assert_eq!(call(&r, "GET", path, m, "").await.body["origin"], "organization");
    let conflict = with_errors(
        409,
        "Conflict",
        "You cannot set repository level interaction limits when an organization level limit is enabled.",
    );
    assert_eq!(call(&r, "PUT", path, m, r#"{"limit":"collaborators_only"}"#).await.body, conflict);
    assert_eq!(call(&r, "DELETE", path, m, "").await.body, conflict);

    // Expired a day later: the repository limit shows again.
    b.set_now(T0 + 86_400);
    assert_eq!(call(&r, "GET", path, m, "").await.body["origin"], "repository");
    b.set_now(T0);
    assert_eq!(call(&r, "DELETE", org, m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", org, m, "").await.body, json!({}));
    assert_eq!(call(&r, "DELETE", path, m, "{}").await.body, err(422, "Invalid request.\n\nFor 'properties', {} is not a null."));
    assert_eq!(call(&r, "DELETE", path, m, "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", path, m, "").await.body, json!({}));

    // Disabled deployments answer 404 everywhere.
    b.settings.lock().unwrap().interaction_limits_enabled = false;
    assert_eq!(call(&r, "GET", path, m, "").await.body, err(404, "Not Found"));
}

#[tokio::test]
async fn user_limits() {
    let (_b, r) = setup();
    let path = "/user/interaction-limits";
    assert_eq!(call(&r, "GET", path, None, "").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&r, "GET", path, Some("inst"), "").await.body, err(403, "Resource not accessible by integration"));
    assert_eq!(call(&r, "GET", path, Some("mona"), "").await.body, json!({}));
    let res = call(&r, "PUT", path, Some("mona"), r#"{"limit":"collaborators_only","expiry":"six_months"}"#).await;
    assert_eq!(res.body, json!({"limit": "collaborators_only", "origin": "user", "expires_at": "2024-05-14T22:13:20Z"}));
    assert_eq!(call(&r, "GET", path, Some("hubot"), "").await.body, json!({}));
    assert_eq!(call(&r, "PUT", path, Some("mona"), "").await.body, err(422, "Invalid request.\n\n\"limit\" wasn't supplied."));
    assert_eq!(call(&r, "DELETE", path, Some("mona"), "").await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", path, Some("mona"), "").await.body, json!({}));
}
