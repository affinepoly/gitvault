use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_packages::memory::MemPackagesBackend;
use gitvault_api_packages::{routes, PackagesSettings};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_packages::access::{CredentialAccess, OwnerRelation, PackageRole};
use gitvault_packages::ecosystem::PackageType;
use gitvault_packages::lifecycle::PackageEvent;
use gitvault_packages::package::{AccessModel, Package, PackageFile, PackageVersion};
use gitvault_packages::ports::{OwnerInfo, PackageStore};
use gitvault_packages::visibility::{OwnerPackageSettings, Visibility};
use gitvault_packages::{OwnerId, PackageId, RepoId, UnixTime, UserId, VersionId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemPackagesBackend<Api>;

const MONA: u64 = 1;
const HUBOT: u64 = 2;
const ADMIN: u64 = 3;
const ORG: u64 = 100;
const DAY: i64 = 86_400;
const T0: i64 = 1_700_000_000;

const PUBLIC_DELETE: &str = "Publicly visible packages with a version with more than 5000 downloads cannot be deleted. Contact GitVault support for further assistance.";
const PUBLIC_VERSION_DELETE: &str = "Publicly visible package versions with more than 5000 downloads cannot be deleted. Contact GitVault support for further assistance.";

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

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

fn pkg(id: u64, owner: u64, t: PackageType, name: &str, repository: Option<u64>, access: AccessModel) -> Package {
    Package {
        id: PackageId(id),
        owner: OwnerId(owner),
        package_type: t,
        name: name.into(),
        original_name: None,
        repository: repository.map(repo),
        access,
        description: None,
        created_at: UnixTime(T0 + id as i64),
        updated_at: UnixTime(T0 + id as i64),
        deleted_at: None,
        migration_in_progress: false,
    }
}

fn ver(id: u64, package: u64, name: &str, downloads: u64, tags: &[&str]) -> PackageVersion {
    PackageVersion {
        id: VersionId(id),
        package: PackageId(package),
        name: name.into(),
        original_name: None,
        sha256: None,
        summary: Some(format!("summary {id}")),
        license: Some("MIT".into()),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        download_count: downloads,
        files: vec![PackageFile { name: "f".into(), size: 100, sha256: format!("{id:064}") }],
        author: Some(UserId(ADMIN)),
        created_at: UnixTime(T0 + id as i64),
        updated_at: UnixTime(T0 + id as i64),
        deleted_at: None,
        deleted_by: None,
        migration_in_progress: false,
    }
}

const GRANULAR_PRIVATE: AccessModel = AccessModel::Granular { visibility: Visibility::Private, inherit_from_repository: false };
const GRANULAR_PUBLIC: AccessModel = AccessModel::Granular { visibility: Visibility::Public, inherit_from_repository: false };

async fn setup_with(settings: PackagesSettings) -> (Arc<B>, Router) {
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
    for (t, id) in [("mona", MONA), ("hubot", HUBOT), ("admin", ADMIN)] {
        api.authn.insert(t, id);
    }
    api.authn.insert_principal("admin-read", Principal::with_grant(ADMIN, Arc::new(Kind(CredentialKind::PersonalAccessToken))));
    api.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: Grant::new(Kind(CredentialKind::App)) },
    );
    for (id, name) in [(10, "web"), (11, "secret")] {
        api.directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo-org".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    api.authz.make_public(repo(10));
    api.authz.grant(MONA, Action::ReadRefs, repo(11));
    for r in [10, 11] {
        for a in [Action::ReadRefs, Action::WriteRef, Action::AdminRepo] {
            api.authz.grant(ADMIN, a, repo(r));
        }
    }

    let b = Arc::new(MemPackagesBackend::new(Arc::new(api), settings, T0 + 1000));
    b.owners.insert(OwnerInfo { id: OwnerId(MONA), login: "mona".into(), settings: OwnerPackageSettings::user(), spammy: false });
    b.owners.insert(OwnerInfo { id: OwnerId(HUBOT), login: "hubot".into(), settings: OwnerPackageSettings::user(), spammy: false });
    b.owners.insert(OwnerInfo {
        id: OwnerId(ORG),
        login: "octo-org".into(),
        settings: OwnerPackageSettings::organization(),
        spammy: false,
    });
    b.owners.relate(OwnerId(ORG), UserId(MONA), OwnerRelation::Member);
    b.owners.relate(OwnerId(ORG), UserId(ADMIN), OwnerRelation::Owner);
    b.credentials.set_token(ADMIN, CredentialAccess::from_scopes(["read:packages"]));
    b.credentials.set_installation(9, CredentialAccess::from_permission(Some(PackageRole::Writer)));
    b.lookups.installation_targets.lock().unwrap().insert(9, OwnerId(ORG));
    b.lookups.users.lock().unwrap().insert(OwnerId(ORG), r#"{"login":"octo-org","id":100,"type":"Organization"}"#.into());
    b.lookups.users.lock().unwrap().insert(OwnerId(MONA), r#"{"login":"mona","id":1,"type":"User"}"#.into());
    for (id, name) in [(10, "web"), (11, "secret")] {
        b.lookups.repositories.lock().unwrap().insert(repo(id), format!(r#"{{"id":{id},"name":"{name}"}}"#));
    }
    b.lookups.licenses.lock().unwrap().insert(repo(10), "apache-2.0".into());

    {
        let s = &b.store;
        s.put_package(pkg(1, ORG, PackageType::Maven, "com.octo.web", Some(10), AccessModel::Repository)).await.unwrap();
        s.put_version(ver(101, 1, "1.0.0", 6000, &[])).await.unwrap();
        s.put_version(ver(102, 1, "1.1.0", 10, &[])).await.unwrap();
        s.put_package(pkg(2, ORG, PackageType::Maven, "com.octo.secret", Some(11), AccessModel::Repository)).await.unwrap();
        s.put_version(ver(201, 2, "2.0.0", 0, &[])).await.unwrap();
        s.put_package(pkg(3, ORG, PackageType::Container, "web/app", Some(10), GRANULAR_PRIVATE)).await.unwrap();
        s.put_version(ver(301, 3, "sha256:aaa", 0, &["latest"])).await.unwrap();
        s.put_version(ver(302, 3, "sha256:bbb", 0, &[])).await.unwrap();
        s.put_package(pkg(4, ORG, PackageType::Npm, "@octo/lib", None, GRANULAR_PUBLIC)).await.unwrap();
        s.put_version(ver(401, 4, "1.0.0", 0, &[])).await.unwrap();
        s.put_version(ver(402, 4, "1.1.0", 0, &["latest"])).await.unwrap();
        s.put_package(pkg(5, MONA, PackageType::Container, "tool", None, GRANULAR_PRIVATE)).await.unwrap();
        s.put_version(ver(501, 5, "sha256:ccc", 0, &["v1"])).await.unwrap();
    }
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

async fn setup() -> (Arc<B>, Router) {
    setup_with(PackagesSettings::hosted("https://gitvault.example.com")).await
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>) -> (u16, Value, Response<Body>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, v, Response::from_parts(parts, Body::from(bytes)))
}

async fn raw_body(res: Response<Body>) -> String {
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

fn msg(v: &Value) -> &str {
    v["message"].as_str().unwrap_or("")
}

const ORG_P: &str = "/organizations/100/packages";

#[tokio::test(flavor = "multi_thread")]
async fn owner_and_authentication_steps() {
    let (_b, app) = setup().await;
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web"), None).await;
    assert_eq!((s, msg(&v)), (401, "Requires authentication"));
    assert_eq!(v["documentation_url"], "https://docs.example.com/rest");
    assert_eq!(v["status"], "401");
    let (s, _, _) = call(&app, "GET", "/organizations/999/packages/maven/x", Some("mona")).await;
    assert_eq!(s, 404);
    // A user id on the organization route is not an organization.
    let (s, _, _) = call(&app, "GET", "/organizations/1/packages/maven/x", Some("mona")).await;
    assert_eq!(s, 404);
    let (s, _, _) = call(&app, "GET", "/user/abc/packages/maven/x", Some("mona")).await;
    assert_eq!(s, 404);
    let (s, _, _) = call(&app, "GET", "/user/packages?package_type=container", None).await;
    assert_eq!(s, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_repository_package_body_and_order() {
    let (_b, app) = setup().await;
    let (s, v, res) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web"), Some("hubot")).await;
    assert_eq!(s, 200);
    assert_eq!(
        v,
        json!({
            "id": 1,
            "name": "com.octo.web",
            "package_type": "maven",
            "owner": {"login": "octo-org", "id": 100, "type": "Organization"},
            "version_count": 2,
            "visibility": "public",
            "url": "https://api.example.com/orgs/octo-org/packages/maven/com.octo.web",
            "created_at": "2023-11-14T22:13:21Z",
            "updated_at": "2023-11-14T22:13:21Z",
            "repository": {"id": 10, "name": "web"},
            "html_url": "https://gitvault.example.com/octo-org/web/packages/1"
        })
    );
    let body = raw_body(res).await;
    let keys = ["\"id\"", "\"name\"", "\"package_type\"", "\"owner\"", "\"version_count\"", "\"visibility\"", "\"url\"", "\"created_at\"", "\"updated_at\"", "\"repository\"", "\"html_url\""];
    let pos: Vec<usize> = keys.iter().map(|k| body.find(k).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn repository_access_and_credentials() {
    let (_b, app) = setup().await;
    let path = format!("{ORG_P}/maven/com.octo.secret");
    let (s, v, _) = call(&app, "GET", &path, Some("hubot")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least read:packages scope to get a package."));
    let (s, v, _) = call(&app, "GET", &path, Some("mona")).await;
    assert_eq!(s, 200);
    assert_eq!(v["visibility"], "private");
    assert_eq!(v["repository"]["name"], "secret");
    // A read:packages token reads but cannot delete.
    let (s, _, _) = call(&app, "GET", &path, Some("admin-read")).await;
    assert_eq!(s, 200);
    let (s, v, _) = call(&app, "DELETE", &path, Some("admin-read")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least delete:packages and read:packages scopes to delete a package."));
    // A reader cannot delete either.
    let (s, _, _) = call(&app, "DELETE", &path, Some("mona")).await;
    assert_eq!(s, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn granular_access_hides_packages() {
    let (_b, app) = setup().await;
    let path = format!("{ORG_P}/container/web%2Fapp");
    for who in ["hubot", "mona"] {
        let (s, v, _) = call(&app, "GET", &path, Some(who)).await;
        assert_eq!((s, msg(&v)), (404, "Package not found."), "{who}");
    }
    let (s, v, _) = call(&app, "GET", &path, Some("admin")).await;
    assert_eq!(s, 200);
    assert_eq!(v["url"], "https://api.example.com/orgs/octo-org/packages/container/web%2Fapp");
    assert_eq!(v["html_url"], "https://gitvault.example.com/orgs/octo-org/packages/container/package/web%2Fapp");
    assert_eq!(v["visibility"], "private");
    assert_eq!(v["version_count"], 2);
    // A credential without read:packages is a 403 before the role check.
    let (_b2, app2) = setup().await;
    _b2.credentials.set_token(ADMIN, CredentialAccess::NONE);
    let (s, v, _) = call(&app2, "GET", &path, Some("admin-read")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least read:packages scope to get a package."));
    // The installation acts on its target's packages.
    let (s, _, _) = call(&app, "GET", &path, Some("inst")).await;
    assert_eq!(s, 200);
    // Public packages are readable by anyone signed in.
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/npm/%40octo%2Flib"), Some("hubot")).await;
    assert_eq!(s, 200);
    assert!(v.get("repository").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn granular_roles_and_inheritance() {
    let (b, app) = setup().await;
    let path = format!("{ORG_P}/container/web%2Fapp");
    b.roles.grant(PackageId(3), UserId(HUBOT), PackageRole::Reader);
    let (s, _, _) = call(&app, "GET", &path, Some("hubot")).await;
    assert_eq!(s, 200);
    let (s, v, _) = call(&app, "DELETE", &path, Some("hubot")).await;
    assert_eq!((s, msg(&v)), (404, "Package not found."));
    // Inheriting from the public repository makes it readable via repository roles.
    let mut p = b.store.package(PackageId(3)).unwrap();
    p.access = AccessModel::Granular { visibility: Visibility::Private, inherit_from_repository: true };
    b.store.put_package(p).await.unwrap();
    let (s, _, _) = call(&app, "GET", &path, Some("mona")).await;
    assert_eq!(s, 200, "public repository read maps to reader");
}

#[tokio::test(flavor = "multi_thread")]
async fn parameter_validation() {
    let (_b, app) = setup().await;
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/debian/x"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The package_type parameter is invalid."));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/nope"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (404, "Package not found."));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/a%20b"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The package parameter is required."));
    let (s, v, _) = call(&app, "GET", ORG_P, Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The package_type parameter is required."));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=maven&visibility=secret"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The visibility parameter is invalid."));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web/versions/abc"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The version_id parameter must be an integer."));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web/versions?state=bogus"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (422, "The state parameter is invalid."));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_repository_packages() {
    let (_b, app) = setup().await;
    let names = |v: &Value| v.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=maven"), Some("hubot")).await;
    assert_eq!(s, 200);
    assert_eq!(names(&v), ["com.octo.web"]);
    let (_, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=maven"), Some("mona")).await;
    assert_eq!(names(&v), ["com.octo.web", "com.octo.secret"]);
    let (_, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=maven&visibility=internal"), Some("mona")).await;
    assert_eq!(names(&v), ["com.octo.secret"]);
    let (_, v, res) = call(&app, "GET", &format!("{ORG_P}?package_type=maven&per_page=1"), Some("mona")).await;
    assert_eq!(names(&v), ["com.octo.web"]);
    assert_eq!(
        res.headers()["link"],
        "<https://api.example.com/organizations/100/packages?package_type=maven&per_page=1&page=2>; rel=\"next\", <https://api.example.com/organizations/100/packages?package_type=maven&per_page=1&page=2>; rel=\"last\""
    );
    let (_b2, app2) = setup().await;
    _b2.credentials.set_token(ADMIN, CredentialAccess::from_scopes(["delete:packages"]));
    let (s, v, _) = call(&app2, "GET", &format!("{ORG_P}?package_type=maven"), Some("admin-read")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least read:packages scope to list packages."));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_registry_packages_and_links() {
    let (b, app) = setup().await;
    let mut extra = pkg(6, ORG, PackageType::Container, "other", None, GRANULAR_PRIVATE);
    extra.created_at = UnixTime(T0 + 50);
    b.store.put_package(extra).await.unwrap();
    let (s, v, res) = call(&app, "GET", &format!("{ORG_P}?package_type=container&per_page=1"), Some("admin")).await;
    assert_eq!(s, 200);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["name"], "web/app");
    // No versions: `version_count` is omitted.
    let (_, all, _) = call(&app, "GET", &format!("{ORG_P}?package_type=container"), Some("admin")).await;
    assert!(all[1].get("version_count").is_none());
    assert_eq!(
        res.headers()["link"],
        "<https://api.example.com/organizations/100/packages?package_type=container&per_page=1&page=2>; rel=\"next\", <https://api.example.com/organizations/100/packages?package_type=container&per_page=1&page=2>; rel=\"last\""
    );
    // Without per_page there is no Link header.
    let (_, _, res) = call(&app, "GET", &format!("{ORG_P}?package_type=container"), Some("admin")).await;
    assert!(res.headers().get("link").is_none());
    // Readers only see what they can read.
    let (_, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=container"), Some("mona")).await;
    assert_eq!(v, json!([]));
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}?package_type=container&per_page=100&page=101"), Some("admin")).await;
    assert_eq!(
        (s, msg(&v)),
        (400, "The per_page and page parameters are invalid. The value of per_page multipled by page cannot be greater than 10000.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_and_restore_repository_package() {
    let (b, app) = setup().await;
    let (s, v, _) = call(&app, "DELETE", &format!("{ORG_P}/maven/com.octo.web"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (400, PUBLIC_DELETE));

    let path = format!("{ORG_P}/maven/com.octo.secret");
    let (s, v, _) = call(&app, "DELETE", &path, Some("admin")).await;
    assert_eq!(s, 204, "{v}");
    let (s, _, _) = call(&app, "GET", &path, Some("admin")).await;
    assert_eq!(s, 404);
    let deleted = b.store.package(PackageId(2)).unwrap();
    // The refused delete above drew token 1.
    assert_eq!(deleted.name, "deleted_00000000-0000-4000-8000-000000000002");
    assert_eq!(deleted.original_name.as_deref(), Some("com.octo.secret"));
    assert!(b.store.version(VersionId(201)).unwrap().is_deleted());
    let (s, _, _) = call(&app, "DELETE", &path, Some("admin")).await;
    assert_eq!(s, 404);

    let (s, v, _) = call(&app, "POST", &format!("{path}/restore"), Some("mona")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least write:packages and read:packages scopes to restore a package."));
    let (s, _, _) = call(&app, "POST", &format!("{path}/restore"), Some("admin")).await;
    assert_eq!(s, 204);
    let (s, v, _) = call(&app, "GET", &path, Some("admin")).await;
    assert_eq!((s, v["version_count"].clone()), (200, json!(1)));
    let (s, v, _) = call(&app, "POST", &format!("{path}/restore"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (409, "An active package already exists with given name."));

    let events = b.store.outbox();
    assert!(matches!(events[0], PackageEvent::VersionDeleted { bulk: true, .. }));
    assert!(matches!(events[1], PackageEvent::PackageDeleted { version_count: 1, .. }));
    assert!(matches!(events.last(), Some(PackageEvent::PackageRestored { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_window_and_tokens() {
    let (b, app) = setup().await;
    let path = format!("{ORG_P}/maven/com.octo.secret");
    assert_eq!(call(&app, "DELETE", &path, Some("admin")).await.0, 204);
    // Re-publish and delete again: two deleted packages share the name.
    b.store.put_package(pkg(7, ORG, PackageType::Maven, "com.octo.secret", Some(11), AccessModel::Repository)).await.unwrap();
    b.store.put_version(ver(701, 7, "3.0.0", 0, &[])).await.unwrap();
    assert_eq!(call(&app, "DELETE", &path, Some("admin")).await.0, 204);
    let (s, v, _) = call(&app, "POST", &format!("{path}/restore"), Some("admin")).await;
    assert_eq!(
        (s, msg(&v)),
        (409, "Multiple deleted packages match given name, specify a package by providing a restore token")
    );
    let (s, _, _) = call(&app, "POST", &format!("{path}/restore?token=00000000-0000-4000-8000-000000000002"), Some("admin")).await;
    assert_eq!(s, 204);
    assert!(!b.store.package(PackageId(7)).unwrap().is_deleted());
    assert!(b.store.package(PackageId(2)).unwrap().is_deleted());

    // Past 30 days the repository-backed restore fails as legacy does (unrescued error).
    let (b, app) = setup().await;
    assert_eq!(call(&app, "DELETE", &path, Some("admin")).await.0, 204);
    b.set_now(T0 + 1000 + 31 * DAY);
    let (s, _, _) = call(&app, "POST", &format!("{path}/restore"), Some("admin")).await;
    assert_eq!(s, 500);

    // The granular registry no longer finds it.
    let (b, app) = setup().await;
    let cpath = format!("{ORG_P}/container/web%2Fapp");
    assert_eq!(call(&app, "DELETE", &cpath, Some("admin")).await.0, 204);
    b.set_now(T0 + 1000 + 31 * DAY);
    let (s, v, _) = call(&app, "POST", &format!("{cpath}/restore"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (404, "Package not found."));
    b.set_now(T0 + 1000 + 29 * DAY);
    let (s, _, _) = call(&app, "POST", &format!("{cpath}/restore"), Some("admin")).await;
    assert_eq!(s, 204);
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_list_and_get() {
    let (_b, app) = setup().await;
    let base = format!("{ORG_P}/maven/com.octo.web/versions");
    let (s, v, _) = call(&app, "GET", &base, Some("hubot")).await;
    assert_eq!(s, 200);
    let ids: Vec<u64> = v.as_array().unwrap().iter().map(|x| x["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [102, 101]);
    assert_eq!(
        v[0],
        json!({
            "id": 102,
            "name": "1.1.0",
            "url": "https://api.example.com/orgs/octo-org/packages/maven/com.octo.web/versions/102",
            "package_html_url": "https://gitvault.example.com/octo-org/web/packages/1",
            "license": "apache-2.0",
            "created_at": "2023-11-14T22:15:02Z",
            "updated_at": "2023-11-14T22:15:02Z",
            "description": "summary 102",
            "html_url": "https://gitvault.example.com/octo-org/web/packages/1?version=1.1.0",
            "metadata": {"package_type": "maven"}
        })
    );
    let (s, v, _) = call(&app, "GET", &format!("{base}?state=deleted"), Some("hubot")).await;
    assert_eq!(
        (s, msg(&v)),
        (403, "You need at least delete:packages and read:packages scopes to get a package's deleted versions.")
    );
    let (s, v, _) = call(&app, "GET", &format!("{base}/999"), Some("hubot")).await;
    assert_eq!((s, msg(&v)), (404, "Package version not found."));
    let (s, v, _) = call(&app, "GET", &format!("{base}/101"), Some("hubot")).await;
    assert_eq!((s, v["name"].clone()), (200, json!("1.0.0")));

    let (s, v, res) = call(&app, "GET", &format!("{ORG_P}/container/web%2Fapp/versions"), Some("admin")).await;
    assert_eq!(s, 200);
    assert_eq!(v[0]["metadata"], json!({"package_type": "container", "container": {"tags": []}}));
    assert_eq!(v[1]["metadata"]["container"]["tags"], json!(["latest"]));
    assert_eq!(v[1]["html_url"], "https://gitvault.example.com/orgs/octo-org/packages/container/web%2Fapp/301");
    assert_eq!(v[1]["license"], "MIT");
    // The registry path always paginates its versions.
    assert!(res.headers().get("link").is_none(), "single page");
}

#[tokio::test(flavor = "multi_thread")]
async fn version_delete_and_restore_rules() {
    let (b, app) = setup().await;
    let (s, v, _) = call(&app, "DELETE", &format!("{ORG_P}/maven/com.octo.secret/versions/201"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (400, "You cannot delete the last version of a package. You must delete the package instead."));
    let web = format!("{ORG_P}/maven/com.octo.web/versions");
    let (s, v, _) = call(&app, "DELETE", &format!("{web}/101"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (400, PUBLIC_VERSION_DELETE));
    let (s, v, _) = call(&app, "DELETE", &format!("{web}/102"), Some("hubot")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least delete:packages and read:packages scopes to delete a package version."));
    let (s, _, _) = call(&app, "DELETE", &format!("{web}/102"), Some("admin")).await;
    assert_eq!(s, 204);
    let (s, _, _) = call(&app, "GET", &format!("{web}/102"), Some("admin")).await;
    assert_eq!(s, 404);
    let (s, v, _) = call(&app, "GET", &format!("{web}?state=deleted"), Some("admin")).await;
    assert_eq!(s, 200);
    assert_eq!(v[0]["name"], "1.1.0");
    assert!(v[0].get("deleted_at").is_some());
    assert!(v[0].get("html_url").is_none());
    let (s, v, _) = call(&app, "POST", &format!("{web}/102/restore"), Some("hubot")).await;
    assert_eq!((s, msg(&v)), (403, "You need at least write:packages and read:packages scopes to restore a package version."));
    let (s, _, _) = call(&app, "POST", &format!("{web}/102/restore"), Some("admin")).await;
    assert_eq!(s, 204);
    assert_eq!(b.store.version(VersionId(102)).unwrap().name, "1.1.0");

    // Containers keep their last tagged version.
    let (s, v, _) = call(&app, "DELETE", &format!("{ORG_P}/container/web%2Fapp/versions/301"), Some("admin")).await;
    assert_eq!(
        (s, msg(&v)),
        (400, "You cannot delete the last tagged version of a package. You must delete the package instead.")
    );
    assert_eq!(call(&app, "DELETE", &format!("{ORG_P}/container/web%2Fapp/versions/302"), Some("admin")).await.0, 204);

    // npm: deleting down to one version deletes the package.
    let npm = format!("{ORG_P}/npm/%40octo%2Flib");
    assert_eq!(call(&app, "DELETE", &format!("{npm}/versions/402"), Some("admin")).await.0, 204);
    assert_eq!(b.store.version(VersionId(401)).unwrap().tags, vec!["latest".to_string()]);
    assert_eq!(call(&app, "DELETE", &format!("{npm}/versions/401"), Some("admin")).await.0, 204);
    let (s, _, _) = call(&app, "GET", &npm, Some("admin")).await;
    assert_eq!(s, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn authenticated_user_scope_and_guards() {
    let (b, app) = setup().await;
    let (s, v, _) = call(&app, "GET", "/user/packages/container/tool", Some("mona")).await;
    assert_eq!(s, 200);
    assert_eq!(v["url"], "https://api.example.com/users/mona/packages/container/tool");
    let (s, _, _) = call(&app, "GET", "/user/1/packages/container/tool", Some("hubot")).await;
    assert_eq!(s, 404);
    let (s, v, _) = call(&app, "GET", "/user/packages?package_type=container", Some("mona")).await;
    assert_eq!((s, v.as_array().unwrap().len()), (200, 1));
    // A bot acts on its installation's target.
    let (s, v, _) = call(&app, "GET", "/user/packages?package_type=container", Some("inst")).await;
    assert_eq!(s, 200);
    assert_eq!(v[0]["name"], "web/app");

    // Spammy namespaces are hidden from everyone but their admins.
    let mut org = b.owners.owners.lock().unwrap().get(&OwnerId(ORG)).cloned().unwrap();
    org.spammy = true;
    b.owners.insert(org);
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web"), Some("hubot")).await;
    assert_eq!((s, msg(&v)), (404, "Not Found"));
    let (s, _, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web"), Some("admin")).await;
    assert_eq!(s, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn registry_disabled() {
    let mut settings = PackagesSettings::hosted("https://gitvault.example.com");
    settings.registry_enabled = false;
    let (_b, app) = setup_with(settings).await;
    let (s, v, _) = call(&app, "GET", &format!("{ORG_P}/maven/com.octo.web"), Some("mona")).await;
    assert_eq!(
        (s, msg(&v)),
        (404, "GitVault Packages has not been enabled. Contact your Enterprise Administrator to enable GitVault Packages.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn migration_lock_and_storage_failure() {
    let (b, app) = setup().await;
    let mut p = b.store.package(PackageId(2)).unwrap();
    p.migration_in_progress = true;
    b.store.put_package(p).await.unwrap();
    let (s, v, _) = call(&app, "DELETE", &format!("{ORG_P}/maven/com.octo.secret"), Some("admin")).await;
    assert_eq!((s, msg(&v)), (403, "This package cannot be deleted due to an ongoing migration. Please try again later"));

    b.store.fail_next(gitvault_core::error::StorageError::Unavailable);
    let (s, _, _) = call(&app, "DELETE", &format!("{ORG_P}/maven/com.octo.web/versions/102"), Some("admin")).await;
    assert_eq!(s, 503);
    assert!(!b.store.version(VersionId(102)).unwrap().is_deleted());
}
