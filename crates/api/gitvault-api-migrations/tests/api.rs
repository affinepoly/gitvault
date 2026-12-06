use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_migrations::memory::MemMigrations;
use gitvault_api_migrations::{routes, MigrationSettings, FORBIDDEN_MESSAGE};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_migrations::migration::{FileState, MigrationFile};
use gitvault_migrations::ports::MigrationStore;
use gitvault_migrations::{MigrationState, Owner, OwnerKind};
use gitvault_repos::model::{AccountKind, NetworkId, Repository, Visibility};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemMigrations<Api>;

const ORG: u64 = 1;
const MONA: u64 = 10;
const HUBOT: u64 = 11;

#[derive(Debug)]
struct NoScopes;
impl CredentialGrant for NoScopes {
    fn kind(&self) -> CredentialKind {
        CredentialKind::App
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

fn repo(id: u64, owner_id: u64, owner: &str, name: &str, vis: Visibility) -> Repository {
    Repository {
        id: RepoId::new(id).unwrap(),
        owner_id,
        owner_login: owner.into(),
        owner_kind: if owner_id == ORG { AccountKind::Organization } else { AccountKind::User },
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
        created_at: 0,
        updated_at: 0,
        pushed_at: None,
    }
}

fn setup_with(settings: MigrationSettings) -> (Arc<B>, Router) {
    let authn = MemTokens::default();
    authn.insert("mona", MONA);
    authn.insert("hubot", HUBOT);
    authn.insert_principal(
        "app",
        Principal::Installation { installation_id: 1, bot_id: 99, grant: Grant(Arc::new(NoScopes)) },
    );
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
    let mut b = MemMigrations::new(api);
    b.settings = settings;
    b.add_account(Owner { id: ORG, login: "acme".into(), kind: OwnerKind::Organization, trade_restricted: false });
    b.add_account(Owner { id: MONA, login: "mona".into(), kind: OwnerKind::User, trade_restricted: false });
    b.add_account(Owner { id: HUBOT, login: "hubot".into(), kind: OwnerKind::User, trade_restricted: false });
    b.org_admins.lock().unwrap().push((MONA, ORG));
    b.repos.insert(repo(5, ORG, "acme", "widgets", Visibility::Public));
    b.repos.insert(repo(6, ORG, "acme", "secret", Visibility::Private));
    b.repos.insert(repo(7, MONA, "mona", "dotfiles", Visibility::Public));
    let b = Arc::new(b);
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

fn setup() -> (Arc<B>, Router) {
    setup_with(MigrationSettings::default())
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map(|b| Body::from(b.to_owned())).unwrap_or_else(Body::empty)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

fn v(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn keys(s: &str) -> Vec<String> {
    // Top-level keys in document order.
    let mut out = Vec::new();
    let mut depth = 0;
    let mut in_str = false;
    let mut esc = false;
    let mut start = None;
    let bytes = s.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
                if depth == 1 {
                    let st = start.take().unwrap();
                    let rest = &s[i + 1..];
                    if rest.trim_start().starts_with(':') {
                        out.push(s[st + 1..i].to_owned());
                    }
                }
            }
            continue;
        }
        match c {
            b'"' => {
                in_str = true;
                start = Some(i);
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            _ => {}
        }
    }
    out
}

#[tokio::test]
async fn requires_authentication_and_access() {
    let (_, app) = setup();
    let (s, _, body) = call(&app, "GET", "/organizations/1/migrations", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v(&body)["message"], "Requires authentication");

    let (s, _, body) = call(&app, "GET", "/organizations/1/migrations", Some("hubot"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(body, format!(r#"{{"message":"{FORBIDDEN_MESSAGE}","documentation_url":"https://docs.test/rest","status":"403"}}"#));

    let (s, _, _) = call(&app, "GET", "/organizations/404/migrations", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "GET", "/user/migrations", Some("app"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn start_org_migration() {
    let (b, app) = setup();
    let (s, _, body) = call(
        &app,
        "POST",
        "/organizations/1/migrations",
        Some("mona"),
        Some(r#"{"repositories":["widgets","acme/secret"],"lock_repositories":true}"#),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    assert_eq!(
        keys(&body),
        [
            "id", "node_id", "owner", "guid", "state", "lock_repositories", "exclude_metadata", "exclude_git_data",
            "exclude_attachments", "exclude_releases", "exclude_owner_projects", "org_metadata_only", "repositories",
            "url", "created_at", "updated_at"
        ]
    );
    let j = v(&body);
    assert_eq!(j["id"], 1);
    assert!(j["node_id"].as_str().unwrap().starts_with("LM_"));
    assert_eq!(j["state"], "pending");
    assert_eq!(j["lock_repositories"], true);
    assert_eq!(j["owner"]["login"], "acme");
    assert_eq!(j["repositories"][1]["full_name"], "acme/secret");
    assert_eq!(j["url"], "https://api.test/orgs/acme/migrations/1");
    assert_eq!(j["created_at"], "2023-11-14T22:13:20Z");
    assert_eq!(*b.jobs.exports.lock().unwrap(), vec![1]);

    // `exclude: ["repositories"]` empties the array.
    let (_, _, body) =
        call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"],"exclude":["repositories"]}"#))
            .await;
    assert_eq!(v(&body)["repositories"], json!([]));
}

#[tokio::test]
async fn start_validation() {
    let (_, app) = setup();
    let (s, _, body) =
        call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["nope","mona/dotfiles"]}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"message":"Validation Failed","errors":[{"resource":"Migration","field":"repositories","index":0,"code":"invalid_value"},{"resource":"Migration","field":"repositories","index":1,"code":"invalid_value"},{"resource":"Migration","field":"repositories","code":"missing_field"}],"documentation_url":"https://docs.test/rest","status":"422"}"#
    );

    let (s, _, body) =
        call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"],"org_metadata_only":true}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v(&body)["errors"], json!([{"resource": "Migration", "field": "repositories", "code": "invalid_value"}]));

    let (s, _, body) = call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some("{nope")).await;
    assert_eq!((s, v(&body)["message"].clone()), (StatusCode::BAD_REQUEST, json!("Problems parsing JSON")));

    let (s, _, body) = call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some("{}")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v(&body)["message"], "Invalid request.\n\n\"repositories\" wasn't supplied.");
}

#[tokio::test]
async fn enterprise_needs_blob_storage() {
    let (_, app) = setup_with(MigrationSettings { enterprise: true, ..Default::default() });
    let (s, _, body) = call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"]}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v(&body)["errors"][0],
        json!({"resource": "Migration", "code": "unprocessable", "message": "Before you can start a migration, you must configure blob storage settings in your management console."})
    );
}

#[tokio::test]
async fn user_migrations() {
    let (_, app) = setup();
    let (s, _, body) = call(&app, "POST", "/user/migrations", Some("mona"), Some(r#"{"repositories":["dotfiles"]}"#)).await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    assert_eq!(v(&body)["url"], "https://api.test/user/migrations/1");
    // The user schema has no `org_metadata_only`.
    let (s, _, body) =
        call(&app, "POST", "/user/migrations", Some("mona"), Some(r#"{"repositories":[],"org_metadata_only":true}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v(&body)["message"], "Invalid request.\n\n\"org_metadata_only\" is not a permitted key.");
    // Another user's repository is invalid.
    let (s, _, _) = call(&app, "POST", "/user/migrations", Some("hubot"), Some(r#"{"repositories":["mona/dotfiles"]}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, _, body) = call(&app, "GET", "/user/migrations", Some("mona"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v(&body).as_array().unwrap().len(), 1);
    let (s, _, _) = call(&app, "GET", "/user/migrations/1", Some("hubot"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, body) = call(&app, "GET", "/user/migrations/1/repositories", Some("mona"), None).await;
    assert_eq!((s, v(&body)[0]["name"].clone()), (StatusCode::OK, json!("dotfiles")));
}

#[tokio::test]
async fn list_and_get() {
    let (b, app) = setup();
    for _ in 0..3 {
        call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"]}"#)).await;
        b.clock.fetch_add(10, std::sync::atomic::Ordering::SeqCst);
    }
    let (s, h, body) = call(&app, "GET", "/organizations/1/migrations?per_page=2&exclude[]=repositories", Some("mona"), None).await;
    assert_eq!(s, StatusCode::OK);
    let j = v(&body);
    assert_eq!(j.as_array().unwrap().iter().map(|m| m["id"].as_u64().unwrap()).collect::<Vec<_>>(), [3, 2]);
    assert_eq!(j[0]["repositories"], json!([]));
    let link = h.get("link").unwrap().to_str().unwrap();
    assert!(link.contains("page=2") && link.contains("rel=\"next\""), "{link}");

    let (s, _, body) = call(&app, "GET", "/organizations/1/migrations/2", Some("mona"), None).await;
    assert_eq!((s, v(&body)["id"].clone()), (StatusCode::OK, json!(2)));
    assert!(v(&body).get("archive_url").is_none());
    let (s, _, _) = call(&app, "GET", "/organizations/1/migrations/99", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "GET", "/organizations/1/migrations/abc", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, body) = call(&app, "GET", "/organizations/1/migrations/2/repositories", Some("mona"), None).await;
    assert_eq!((s, v(&body)[0]["full_name"].clone()), (StatusCode::OK, json!("acme/widgets")));
}

async fn exported(b: &B, app: &Router) -> u64 {
    call(app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"]}"#)).await;
    let mut m = b.store.get(ORG, 1).await.unwrap().unwrap();
    m.state = MigrationState::Exported;
    m.file = Some(MigrationFile {
        id: 1,
        guid: "file-1".into(),
        name: "a.tar.gz".into(),
        content_type: "application/x-gzip".into(),
        size: 3,
        state: FileState::Uploaded,
        uploader_id: MONA,
    });
    b.store.put(m);
    1
}

#[tokio::test]
async fn archive_download_and_delete() {
    let (b, app) = setup();
    let (s, _, _) = call(&app, "GET", "/organizations/1/migrations/1/archive", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    exported(&b, &app).await;

    let (_, _, body) = call(&app, "GET", "/organizations/1/migrations/1", Some("mona"), None).await;
    let k = keys(&body);
    assert_eq!(&k[k.len() - 4..], ["url", "archive_url", "created_at", "updated_at"]);
    assert_eq!(v(&body)["archive_url"], "https://api.test/orgs/acme/migrations/1/archive");
    assert_eq!(v(&body)["state"], "exported");

    let (s, h, body) = call(&app, "GET", "/organizations/1/migrations/1/archive", Some("mona"), None).await;
    assert_eq!(s, StatusCode::FOUND);
    assert_eq!(h.get("location").unwrap(), "https://storage.test/file-1?actor=10");
    assert!(body.is_empty());
    assert_eq!(b.archives.downloads(), ["file-1"]);

    let (s, _, _) = call(&app, "DELETE", "/organizations/1/migrations/1/archive", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(*b.jobs.destroys.lock().unwrap(), vec![1]);
}

#[tokio::test]
async fn archive_upload_state() {
    let (b, app) = setup();
    exported(&b, &app).await;
    let mut m = b.store.get(ORG, 1).await.unwrap().unwrap();
    m.state = MigrationState::Exporting;
    b.store.put(m.clone());
    let (s, _, body) = call(&app, "PATCH", "/organizations/1/migrations/1/archive", Some("mona"), Some(r#"{"state":"uploaded"}"#)).await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    assert_eq!(v(&body)["state"], "export_archive_uploaded");

    let (s, _, body) = call(&app, "PATCH", "/organizations/1/migrations/1/archive", Some("mona"), Some(r#"{"state":"other"}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body,
        r#"{"message":"Validation Failed","errors":[],"documentation_url":"Currently, only migration file state can be changed.","status":"422"}"#
    );

    m.state = MigrationState::Failed;
    b.store.put(m);
    let (s, _, body) = call(&app, "PATCH", "/organizations/1/migrations/1/archive", Some("mona"), Some(r#"{"state":"uploaded"}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v(&body)["errors"], json!(["Archives cannot be uploaded while the migration is in the failed state"]));

    let (s, _, _) = call(&app, "PATCH", "/organizations/1/migrations/1/archive", Some("hubot"), Some(r#"{"state":"uploaded"}"#)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn unlock_repositories() {
    use gitvault_migrations::ports::MigrationRepos;
    let (b, app) = setup();
    call(&app, "POST", "/organizations/1/migrations", Some("mona"), Some(r#"{"repositories":["widgets"]}"#)).await;
    let widgets = RepoId::new(5).unwrap();
    b.repos.lock_for_migration(widgets).await.unwrap();

    let (s, _, body) = call(&app, "DELETE", "/organizations/1/migrations/RM_x/repos/widgets/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v(&body)["message"].as_str().unwrap().starts_with("You cannot unlock a repository locked by a GitVault Enterprise Importer"));
    let (s, _, _) = call(&app, "DELETE", "/organizations/1/migrations/1/repos/secret/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "DELETE", "/organizations/1/migrations/1/repos/widgets/lock", Some("hubot"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _, _) = call(&app, "DELETE", "/organizations/1/migrations/1/repos/widgets/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!b.repos.is_locked(widgets));
    // Unlocking again is still a 204 for organizations.
    let (s, _, _) = call(&app, "DELETE", "/organizations/1/migrations/1/repos/widgets/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // Users: 404 once unlocked.
    call(&app, "POST", "/user/migrations", Some("mona"), Some(r#"{"repositories":["dotfiles"]}"#)).await;
    let dotfiles = RepoId::new(7).unwrap();
    b.repos.lock_for_migration(dotfiles).await.unwrap();
    let (s, _, _) = call(&app, "DELETE", "/user/migrations/2/repos/dotfiles/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "DELETE", "/user/migrations/2/repos/dotfiles/lock", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "DELETE", "/user/migrations/2/repos/dotfiles/lock", Some("mona"), Some(r#"{"x":1}"#)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn source_imports_are_gone() {
    let (_, app) = setup();
    let (s, _, body) = call(&app, "PUT", "/repositories/5/import", Some("mona"), Some("{}")).await;
    assert_eq!((s, v(&body)["message"].clone()), (StatusCode::NOT_FOUND, json!("Not Found")));
    let (_, app) = setup_with(MigrationSettings { porter_available: true, ..Default::default() });
    let (s, _, body) = call(&app, "GET", "/repositories/5/import/authors", Some("mona"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        v(&body)["message"],
        "This endpoint has been deprecated. To import a repository, please use the GitVault Importer tool at https://gitvault.com/new/import."
    );
    let (_, app) = setup_with(MigrationSettings { porter_available: true, porter_maintenance_mode: true, ..Default::default() });
    let (s, _, _) = call(&app, "PATCH", "/repositories/5/import/lfs", None, None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}
