//! Repository endpoints (`gitvault_api::repos`), checked against the legacy
//! behaviour of app/api/repositories.rb.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::app::RepoAbilities;
use gitvault_api::repos::{routes, ReposBackend, ReposConfig};
use gitvault_api::stores::AnyAbilities;
use gitvault_authz::{AbilityAuthorizer, OrgRole, RepoRole, RoleRef};
use gitvault_core::auth::CredentialAuthorizer;
use gitvault_core::memory::MemTokens;
use gitvault_core::RepoId;
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};
use gitvault_repos::{service, MemAccounts, MemRepoStore};

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";

// Users
const OCTO: u64 = 1; // owns user repos
const READER: u64 = 2; // read on private repo 11
const STRANGER: u64 = 3;
const ORG_OWNER: u64 = 4;
const ORG_MEMBER: u64 = 5;
const ORG: u64 = 100;

#[derive(Default)]
struct Git {
    branches: Mutex<HashMap<RepoId, HashSet<String>>>,
    /// Repositories whose git directory cannot be created.
    fail_init: Mutex<HashSet<RepoId>>,
}

type Authz = CredentialAuthorizer<AbilityAuthorizer<RepoAbilities<MemRepoStore>>, AbilityAuthorizer<RepoAbilities<MemRepoStore>>>;

struct TestBackend {
    repos: Arc<MemRepoStore>,
    tokens: MemTokens,
    authz: Authz,
    abilities: Arc<AnyAbilities>,
    accounts: MemAccounts,
    git: Git,
    cfg: ReposConfig,
}

impl ReposBackend for TestBackend {
    type Store = MemRepoStore;
    type Authn = MemTokens;
    type Authz = Authz;
    type Abilities = AnyAbilities;
    type Accounts = MemAccounts;
    fn repos(&self) -> &MemRepoStore {
        &self.repos
    }
    fn authn(&self) -> &MemTokens {
        &self.tokens
    }
    fn authz(&self) -> &Authz {
        &self.authz
    }
    fn abilities(&self) -> &AnyAbilities {
        &self.abilities
    }
    fn accounts(&self) -> &MemAccounts {
        &self.accounts
    }
    fn repos_config(&self) -> &ReposConfig {
        &self.cfg
    }
    fn now(&self) -> i64 {
        1_700_000_000
    }
    fn repo_is_empty(&self, repo: RepoId) -> impl Future<Output = bool> + Send + '_ {
        let empty = self.git.branches.lock().unwrap().get(&repo).is_none_or(|b| b.is_empty());
        async move { empty }
    }
    fn init_repository<'a>(&'a self, repo: RepoId, _: &'a str) -> impl Future<Output = Result<(), String>> + Send + 'a {
        let fail = self.git.fail_init.lock().unwrap().contains(&repo);
        if !fail {
            self.git.branches.lock().unwrap().entry(repo).or_default();
        }
        async move { if fail { Err("disk full".into()) } else { Ok(()) } }
    }
    fn branch_exists<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = bool> + Send + 'a {
        let e = self.git.branches.lock().unwrap().get(&repo).is_some_and(|b| b.contains(name));
        async move { e }
    }
}

fn repo(id: u64, owner: &Account, name: &str, vis: Visibility) -> Repository {
    Repository {
        id: RepoId::new(id).unwrap(),
        owner_id: owner.id,
        owner_login: owner.login.clone(),
        owner_kind: owner.kind,
        name: name.into(),
        description: None,
        homepage: None,
        visibility: vis,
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
        created_at: 1_600_000_000 + id as i64,
        updated_at: 1_600_000_000 + id as i64,
        pushed_at: None,
    }
}

/// octo: 10 `hello` (public, has main+dev), 11 `secret` (private), 12 `zeta` (public, empty).
/// stranger owns 13 `forky`, a public fork of 10.
/// org `acme` (id 100): 20 `site` (public), 21 `infra` (private, member has write).
struct World {
    app: axum::Router,
    b: Arc<TestBackend>,
}

fn world() -> World {
    let octo = Account::user(OCTO, "octo");
    let stranger = Account::user(STRANGER, "stranger");
    let mut acme = Account::org(ORG, "acme");
    acme.members_can_create_repositories = false;
    acme.members_can_delete_repositories = false;
    let repos = Arc::new(MemRepoStore::new());
    let abilities = Arc::new(AnyAbilities::default());
    let layer = || AbilityAuthorizer::new(RepoAbilities { repos: repos.clone(), abilities: abilities.clone() });
    let b = TestBackend {
        authz: CredentialAuthorizer::new(layer(), layer()),
        repos,
        tokens: MemTokens::default(),
        abilities,
        accounts: MemAccounts::default(),
        git: Git::default(),
        cfg: ReposConfig {
            api_base: API.into(),
            docs_base: DOCS.into(),
            web_base: "https://gitvault.test".into(),
            avatars_base: "https://avatars.gitvault.test".into(),
            ssh_base: None,
        },
    };
    for a in [octo.clone(), Account::user(READER, "reader"), stranger.clone(), Account::user(ORG_OWNER, "boss"), Account::user(ORG_MEMBER, "mem"), acme.clone()] {
        b.accounts.insert(a);
    }
    for (t, id) in [("octo", OCTO), ("reader", READER), ("stranger", STRANGER), ("boss", ORG_OWNER), ("mem", ORG_MEMBER)] {
        b.tokens.insert(t, id);
    }
    b.repos.put(repo(10, &octo, "hello", Visibility::Public));
    b.repos.put(repo(11, &octo, "secret", Visibility::Private));
    b.repos.put(repo(12, &octo, "zeta", Visibility::Public));
    let mut fork = repo(13, &stranger, "forky", Visibility::Public);
    fork.parent_id = RepoId::new(10);
    fork.network_id = NetworkId(10);
    b.repos.put(fork);
    b.repos.put(repo(20, &acme, "site", Visibility::Public));
    b.repos.put(repo(21, &acme, "infra", Visibility::Private));
    b.abilities.grant_user(READER, RepoId::new(11).unwrap(), RoleRef::Preset(RepoRole::Read));
    b.abilities.set_org_role(ORG_OWNER, ORG, OrgRole::Owner);
    b.abilities.set_org_role(ORG_MEMBER, ORG, OrgRole::Member);
    b.abilities.grant_user(ORG_MEMBER, RepoId::new(21).unwrap(), RoleRef::Preset(RepoRole::Write));
    b.abilities.grant_user(ORG_MEMBER, RepoId::new(20).unwrap(), RoleRef::Preset(RepoRole::Admin));
    {
        let mut g = b.git.branches.lock().unwrap();
        g.insert(RepoId::new(10).unwrap(), ["main".to_string(), "dev".to_string()].into());
        g.insert(RepoId::new(11).unwrap(), ["main".to_string()].into());
    }
    let b = Arc::new(b);
    World { app: routes::<TestBackend>().with_state(b.clone()), b }
}

struct Res {
    status: StatusCode,
    body: Value,
    raw: String,
    link: Option<String>,
}

async fn call(w: &World, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(Body::from(body.unwrap_or("").to_owned())).unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, body, raw, link }
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string()})
}

// ------------------------------------------------------------------ GET

#[tokio::test]
async fn get_public_repo_anonymously() {
    let w = world();
    let r = call(&w, "GET", "/repositories/10", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["full_name"], "octo/hello");
    assert_eq!(r.body["private"], false);
    assert_eq!(r.body["visibility"], "public");
    assert_eq!(r.body["owner"]["login"], "octo");
    assert_eq!(r.body["owner"]["type"], "User");
    assert_eq!(r.body["url"], format!("{API}/repos/octo/hello"));
    assert_eq!(r.body["html_url"], "https://gitvault.test/octo/hello");
    assert_eq!(r.body["created_at"], "2020-09-13T12:26:50Z");
    assert!(r.body.get("permissions").is_none(), "no current_user, no permissions");
    assert!(r.body.get("allow_squash_merge").is_none());
    // Legacy key order: identifier fields first, network counts last.
    assert!(r.raw.starts_with(r#"{"id":10,"node_id":"#));
    assert!(r.raw.ends_with(r#""network_count":0,"subscribers_count":0}"#));
}

#[tokio::test]
async fn get_private_repo_is_masked() {
    let w = world();
    assert_eq!(call(&w, "GET", "/repositories/11", None, None).await.body, err(404, "Not Found"));
    assert_eq!(call(&w, "GET", "/repositories/11", Some("stranger"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", "/repositories/999", Some("octo"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", "/repositories/abc", Some("octo"), None).await.status, StatusCode::NOT_FOUND);
    let r = call(&w, "GET", "/repositories/11", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body["permissions"],
        json!({"admin": false, "maintain": false, "push": false, "triage": false, "pull": true})
    );
    // Owner: admin and merge settings.
    let r = call(&w, "GET", "/repositories/11", Some("octo"), None).await;
    assert_eq!(r.body["permissions"]["admin"], true);
    assert_eq!(r.body["allow_squash_merge"], true);
    assert_eq!(r.body["merge_commit_title"], "MERGE_MESSAGE");
}

#[tokio::test]
async fn bad_credentials_are_401_first() {
    let w = world();
    let r = call(&w, "GET", "/repositories/999", Some("nope"), None).await;
    assert_eq!(r.body, err(401, "Bad credentials"));
}

#[tokio::test]
async fn fork_has_parent_and_source() {
    let w = world();
    let r = call(&w, "GET", "/repositories/13", None, None).await;
    assert_eq!(r.body["fork"], true);
    assert_eq!(r.body["parent"]["full_name"], "octo/hello");
    assert_eq!(r.body["source"]["full_name"], "octo/hello");
    let org = call(&w, "GET", "/repositories/20", None, None).await;
    assert_eq!(org.body["organization"]["login"], "acme");
    assert_eq!(org.body["organization"]["type"], "Organization");
    assert_eq!(org.body["custom_properties"], json!({}));
}

// --------------------------------------------------------------- create

#[tokio::test]
async fn create_for_user() {
    let w = world();
    assert_eq!(
        call(&w, "POST", "/user/repos", None, Some(r#"{"name":"x"}"#)).await.body,
        err(401, "Requires authentication")
    );
    assert_eq!(
        call(&w, "POST", "/user/repos", Some("octo"), None).await.body,
        err(400, "Body should be a JSON object")
    );
    assert_eq!(
        call(&w, "POST", "/user/repos", Some("octo"), Some("{")).await.body,
        err(400, "Problems parsing JSON")
    );
    assert_eq!(
        call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"x","public":true,"private":true}"#)).await.body,
        err(422, "Cannot send public and private attributes. Pick one.")
    );
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"My Repo.git","private":true,"description":"d"}"#)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["name"], "My-Repo");
    assert_eq!(r.body["private"], true);
    assert_eq!(r.body["visibility"], "private");
    assert_eq!(r.body["description"], "d");
    assert_eq!(r.body["permissions"]["admin"], true);
    assert_eq!(r.body["allow_merge_commit"], true);
    // `visibility` is ignored by this endpoint.
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"v","visibility":"private"}"#)).await;
    assert_eq!(r.body["visibility"], "public");
}

#[tokio::test]
async fn create_validation_errors() {
    let w = world();
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"description":"x"}"#)).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body,
        json!({
            "message": "Repository creation failed.",
            "errors": [
                {"resource": "Repository", "code": "missing_field", "field": "name"},
                {"resource": "Repository", "code": "custom", "field": "name", "message": "name is too short (minimum is 1 character)"}
            ],
            "documentation_url": format!("{DOCS}/rest"),
            "status": "422"
        })
    );
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"HELLO"}"#)).await;
    assert_eq!(
        r.body["errors"],
        json!([{"resource": "Repository", "code": "custom", "field": "name", "message": "name already exists on this account"}])
    );
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"x.wiki"}"#)).await;
    assert_eq!(r.body["errors"][0]["message"], "name cannot end in .wiki");
    let long = format!(r#"{{"name":"ok","description":"{}"}}"#, "a".repeat(351));
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(&long)).await;
    assert_eq!(r.body["errors"][0]["message"], "description cannot be more than 350 characters");
}

#[tokio::test]
async fn create_in_org() {
    let w = world();
    let forbidden = err(403, "You need admin access to the organization before adding a repository to it.");
    assert_eq!(call(&w, "POST", "/organizations/999/repos", Some("boss"), Some("{}")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "POST", "/organizations/1/repos", Some("octo"), Some("{}")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "POST", "/organizations/100/repos", None, Some("{}")).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&w, "POST", "/organizations/100/repos", Some("stranger"), Some(r#"{"name":"a"}"#)).await.body, forbidden);
    // Members cannot create when the org setting is off.
    assert_eq!(call(&w, "POST", "/organizations/100/repos", Some("mem"), Some(r#"{"name":"a"}"#)).await.body, forbidden);
    assert_eq!(
        call(&w, "POST", "/organizations/100/repos", Some("boss"), Some(r#"{"name":"a","visibility":"secret"}"#)).await.body,
        err(422, "Invalid visibility. Valid visibilities are: public, private, internal")
    );
    let r = call(&w, "POST", "/organizations/100/repos", Some("boss"), Some(r#"{"name":"a","visibility":"internal"}"#)).await;
    assert_eq!(
        r.body,
        json!({
            "message": "Only organizations associated with an enterprise can set visibility to internal",
            "errors": [],
            "documentation_url": format!("{DOCS}/rest"),
            "status": "422"
        })
    );
    // `visibility` overrides `private`.
    let r = call(&w, "POST", "/organizations/100/repos", Some("boss"), Some(r#"{"name":"b","private":true,"visibility":"public"}"#)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["visibility"], "public");
    let r = call(&w, "POST", "/organizations/100/repos", Some("boss"), Some(r#"{"name":"a","private":true}"#)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["full_name"], "acme/a");
    assert_eq!(r.body["visibility"], "private");
    assert_eq!(r.body["organization"]["login"], "acme");
}

// --------------------------------------------------------------- update

#[tokio::test]
async fn update_requires_admin_and_masks() {
    let w = world();
    assert_eq!(call(&w, "PATCH", "/repositories/11", Some("reader"), Some("{}")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "PATCH", "/repositories/10", None, Some("{}")).await.status, StatusCode::NOT_FOUND);
    // Body is parsed before the repository is looked up.
    assert_eq!(call(&w, "PATCH", "/repositories/999", Some("octo"), Some("[]")).await.body, err(400, "Body should be a JSON object"));
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"description":"new"}"#)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["description"], "new");
    // POST is an alias.
    let r = call(&w, "POST", "/repositories/10", Some("octo"), Some(r#"{"homepage":"https://x"}"#)).await;
    assert_eq!(r.body["homepage"], "https://x");
}

#[tokio::test]
async fn rename_creates_redirect() {
    let w = world();
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"name":"hello 2"}"#)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["name"], "hello-2");
    let octo = Account::user(OCTO, "octo");
    let found = service::find_by_nwo(&*w.b.repos, &octo, "hello").await.unwrap().unwrap();
    assert_eq!(found.id.get(), 10);

    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"name":"zeta"}"#)).await;
    assert_eq!(
        r.body,
        json!({
            "message": "Validation Failed",
            "errors": [{"resource": "Repository", "code": "custom", "field": "name", "message": "name already exists on this account"}],
            "documentation_url": format!("{DOCS}/rest"),
            "status": "422"
        })
    );
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"name":"hello-2.git"}"#)).await;
    assert_eq!(r.body["errors"][0]["message"], "name same name");
}

#[tokio::test]
async fn update_description_validation() {
    let w = world();
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"description":"a\u0007b"}"#)).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["message"], "description control characters are not allowed");
    // Nothing was stored.
    let g = call(&w, "GET", "/repositories/10", None, None).await;
    assert_eq!(g.body["description"], Value::Null);
}

#[tokio::test]
async fn update_visibility() {
    let w = world();
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"private":true}"#)).await;
    assert_eq!(r.body["visibility"], "private");
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"visibility":"public","private":true}"#)).await;
    assert_eq!(r.body["visibility"], "public", "visibility overrides private");
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"visibility":"internal"}"#)).await;
    assert_eq!(r.body, err(422, "Only organization-owned repositories can have internal visibility"));
    // A fork that matches its root's visibility cannot change it.
    let r = call(&w, "PATCH", "/repositories/13", Some("stranger"), Some(r#"{"private":true}"#)).await;
    assert_eq!(
        r.body["errors"],
        json!([{"resource": "Repository", "code": "custom", "message": "Public forks can't be made private"}])
    );
    assert_eq!(r.body["message"], "Validation Failed");
}

#[tokio::test]
async fn update_archived() {
    let w = world();
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"archived":true}"#)).await;
    assert_eq!(r.body["archived"], true);
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"archived":false}"#)).await;
    assert_eq!(r.body["archived"], false);
    // Archived org blocks unarchive.
    let mut acme = w.b.accounts_by_login("acme");
    acme.archived = true;
    w.b.accounts.insert(acme);
    let mut site = w.b.repos.get_sync(20);
    site.archived = true;
    w.b.repos.put(site);
    let r = call(&w, "PATCH", "/repositories/20", Some("boss"), Some(r#"{"archived":false}"#)).await;
    assert_eq!(r.body, err(422, "Repository cannot be unarchived because its parent organization is archived."));
}

#[tokio::test]
async fn update_default_branch() {
    let w = world();
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"default_branch":"dev"}"#)).await;
    assert_eq!(r.body["default_branch"], "dev");
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"default_branch":"nope"}"#)).await;
    assert_eq!(
        r.body["errors"],
        json!([{
            "message": "The branch nope was not found. Please push that ref first or create it via the Git Data API.",
            "resource": "Repository", "field": "default_branch", "code": "invalid"
        }])
    );
    let r = call(&w, "PATCH", "/repositories/10", Some("octo"), Some(r#"{"default_branch":"refs/heads/main"}"#)).await;
    assert_eq!(r.body["errors"][0]["message"], "Sorry, branch names starting with 'refs/heads/' are not allowed.");
    let r = call(&w, "PATCH", "/repositories/12", Some("octo"), Some(r#"{"default_branch":"main"}"#)).await;
    assert_eq!(
        r.body["errors"][0]["message"],
        "Cannot update default branch for an empty repository. Please init the repository and push first."
    );
}

// --------------------------------------------------------------- delete

#[tokio::test]
async fn delete_rules() {
    let w = world();
    let forbid = err(403, "Must have admin rights to Repository.");
    // Visible without admin: 403. Hidden: 404.
    assert_eq!(call(&w, "DELETE", "/repositories/11", Some("reader"), None).await.body, forbid);
    assert_eq!(call(&w, "DELETE", "/repositories/10", None, None).await.body, forbid);
    assert_eq!(call(&w, "DELETE", "/repositories/11", Some("stranger"), None).await.status, StatusCode::NOT_FOUND);
    // Org members with admin cannot delete when the org forbids it.
    assert_eq!(
        call(&w, "DELETE", "/repositories/20", Some("mem"), None).await.body,
        err(403, "Organization members cannot delete repositories.")
    );
    let r = call(&w, "DELETE", "/repositories/11", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(r.raw, "");
    assert_eq!(call(&w, "GET", "/repositories/11", Some("octo"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "DELETE", "/repositories/20", Some("boss"), None).await.status, StatusCode::NO_CONTENT);
}

// ----------------------------------------------------------------- list

#[tokio::test]
async fn list_for_user_is_public_only_and_paginated() {
    let w = world();
    let r = call(&w, "GET", "/user/1/repos", Some("octo"), None).await;
    let names: Vec<&str> = r.body.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["hello", "zeta"]);
    assert_eq!(r.body[0]["permissions"]["admin"], true);
    let r = call(&w, "GET", "/user/1/repos?per_page=1&direction=desc", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["name"], "zeta");
    assert!(r.body[0].get("permissions").is_none());
    assert_eq!(
        r.link.as_deref(),
        Some(r#"<https://api.gitvault.test/user/1/repos?direction=desc&page=2&per_page=1>; rel="next", <https://api.gitvault.test/user/1/repos?direction=desc&page=2&per_page=1>; rel="last""#)
    );
    assert_eq!(call(&w, "GET", "/user/999/repos", None, None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn list_for_org() {
    let w = world();
    let r = call(&w, "GET", "/organizations/100/repos", None, None).await;
    let names: Vec<&str> = r.body.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["site"]);
    // current_user || User.new: permissions are always present.
    assert_eq!(r.body[0]["permissions"]["pull"], true);
    assert_eq!(r.body[0]["custom_properties"], json!({}));
    let r = call(&w, "GET", "/organizations/100/repos", Some("mem"), None).await;
    let names: Vec<&str> = r.body.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["site", "infra"]);
    let r = call(&w, "GET", "/organizations/100/repos?type=private", Some("mem"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["permissions"]["push"], true);
    let r = call(&w, "GET", "/organizations/100/repos?type=private", Some("stranger"), None).await;
    assert_eq!(r.body, json!([]));
    assert_eq!(call(&w, "GET", "/organizations/1/repos", None, None).await.status, StatusCode::NOT_FOUND);
}

// Test-only accessors.
trait Peek {
    fn accounts_by_login(&self, login: &str) -> Account;
}
impl Peek for TestBackend {
    fn accounts_by_login(&self, login: &str) -> Account {
        use gitvault_repos::AccountLookup;
        self.accounts.by_login(login).unwrap()
    }
}
trait GetSync {
    fn get_sync(&self, id: u64) -> Repository;
}
impl GetSync for MemRepoStore {
    fn get_sync(&self, id: u64) -> Repository {
        use gitvault_repos::RepoStore;
        let fut = self.get(RepoId::new(id).unwrap());
        futures_lite_block_on(fut).unwrap().unwrap()
    }
}

/// The in-memory store's futures are ready immediately.
fn futures_lite_block_on<F: Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("in-memory future was pending"),
    }
}

// ------------------------------------------------- narrowing credentials
//
// Credentials only narrow (fundamental 07, decision 5): a token gets the
// intersection of its user's abilities and its grant. Legacy roles:
// `repo_metadata_reader` (get), `repo_administration_writer` (update),
// `repo_deleter` with scope `delete_repo` (delete), `repo_creator` /
// `private_repo_creator` (create); config/access_control/roles.rb:110-128,
// 662-667, 841-846, 981-985.

mod narrowing {
    use super::*;
    use gitvault_apps::installation::{InstallationId, RepositorySelection as AppRepos};
    use gitvault_apps::{AccessGrant, Account as AppAccount, Level};
    use gitvault_auth::{FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, Target, TokenGrant};
    use gitvault_core::auth::{CredentialKind, Principal};

    const PAT_MSG: &str = "Resource not accessible by personal access token";
    const APP_MSG: &str = "Resource not accessible by integration";
    const ADMIN_MSG: &str = "Must have admin rights to Repository.";

    fn classic(w: &World, token: &str, user: u64, scopes: &[&str]) {
        let g = TokenGrant::Classic {
            kind: CredentialKind::PersonalAccessToken,
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
        };
        w.b.tokens.insert_principal(token, Principal::with_grant(user, Arc::new(g)));
    }

    fn fine_grained(w: &World, token: &str, user: u64, repos: &[u64], perms: &[(&str, PermissionLevel)]) {
        let g = TokenGrant::FineGrained(FineGrantedAccess {
            grants: vec![Grant {
                target: Target::User(user),
                repository_selection: RepositorySelection::Subset,
                repository_ids: repos.to_vec(),
                permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            }],
        });
        w.b.tokens.insert_principal(token, Principal::with_grant(user, Arc::new(g)));
    }

    fn installation(w: &World, token: &str, repos: &[u64], perms: &[(&str, Level)]) {
        let grant = AccessGrant {
            installation_id: InstallationId(7),
            target: AppAccount::org(ORG),
            permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            repositories: AppRepos::Selected(repos.iter().map(|&r| RepoId::new(r).unwrap()).collect()),
            scoped: false,
        };
        w.b.tokens.insert_principal(token, gitvault_apps::authz::installation_principal(grant, 900));
    }

    const PATCH: Option<&str> = Some(r#"{"description":"changed"}"#);

    #[tokio::test]
    async fn scopeless_classic_pat_reads_only_public_repositories() {
        let w = world();
        classic(&w, "none", OCTO, &[]);
        // Private: every verb is the masked 404 (no forbidden message for scopes).
        assert_eq!(call(&w, "GET", "/repositories/11", Some("none"), None).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "PATCH", "/repositories/11", Some("none"), PATCH).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("none"), None).await.body, err(404, "Not Found"));
        // Public: readable, but not editable without `public_repo`, and the
        // delete is forbidden (`forbids_when_deleting_repo?` is true).
        assert_eq!(call(&w, "GET", "/repositories/10", Some("none"), None).await.status, StatusCode::OK);
        assert_eq!(call(&w, "PATCH", "/repositories/10", Some("none"), PATCH).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "DELETE", "/repositories/10", Some("none"), None).await.body, err(403, ADMIN_MSG));
        // repo_creator needs `public_repo`: logged in, so 404 (not 401).
        let r = call(&w, "POST", "/user/repos", Some("none"), Some(r#"{"name":"new"}"#)).await;
        assert_eq!(r.body, err(404, "Not Found"));
        assert!(w.b.repos.get_sync(11).active);
        assert!(w.b.repos.get_sync(10).active);
    }

    #[tokio::test]
    async fn repo_scope_without_delete_repo_cannot_delete() {
        let w = world();
        classic(&w, "repo", OCTO, &["repo"]);
        assert_eq!(call(&w, "GET", "/repositories/11", Some("repo"), None).await.status, StatusCode::OK);
        assert_eq!(call(&w, "PATCH", "/repositories/11", Some("repo"), PATCH).await.status, StatusCode::OK);
        // The user can see the repository, so legacy answers 403 (roles.rb:982).
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("repo"), None).await.body, err(403, ADMIN_MSG));
        assert!(w.b.repos.get_sync(11).active);
        // With `delete_repo` it goes through.
        classic(&w, "del", OCTO, &["repo", "delete_repo"]);
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("del"), None).await.status, StatusCode::NO_CONTENT);
        // `repo_deleter` checks the scope and the user's administration,
        // not `oauth_allows_access?`, so `delete_repo` alone deletes.
        classic(&w, "delonly", OCTO, &["delete_repo"]);
        let r = call(&w, "DELETE", "/repositories/12", Some("delonly"), None).await;
        assert_eq!(r.status, StatusCode::NO_CONTENT, "repo_deleter needs only the scope (roles.rb:982)");
    }

    #[tokio::test]
    async fn public_repo_scope_cannot_create_private_repositories() {
        let w = world();
        classic(&w, "pub", OCTO, &["public_repo"]);
        let r = call(&w, "POST", "/user/repos", Some("pub"), Some(r#"{"name":"open"}"#)).await;
        assert_eq!(r.status, StatusCode::CREATED);
        let r = call(&w, "POST", "/user/repos", Some("pub"), Some(r#"{"name":"closed","private":true}"#)).await;
        assert_eq!(
            r.body,
            json!({
                "message": "You'll need a different OAuth scope to create a private repository. Please see the documentation for full details.",
                "documentation_url": format!("{DOCS}/rest/reference/repos#create-a-repository-for-the-authenticated-user"),
                "status": "403"
            })
        );
        // Neither may it touch the owner's private repository.
        assert_eq!(call(&w, "PATCH", "/repositories/11", Some("pub"), PATCH).await.status, StatusCode::NOT_FOUND);
        // `repo` creates private repositories.
        classic(&w, "repo", OCTO, &["repo"]);
        let r = call(&w, "POST", "/user/repos", Some("repo"), Some(r#"{"name":"closed","private":true}"#)).await;
        assert_eq!(r.status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn fine_grained_pat_limited_to_another_repository() {
        let w = world();
        let admin = [("administration", PermissionLevel::Write), ("contents", PermissionLevel::Write)];
        fine_grained(&w, "fg", OCTO, &[12], &admin);
        // Repository 11 is private and outside the grant: masked.
        assert_eq!(call(&w, "GET", "/repositories/11", Some("fg"), None).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "PATCH", "/repositories/11", Some("fg"), PATCH).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("fg"), None).await.body, err(404, "Not Found"));
        // Repository 10 is public: the token can see it but holds no grant on it.
        assert_eq!(call(&w, "GET", "/repositories/10", Some("fg"), None).await.status, StatusCode::OK);
        assert_eq!(call(&w, "PATCH", "/repositories/10", Some("fg"), PATCH).await.body, err(403, PAT_MSG));
        assert_eq!(call(&w, "DELETE", "/repositories/10", Some("fg"), None).await.body, err(403, PAT_MSG));
        // The granted repository works.
        assert_eq!(call(&w, "PATCH", "/repositories/12", Some("fg"), PATCH).await.status, StatusCode::OK);

        // Covered but without `administration: write`: 403, not 404.
        fine_grained(&w, "fgread", OCTO, &[11], &[("contents", PermissionLevel::Write)]);
        assert_eq!(call(&w, "GET", "/repositories/11", Some("fgread"), None).await.status, StatusCode::OK);
        assert_eq!(call(&w, "PATCH", "/repositories/11", Some("fgread"), PATCH).await.body, err(403, PAT_MSG));
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("fgread"), None).await.body, err(403, PAT_MSG));
        let r = call(&w, "POST", "/user/repos", Some("fgread"), Some(r#"{"name":"new"}"#)).await;
        assert_eq!(r.body, err(403, PAT_MSG));
        let r = call(&w, "POST", "/user/repos", Some("fg"), Some(r#"{"name":"new"}"#)).await;
        assert_eq!(r.status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn installation_without_administration() {
        let w = world();
        installation(&w, "inst", &[21], &[("contents", Level::Write)]);
        // Covered repository: readable, not administrable.
        assert_eq!(call(&w, "GET", "/repositories/21", Some("inst"), None).await.status, StatusCode::OK);
        assert_eq!(call(&w, "PATCH", "/repositories/21", Some("inst"), PATCH).await.body, err(403, APP_MSG));
        assert_eq!(call(&w, "DELETE", "/repositories/21", Some("inst"), None).await.body, err(403, APP_MSG));
        // Another owner's private repository is invisible.
        assert_eq!(call(&w, "GET", "/repositories/11", Some("inst"), None).await.body, err(404, "Not Found"));
        assert_eq!(call(&w, "DELETE", "/repositories/11", Some("inst"), None).await.body, err(404, "Not Found"));
        // Creating in the target organization needs `administration: write`.
        let r = call(&w, "POST", "/organizations/100/repos", Some("inst"), Some(r#"{"name":"bot"}"#)).await;
        assert_eq!(r.body, err(403, APP_MSG));
        // With administration it may edit, then create.
        installation(&w, "admin", &[21], &[("administration", Level::Write)]);
        assert_eq!(call(&w, "PATCH", "/repositories/21", Some("admin"), PATCH).await.status, StatusCode::OK);
        let r = call(&w, "POST", "/organizations/100/repos", Some("admin"), Some(r#"{"name":"bot"}"#)).await;
        assert_eq!(r.status, StatusCode::CREATED);
    }
}

#[tokio::test]
async fn creation_fails_when_the_git_directory_cannot_be_made() {
    let w = world();
    // The next id the in-memory store hands out (after 21).
    let next = RepoId::new(22).unwrap();
    w.b.git.fail_init.lock().unwrap().insert(next);
    let r = call(&w, "POST", "/user/repos", Some("octo"), Some(r#"{"name":"broken"}"#)).await;
    assert_eq!(r.status.as_u16(), 500, "{}", r.raw);
    assert_eq!(r.body["message"], gitvault_repos::service::CREATE_FAILURE_MESSAGE);
    // No active row is left behind.
    let octo = Account::user(OCTO, "octo");
    let row = sync(service::find_by_nwo(&*w.b.repos, &octo, "broken")).unwrap();
    assert!(row.as_ref().is_none_or(|r| !r.active), "{row:?}");
    assert!(!w.b.repos.get_sync(22).active);
}

fn sync<F: Future>(f: F) -> F::Output {
    futures_lite_block_on(f)
}
