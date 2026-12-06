use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_repo_admin::memory::MemRepoAdmin;
use gitvault_api_repo_admin::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_repo_admin::events::AdminEvent;
use gitvault_repo_admin::invitation::{Invitation, InvitationStore, InvitePermission};
use gitvault_repo_admin::memory::TransferCall;
use gitvault_repos::{Account, AccountKind, NetworkId, Repository, Visibility};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemRepoAdmin<Api>;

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
const STRANGER: u64 = 12;
const ORG: u64 = 100;
const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn repo(id: u64, name: &str, visibility: Visibility) -> Repository {
    Repository {
        id: rid(id),
        owner_id: ORG,
        owner_login: "acme".into(),
        owner_kind: AccountKind::Organization,
        name: name.into(),
        description: None,
        homepage: None,
        visibility,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(id),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_600_000_000,
        updated_at: 1_600_000_000,
        pushed_at: None,
    }
}

fn setup() -> (Arc<B>, Router) {
    let authz = MemGrants::default();
    authz.grant(ADMIN, Action::AdminRepo, rid(1));
    authz.grant(READER, Action::ReadRefs, rid(1));
    authz.grant(ADMIN, Action::AdminRepo, rid(2));
    authz.make_public(rid(2));
    // `repo_forker` is not a public read.
    authz.grant(STRANGER, Action::Fork, rid(2));
    authz.grant(READER, Action::Fork, rid(2));
    let authn = MemTokens::default();
    authn.insert("admin", ADMIN);
    authn.insert("reader", READER);
    authn.insert("stranger", STRANGER);
    authn.insert_principal("pat", Principal::with_grant(ADMIN, Arc::new(NoScopes)));
    let api = Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz,
        authn,
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
    };
    let b = Arc::new(MemRepoAdmin::new(api));
    b.repos.put(repo(1, "app", Visibility::Private));
    b.repos.put(repo(2, "site", Visibility::Public));
    b.accounts.insert(Account::org(ORG, "acme"));
    for (id, login) in [(ADMIN, "alice"), (READER, "rita"), (STRANGER, "sam")] {
        b.accounts.insert(Account::user(id, login));
        b.lookups.name_user(id, login);
    }
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, v, String::from_utf8_lossy(&bytes).into_owned())
}

/// Top-level keys in document order (serde_json's map sorts them). Nested
/// objects here never repeat a top-level key before its own position.
fn keys_of(raw: &str, v: &Value) -> Vec<String> {
    let mut keys: Vec<(usize, String)> =
        v.as_object().unwrap().keys().map(|k| (raw.find(&format!("\"{k}\":")).unwrap(), k.clone())).collect();
    keys.sort();
    keys.into_iter().map(|(_, k)| k).collect()
}

#[tokio::test]
async fn deploy_keys_crud() {
    let (b, app) = setup();
    let (s, v, raw) = call(&app, "POST", "/repositories/1/keys", Some("admin"), Some(json!({"key": format!("{ED} me@host"), "read_only": true}))).await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(
        keys_of(&raw, &v),
        ["id", "key", "created_at", "last_used", "url", "title", "verified", "read_only", "added_by", "enabled"]
    );
    assert_eq!(v["url"], "https://api.test/repos/acme/app/keys/1");
    assert_eq!(v["title"], "me@host");
    assert_eq!(v["read_only"], true);
    assert_eq!(v["added_by"], "alice");
    assert_eq!(v["last_used"], Value::Null);
    assert_eq!(v["created_at"], "2023-11-14T22:13:20Z");

    let (s, v, _) = call(&app, "POST", "/repositories/1/keys", Some("admin"), Some(json!({"key": ED}))).await;
    assert_eq!(s, 422);
    assert_eq!(
        v,
        json!({
            "message": "Validation Failed",
            "errors": [{"resource": "PublicKey", "code": "custom", "field": "key", "message": "key is already in use"}],
            "documentation_url": "https://docs.test/rest/deploy-keys/deploy-keys#create-a-deploy-key",
            "status": "422"
        })
    );
    let (s, v, _) = call(&app, "POST", "/repositories/1/keys", Some("admin"), Some(json!({"key": "nope"}))).await;
    assert_eq!(s, 422);
    assert_eq!(v["errors"][0]["message"], "key is invalid. You must supply a key in OpenSSH public key format");

    let (s, v, _) = call(&app, "GET", "/repositories/1/keys", Some("admin"), None).await;
    assert_eq!((s, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    let (s, _, _) = call(&app, "GET", "/repositories/1/keys/1", Some("reader"), None).await;
    assert_eq!(s, 404);
    let (s, v, _) = call(&app, "GET", "/repositories/1/keys", Some("pat"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by personal access token")));
    let (s, _, _) = call(&app, "GET", "/repositories/1/keys/x", Some("admin"), None).await;
    assert_eq!(s, 404);
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/keys/1", Some("admin"), None).await;
    assert_eq!(s, 204);
    assert!(matches!(b.events.take().last(), Some(AdminEvent::DeployKeyDeleted { key_id: 1, actor_id: Some(ADMIN), .. })));
    let (s, _, _) = call(&app, "GET", "/repositories/1/keys/1", Some("admin"), None).await;
    assert_eq!(s, 404);

    b.key_screen.disable_deploy_keys(rid(1));
    let (_, v, _) = call(&app, "POST", "/repositories/1/keys", Some("admin"), Some(json!({"key": ED}))).await;
    assert_eq!(
        v["errors"],
        json!([{"resource": "PublicKey", "code": "custom", "message": "Deploy keys are disabled for this repository"}])
    );
}

#[tokio::test]
async fn autolinks_crud() {
    let (_, app) = setup();
    let body = json!({"key_prefix": "TICKET-", "url_template": "https://t.test/<num>"});
    let (s, v, _) = call(&app, "POST", "/repositories/1/autolinks", Some("admin"), Some(body.clone())).await;
    assert_eq!(s, 201);
    assert_eq!(v, json!({"id": 1, "key_prefix": "TICKET-", "url_template": "https://t.test/<num>", "is_alphanumeric": true}));
    let (s, v, _) = call(&app, "POST", "/repositories/1/autolinks", Some("admin"), Some(body)).await;
    assert_eq!(s, 422);
    assert_eq!(v["errors"], json!([{"resource": "KeyLink", "code": "already_exists", "field": "key_prefix"}]));
    let (s, v, _) = call(&app, "POST", "/repositories/1/autolinks", Some("admin"), Some(json!({"key_prefix": 1}))).await;
    assert_eq!(s, 422);
    assert_eq!(
        v["message"],
        "Invalid request.\n\nInvalid property /key_prefix: `1` is not of type `string`.\nInvalid input: object is missing required key: url_template."
    );
    let (s, v, _) = call(&app, "GET", "/repositories/1/autolinks", Some("admin"), None).await;
    assert_eq!((s, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    let (s, _, _) = call(&app, "GET", "/repositories/1/autolinks/9", Some("admin"), None).await;
    assert_eq!(s, 404);
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/autolinks/1", Some("admin"), None).await;
    assert_eq!(s, 204);
    let (s, v, _) = call(&app, "DELETE", "/repositories/1/autolinks/1", Some("admin"), None).await;
    assert_eq!(s, 404);
    assert_eq!(v["documentation_url"], "https://docs.test/rest/repos/autolinks#delete-an-autolink-reference-from-a-repository");
}

#[tokio::test]
async fn topics_get_and_replace() {
    let (_, app) = setup();
    let (s, v, _) = call(&app, "PUT", "/repositories/1/topics", Some("admin"), Some(json!({"names": ["Rust", "web", "rust"]}))).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"names": ["rust", "web"]})));
    let (s, v, _) = call(&app, "GET", "/repositories/1/topics", Some("reader"), None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"names": ["rust", "web"]})));
    let (s, v, _) = call(&app, "PUT", "/repositories/1/topics", Some("admin"), Some(json!({"names": ["-bad"]}))).await;
    assert_eq!(s, 422);
    assert_eq!(
        v["errors"],
        json!(["must start with a lowercase letter or number, consist of 50 characters or less, and can include hyphens."])
    );
    let (s, v, _) = call(&app, "PUT", "/repositories/1/topics", Some("admin"), Some(json!({}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid request.\n\n\"names\" wasn't supplied.")));
    let (s, _, _) = call(&app, "PUT", "/repositories/1/topics", Some("reader"), Some(json!({"names": []}))).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn invitations_flow() {
    let (b, app) = setup();
    // An invitation for a non-member.
    let (s, v, raw) = call(&app, "PUT", "/repositories/1/collaborators/sam", Some("admin"), Some(json!({"permission": "triage"}))).await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(
        keys_of(&raw, &v),
        ["id", "node_id", "repository", "invitee", "inviter", "permissions", "created_at", "url", "html_url"]
    );
    assert_eq!(v["permissions"], "triage");
    assert_eq!(v["url"], "https://api.test/user/repository_invitations/1");
    assert_eq!(v["html_url"], "https://gitvault.test/acme/app/invitations");
    assert_eq!(v["invitee"], json!({"login": "sam", "id": STRANGER}));
    // Again: the existing invitation.
    let (s, v, _) = call(&app, "PUT", "/repositories/1/collaborators/sam", Some("admin"), None).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::CREATED, Some(1)));
    let (s, v, _) = call(&app, "PUT", "/repositories/1/collaborators/acme", Some("admin"), None).await;
    assert_eq!(s, 404);
    assert_eq!(v["message"], "acme is not a user");
    assert_eq!(v["documentation_url"], "https://docs.test/rest/reference/repos#add-a-repository-collaborator");
    let (s, v, _) = call(&app, "PUT", "/repositories/1/collaborators/sam", Some("admin"), Some(json!({"permission": "boss"}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("`boss` is not a valid permission.")));

    let (s, v, _) = call(&app, "GET", "/repositories/1/invitations", Some("admin"), None).await;
    assert_eq!(s, 200);
    assert_eq!(v[0]["expired"], false);
    // A reader of a private repository is forbidden rather than not found.
    let (s, v, _) = call(&app, "GET", "/repositories/1/invitations", Some("reader"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Must have admin rights to Repository.")));
    let (s, _, _) = call(&app, "GET", "/repositories/1/invitations", Some("stranger"), None).await;
    assert_eq!(s, 404);

    let (s, v, _) = call(&app, "PATCH", "/repositories/1/invitations/1", Some("admin"), Some(json!({"permissions": "nope"}))).await;
    assert_eq!((s, v["errors"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid permission nope")));
    let (s, v, _) = call(&app, "PATCH", "/repositories/1/invitations/1", Some("admin"), Some(json!({"permissions": "admin"}))).await;
    assert_eq!((s, v["permissions"].as_str()), (StatusCode::OK, Some("admin")));
    let (s, v, _) = call(&app, "PATCH", "/repositories/1/invitations/1", Some("admin"), Some(json!({"other": 1}))).await;
    assert_eq!(s, 422);
    assert_eq!(v["message"], "Invalid request.\n\nNo subschema in \"anyOf\" matched.\n\"permissions\" wasn't supplied.");

    // The invitee's side.
    let (s, v, _) = call(&app, "GET", "/user/repository_invitations", Some("stranger"), None).await;
    assert_eq!((s, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    let (s, _, _) = call(&app, "GET", "/user/repository_invitations", None, None).await;
    assert_eq!(s, 401);
    let (s, v, _) = call(&app, "PATCH", "/user/repository_invitations/1", Some("stranger"), Some(json!({"x": 1}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid request.\n\n\"x\" is not a permitted key.")));
    let (s, _, _) = call(&app, "PATCH", "/user/repository_invitations/1", Some("reader"), None).await;
    assert_eq!(s, 404);
    b.policy.two_factor_failures.lock().unwrap().insert(STRANGER);
    let (s, v, _) = call(&app, "PATCH", "/user/repository_invitations/1", Some("stranger"), None).await;
    assert_eq!(s, 403);
    assert_eq!(v["message"], "The acme organization requires all members to have two-factor authentication enabled.");
    assert_eq!(v["documentation_url"], "https://docs.test/v3/orgs/members/#edit-your-organization-membership");
    b.policy.two_factor_failures.lock().unwrap().clear();
    let (s, _, _) = call(&app, "PATCH", "/user/repository_invitations/1", Some("stranger"), None).await;
    assert_eq!(s, 204);
    assert!(b.invitations.list_for_repo(rid(1)).await.unwrap().is_empty());
    // Now a collaborator: the permission is updated in place.
    let (s, _, _) = call(&app, "PUT", "/repositories/1/collaborators/sam", Some("admin"), Some(json!({"permission": "read"}))).await;
    assert_eq!(s, 204);
}

#[tokio::test]
async fn invitation_decline_rescind_and_deleted_repo() {
    let (b, app) = setup();
    let inv = |id, repo| Invitation {
        id,
        repository_id: rid(repo),
        invitee_id: STRANGER,
        inviter_id: ADMIN,
        permission: Some(InvitePermission::Write),
        created_at: 1_700_000_000,
        can_expire: true,
    };
    b.invitations.put(inv(1, 1));
    b.invitations.put(inv(2, 1));
    let (s, _, _) = call(&app, "DELETE", "/user/repository_invitations/1", Some("stranger"), None).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/invitations/2", Some("admin"), None).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "DELETE", "/repositories/1/invitations/2", Some("admin"), None).await;
    assert_eq!(s, 404);
    let mut gone = repo(3, "gone", Visibility::Private);
    gone.active = false;
    b.repos.put(gone);
    b.invitations.put(inv(3, 3));
    let (s, v, _) = call(&app, "PATCH", "/user/repository_invitations/3", Some("stranger"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::CONFLICT, Some("The repository for this invitation has been deleted.")));
}

#[tokio::test]
async fn stars() {
    let (b, app) = setup();
    let (s, _, _) = call(&app, "PUT", "/user/starred/acme/site", Some("stranger"), None).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "GET", "/user/starred/acme/site", Some("stranger"), None).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "GET", "/user/starred/acme/site", None, None).await;
    assert_eq!(s, 401);
    let (s, _, _) = call(&app, "PUT", "/user/starred/acme/app", Some("stranger"), None).await;
    assert_eq!(s, 404);
    let (s, v, _) = call(&app, "PUT", "/user/starred/acme/site", Some("pat"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by personal access token")));

    let (s, v, _) = call(&app, "GET", "/repositories/2/stargazers", None, None).await;
    assert_eq!((s, v), (StatusCode::OK, json!([{"login": "sam", "id": STRANGER}])));
    let req = Request::get("/repositories/2/stargazers").header("accept", "application/vnd.gitvault.star+json").body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(v, json!([{"starred_at": "2023-11-14T22:13:20Z", "user": {"login": "sam", "id": STRANGER}}]));

    let (s, v, _) = call(&app, "GET", "/user/starred", Some("stranger"), None).await;
    assert_eq!((s, v), (StatusCode::OK, json!([{"id": 2, "full_name": "acme/site", "hash": "repository"}])));
    let (s, _, _) = call(&app, "GET", "/user/starred", None, None).await;
    assert_eq!(s, 401);
    let (s, v, _) = call(&app, "GET", &format!("/user/{STRANGER}/starred"), None, None).await;
    assert_eq!((s, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    b.policy.private_profiles.lock().unwrap().insert(STRANGER);
    let (_, v, _) = call(&app, "GET", &format!("/user/{STRANGER}/starred"), None, None).await;
    assert_eq!(v, json!([]));

    let (s, _, _) = call(&app, "DELETE", "/user/starred/acme/site", Some("stranger"), None).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "GET", "/user/starred/acme/site", Some("stranger"), None).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn forks() {
    let (b, app) = setup();
    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("stranger"), Some(json!({"default_branch_only": true}))).await;
    assert_eq!(s, 202, "{v}");
    assert_eq!(v["full_name"], "sam/site");
    assert_eq!(v["hash"], "full");
    let fork_id = v["id"].as_u64().unwrap();
    assert_eq!(b.cloner.clones(), vec![(rid(2), rid(fork_id), true)]);
    // Again: the existing fork.
    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("stranger"), None).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::ACCEPTED, Some(fork_id)));

    let (s, v, _) = call(&app, "GET", "/repositories/2/forks", None, None).await;
    assert_eq!((s, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    let (s, v, _) = call(&app, "GET", "/repositories/2/forks?sort=bogus", None, None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::BAD_REQUEST, Some("Invalid sort: \"bogus\".")));

    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("stranger"), Some(json!({"organization": "nobody"}))).await;
    assert_eq!(s, 422);
    assert_eq!(v["errors"], json!([{"resource": "Fork", "code": "invalid", "field": "organization"}]));
    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("stranger"), Some(json!({"organization": "rita"}))).await;
    assert_eq!(s, 422);
    assert_eq!(v["message"], "'rita' is the login for a user account. You must pass the login for an organization account.");
    b.policy.empty_repos.lock().unwrap().insert(rid(2));
    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("reader"), None).await;
    assert_eq!(s, 403);
    assert_eq!(v["message"], "The repository exists, but it contains no Git content. Empty repositories cannot be forked.");
    b.policy.empty_repos.lock().unwrap().clear();
    b.policy.fork.lock().unwrap().concurrency_limited = true;
    let (s, v, _) = call(&app, "POST", "/repositories/2/forks", Some("reader"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("Too many requests. Please try again later.")));
    let (s, _, _) = call(&app, "POST", "/repositories/1/forks", Some("stranger"), None).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn transfer() {
    let (b, app) = setup();
    let (s, v, _) = call(&app, "POST", "/repositories/1/transfer", Some("admin"), Some(json!({"new_owner": "ghost"}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid new_owner")));
    let (s, v, _) = call(&app, "POST", "/repositories/1/transfer", Some("admin"), Some(json!({}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Invalid request.\n\n\"new_owner\" wasn't supplied.")));
    let (s, _, _) = call(&app, "POST", "/repositories/1/transfer", None, Some(json!({"new_owner": "alice"}))).await;
    assert_eq!(s, 401);
    let (s, _, _) = call(&app, "POST", "/repositories/1/transfer", Some("reader"), Some(json!({"new_owner": "alice"}))).await;
    assert_eq!(s, 404);
    let (s, v, _) = call(&app, "POST", "/repositories/2/transfer", Some("reader"), Some(json!({"new_owner": "alice"}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Must have admin rights to Repository.")));

    let (s, v, _) = call(&app, "POST", "/repositories/1/transfer", Some("admin"), Some(json!({"new_owner": "acme"}))).await;
    assert_eq!(s, 422);
    assert_eq!(
        v["errors"],
        json!([{"resource": "Repository", "code": "unprocessable", "field": "data", "message": "Repositories cannot be transferred to the original owner"}])
    );
    let (s, v, _) = call(&app, "POST", "/repositories/1/transfer", Some("admin"), Some(json!({"new_owner": "sam"}))).await;
    assert_eq!(s, 422);
    assert_eq!(v["errors"][0]["message"], "You can only transfer a repository from an organization to yourself at this time");
    let (s, v, _) = call(&app, "POST", "/repositories/1/transfer", Some("admin"), Some(json!({"new_owner": "alice", "new_name": "mine"}))).await;
    assert_eq!(s, 202, "{v}");
    assert_eq!(v["hash"], "simple");
    assert_eq!(
        b.transfers.calls(),
        vec![TransferCall::Now { repo: rid(1), target: ADMIN, team_ids: vec![], new_name: "mine".into() }]
    );
}
