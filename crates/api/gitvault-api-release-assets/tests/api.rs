//! Release asset endpoints end to end over in-memory stores. Expected
//! bodies come from `repository_releases.rb`, `policies.rb`,
//! `release_asset.rb` and `release_asset_hash`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::releases::{Release, ReleaseStore};
use gitvault_api::{ApiConfig, Deps};
use gitvault_api_release_assets::memory::MemReleaseAssets;
use gitvault_blobs::{LocalFsBlobStore, MemBlobStore, Namespace};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_release_assets::AssetStore;

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks, MemRulesets>;
type B<S = MemBlobStore> = MemReleaseAssets<Api, S>;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const NOW: i64 = 1_800_000_000;
const HELLO_SHA: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn repo_id() -> RepoId {
    RepoId::new(REPO).unwrap()
}

/// Tokens: `writer` (user 1, write), `reader` (user 2, read).
fn api(archived: bool) -> Api {
    let directory = MemDirectory::default();
    directory.insert(RepoInfo {
        id: repo_id(),
        owner_login: "octo".into(),
        name: "hello".into(),
        default_branch: "main".into(),
        archived,
        locked: false,
        merge_queue_enabled: false,
    });
    let grants = MemGrants::default();
    grants.grant(1, Action::WriteRef, repo_id());
    grants.grant(2, Action::ReadRefs, repo_id());
    let tokens = MemTokens::default();
    tokens.insert("writer", 1);
    tokens.insert("reader", 2);
    Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: grants,
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: MemRulesets::default(),
        config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
    }
}

async fn release(b: &B<impl gitvault_blobs::BlobStore>, tag: &str, draft: bool) -> u64 {
    b.releases
        .insert(Release {
            id: 0,
            repo: repo_id(),
            tag_name: tag.into(),
            pending_tag: None,
            target_commitish: None,
            name: None,
            body: None,
            draft,
            prerelease: false,
            author_id: 1,
            created_at: 1,
            updated_at: 1,
            published_at: None,
        })
        .await
        .unwrap()
        .id
}

struct World<S: gitvault_blobs::BlobStore = MemBlobStore> {
    b: Arc<B<S>>,
    app: axum::Router,
    rel: u64,
    draft: u64,
}

async fn world_with<S: gitvault_blobs::BlobStore>(blobs: S, archived: bool) -> World<S> {
    let b = Arc::new(MemReleaseAssets::new(api(archived), blobs, NOW));
    let rel = release(&b, "v1.0", false).await;
    let draft = release(&b, "untagged-abc", true).await;
    let app = gitvault_api_release_assets::routes::<B<S>>().with_state(b.clone());
    World { b, app, rel, draft }
}

async fn world() -> World {
    world_with(MemBlobStore::default(), false).await
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

async fn send<S: gitvault_blobs::BlobStore>(w: &World<S>, req: Request<Body>) -> Res {
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Res { status, headers, body }
}

fn req(method: &str, uri: &str, token: Option<&str>) -> axum::http::request::Builder {
    let mut r = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        r = r.header("authorization", format!("token {t}"));
    }
    r
}

async fn upload<S: gitvault_blobs::BlobStore>(w: &World<S>, token: &str, rel: u64, query: &str, ctype: &str, data: &'static [u8]) -> Res {
    let r = req("POST", &format!("/repositories/{REPO}/releases/{rel}/assets?{query}"), Some(token))
        .header("content-type", ctype)
        .header("content-length", data.len().to_string())
        .body(Body::from(data))
        .unwrap();
    send(w, r).await
}

#[allow(clippy::too_many_arguments)]
fn asset_json(id: u64, name: &str, label: Value, ctype: &str, state: &str, size: u64, digest: Value, downloads: u64, tag: &str) -> Value {
    json!({
        "url": format!("{API}/repos/octo/hello/releases/assets/{id}"),
        "id": id,
        "node_id": gitvault_api::shared::node_id::repo_scoped_node_id("RA", repo_id(), id),
        "name": name,
        "label": label,
        "uploader": null,
        "content_type": ctype,
        "state": state,
        "size": size,
        "digest": digest,
        "download_count": downloads,
        "created_at": "2027-01-15T08:00:00Z",
        "updated_at": "2027-01-15T08:00:00Z",
        "browser_download_url": format!("https://gitvault.test/octo/hello/releases/download/{tag}/{name}"),
    })
}

fn validation(errors: Value, doc: &str) -> Value {
    json!({"message": "Validation Failed", "errors": errors, "documentation_url": format!("{DOCS}{doc}"), "status": "422"})
}

fn error(message: &str) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}/rest"), "status": "404"})
}

#[tokio::test]
async fn upload_creates_an_uploaded_asset_with_digest() {
    let w = world().await;
    let res = upload(&w, "writer", w.rel, "name=My%20File%20(1).zip&label=Linux", "application/zip", b"hello").await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(
        res.json(),
        asset_json(1, "My.File.1.zip", json!("Linux"), "application/zip", "uploaded", 5, json!(format!("sha256:{HELLO_SHA}")), 0, "v1.0")
    );
    assert_eq!(res.headers["last-modified"], "Fri, 15 Jan 2027 08:00:00 GMT");
    assert!(w.b.blobs.contains(Namespace::ReleaseAssets, HELLO_SHA));
}

#[tokio::test]
async fn upload_validations_and_duplicates() {
    let w = world().await;
    assert_eq!(upload(&w, "writer", w.rel, "name=a.zip", "", b"hello").await.status, StatusCode::CREATED);
    // Same name as an uploaded asset (`name_is_unique`).
    let res = upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"other").await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json(), validation(json!([{"resource": "ReleaseAsset", "code": "already_exists", "field": "name"}]), "/rest"));
    // Sanitized names collide too.
    let res = upload(&w, "writer", w.rel, "name=a%20.zip", "application/zip", b"other").await;
    assert_eq!(res.json()["errors"][0]["code"], "already_exists");

    let res = upload(&w, "writer", w.rel, "name=x.app", "application/x-www-form-urlencoded", b"x").await;
    assert_eq!(
        res.json(),
        validation(
            json!([
                {"resource": "ReleaseAsset", "code": "custom", "field": "name", "message": "name has a file extension that is not allowed"},
                {"resource": "ReleaseAsset", "code": "custom", "field": "content_type", "message": "content_type can't be application/x-www-form-urlencoded"},
            ]),
            "/rest"
        )
    );
    let res = upload(&w, "writer", w.rel, "name=empty.zip", "application/zip", b"").await;
    assert_eq!(res.json()["errors"][0]["message"], "size must be greater than or equal to 1");
    let res = upload(&w, "writer", w.rel, "label=x", "application/zip", b"x").await;
    assert_eq!(res.json()["errors"], json!([{"resource": "ReleaseAsset", "code": "missing_field", "field": "name"}]));

    // A body shorter than Content-Length leaves nothing behind.
    let r = req("POST", &format!("/repositories/{REPO}/releases/{}/assets?name=short.zip", w.rel), Some("writer"))
        .header("content-length", "10")
        .body(Body::from("hello"))
        .unwrap();
    let res = send(&w, r).await;
    assert_ne!(res.status, StatusCode::CREATED);
    assert_eq!(w.b.assets.all().len(), 1);
}

#[tokio::test]
async fn starter_rows_are_replaced() {
    let w = world().await;
    let starter = w
        .b
        .assets
        .insert(
            gitvault_release_assets::ReleaseAsset {
                id: 0,
                repo: repo_id(),
                release_id: w.rel,
                name: "a.zip".into(),
                label: None,
                content_type: "application/zip".into(),
                size: 5,
                state: gitvault_release_assets::AssetState::Starter,
                digest: None,
                blob_oid: None,
                uploader_id: 1,
                downloads: 0,
                created_at: NOW,
                updated_at: NOW,
            },
            None,
        )
        .await
        .unwrap();
    let res = upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"hello").await;
    assert_eq!(res.status, StatusCode::CREATED);
    let all = w.b.assets.all();
    assert_eq!(all.len(), 1);
    assert_ne!(all[0].id, starter.id);
}

#[tokio::test]
async fn upload_access() {
    let w = world().await;
    let not_found = error("Not Found");
    // Anonymous: `deliver_error!(404) unless logged_in?`.
    let r = req("POST", &format!("/repositories/{REPO}/releases/{}/assets?name=a.zip", w.rel), None).body(Body::from("x")).unwrap();
    assert_eq!(send(&w, r).await.json(), not_found);
    // Readers cannot edit the release.
    let res = upload(&w, "reader", w.rel, "name=a.zip", "application/zip", b"x").await;
    assert_eq!((res.status, res.json()), (StatusCode::NOT_FOUND, not_found.clone()));
    // Unknown release, unknown repository.
    assert_eq!(upload(&w, "writer", 999, "name=a.zip", "a/b", b"x").await.status, StatusCode::NOT_FOUND);
    let r = req("POST", "/repositories/7/releases/1/assets?name=a.zip", Some("writer")).body(Body::from("x")).unwrap();
    assert_eq!(send(&w, r).await.status, StatusCode::NOT_FOUND);
    // Bad token.
    let r = req("POST", &format!("/repositories/{REPO}/releases/{}/assets?name=a.zip", w.rel), Some("nope")).body(Body::from("x")).unwrap();
    assert_eq!(send(&w, r).await.status, StatusCode::UNAUTHORIZED);
    // Immutable release (P:51).
    w.b.immutable.lock().unwrap().insert(w.rel);
    let res = upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"x").await;
    assert_eq!(res.json(), json!({"message": "Cannot upload assets to an immutable release.", "documentation_url": format!("{DOCS}/rest"), "status": "422"}));
}

#[tokio::test]
async fn list_and_get() {
    let w = world().await;
    upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"hello").await;
    upload(&w, "writer", w.rel, "name=b.apk", "application/zip", b"hello").await;
    upload(&w, "writer", w.draft, "name=d.zip", "application/zip", b"hello").await;

    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/{}/assets?per_page=1", w.rel), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json().as_array().unwrap().len(), 1);
    assert_eq!(res.json()[0]["name"], "a.zip");
    let link = res.headers["link"].to_str().unwrap();
    assert!(link.contains("rel=\"next\""), "{link}");

    // The .apk override (`CONTENT_TYPE_OVERRIDES`).
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/assets/2"), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.json()["content_type"], "application/vnd.android.package-archive");

    // Draft release assets are hidden from readers, visible to writers.
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/{}/assets", w.draft), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/assets/3"), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/assets/3"), Some("writer")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.json()["browser_download_url"], "https://gitvault.test/octo/hello/releases/download/untagged-abc/d.zip");

    // Anonymous cannot see the private repository; bad ids are 404.
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/assets/1"), None).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = send(&w, req("GET", &format!("/repositories/{REPO}/releases/assets/x"), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

async fn download<S: gitvault_blobs::BlobStore>(w: &World<S>, id: u64, token: Option<&str>) -> Res {
    let r = req("GET", &format!("/repositories/{REPO}/releases/assets/{id}"), token)
        .header("accept", "application/octet-stream")
        .body(Body::empty())
        .unwrap();
    send(w, r).await
}

async fn check_download<S: gitvault_blobs::BlobStore>(w: &World<S>) {
    upload(w, "writer", w.rel, "name=a.xpi", "application/zip", b"hello").await;
    let res = download(w, 1, Some("reader")).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, b"hello");
    assert_eq!(res.headers["content-type"], "application/x-xpinstall");
    assert_eq!(res.headers["content-disposition"], "inline; filename=a.xpi");
    assert_eq!(res.headers["content-length"], "5");
    download(w, 1, Some("writer")).await;
    let res = send(w, req("GET", &format!("/repositories/{REPO}/releases/assets/1"), Some("reader")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.json()["download_count"], 2);
}

#[tokio::test]
async fn download_streams_and_counts() {
    check_download(&world().await).await;
}

#[tokio::test]
async fn download_from_local_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    check_download(&world_with(LocalFsBlobStore::new(dir.path()), false).await).await;
    assert!(dir.path().join("release-assets/2c/f2").join(HELLO_SHA).exists());
}

#[tokio::test]
async fn anonymous_download_can_be_disabled() {
    let w = world().await;
    upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"hello").await;
    w.b.no_anonymous_downloads.lock().unwrap().insert(repo_id());
    // Anonymous cannot read the private repository first: 404.
    assert_eq!(download(&w, 1, None).await.status, StatusCode::NOT_FOUND);
}

async fn patch<S: gitvault_blobs::BlobStore>(w: &World<S>, id: u64, token: &str, body: &str) -> Res {
    send(w, req("PATCH", &format!("/repositories/{REPO}/releases/assets/{id}"), Some(token)).body(Body::from(body.to_owned())).unwrap()).await
}

#[tokio::test]
async fn update_name_and_label() {
    let w = world().await;
    upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"hello").await;
    upload(&w, "writer", w.rel, "name=b.zip", "application/zip", b"hello").await;
    w.b.now.store(NOW + 60, std::sync::atomic::Ordering::SeqCst);

    let res = patch(&w, 1, "writer", r#"{"name": "c d.zip", "label": "L"}"#).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!((res.json()["name"].clone(), res.json()["label"].clone()), (json!("c.d.zip"), json!("L")));
    assert_eq!(res.json()["updated_at"], "2027-01-15T08:01:00Z");

    let res = patch(&w, 1, "writer", r#"{"name": "b.zip"}"#).await;
    assert_eq!(
        res.json(),
        validation(json!([{"resource": "ReleaseAsset", "code": "already_exists", "field": "name"}]), "/rest/releases/assets#update-a-release-asset")
    );
    let res = patch(&w, 1, "writer", r#"{"name": 1, "x": 2, "state": "starter"}"#).await;
    assert_eq!(
        res.json()["message"],
        "Invalid request.\n\n\"x\" is not a permitted key.\nFor 'properties/name', 1 is not a string.\nFor 'properties/state', \"starter\" is not a member of [\"uploaded\"]."
    );
    assert_eq!(patch(&w, 1, "writer", "{").await.json()["message"], "Problems parsing JSON");
    // Nothing to change: the asset as is.
    assert_eq!(patch(&w, 1, "writer", "").await.status, StatusCode::OK);
    assert_eq!(patch(&w, 1, "reader", r#"{"label": "x"}"#).await.status, StatusCode::NOT_FOUND);
    // Immutable releases keep their names.
    w.b.immutable.lock().unwrap().insert(w.rel);
    let res = patch(&w, 1, "writer", r#"{"name": "z.zip"}"#).await;
    assert_eq!(res.json()["errors"][0]["message"], "name cannot be changed when release is immutable");
    assert_eq!(patch(&w, 1, "writer", r#"{"label": "ok"}"#).await.status, StatusCode::OK);
}

#[tokio::test]
async fn archived_repositories_are_read_only() {
    let w = world_with(MemBlobStore::default(), true).await;
    w.b.assets
        .insert(
            gitvault_release_assets::ReleaseAsset {
                id: 0,
                repo: repo_id(),
                release_id: w.rel,
                name: "a.zip".into(),
                label: None,
                content_type: "application/zip".into(),
                size: 5,
                state: gitvault_release_assets::AssetState::Uploaded,
                digest: None,
                blob_oid: None,
                uploader_id: 1,
                downloads: 0,
                created_at: NOW,
                updated_at: NOW,
            },
            None,
        )
        .await
        .unwrap();
    let res = patch(&w, 1, "writer", r#"{"label": "x"}"#).await;
    assert_eq!((res.status, res.json()["message"].clone()), (StatusCode::FORBIDDEN, json!("Repository was archived so is read-only.")));
}

#[tokio::test]
async fn delete_removes_row_and_unshared_blob() {
    let w = world().await;
    upload(&w, "writer", w.rel, "name=a.zip", "application/zip", b"hello").await;
    upload(&w, "writer", w.rel, "name=b.zip", "application/zip", b"hello").await;
    let del = |id: u64, token: &'static str| req("DELETE", &format!("/repositories/{REPO}/releases/assets/{id}"), Some(token)).body(Body::empty()).unwrap();

    assert_eq!(send(&w, del(1, "reader")).await.status, StatusCode::NOT_FOUND);
    let res = send(&w, del(1, "writer")).await;
    assert_eq!((res.status, res.body.is_empty()), (StatusCode::NO_CONTENT, true));
    // b.zip still uses the content.
    assert!(w.b.blobs.contains(Namespace::ReleaseAssets, HELLO_SHA));
    assert_eq!(send(&w, del(1, "writer")).await.status, StatusCode::NOT_FOUND);

    w.b.immutable.lock().unwrap().insert(w.rel);
    let res = send(&w, del(2, "writer")).await;
    assert_eq!(
        res.json(),
        validation(json!([{"resource": "ReleaseAsset", "code": "custom", "message": "Cannot delete asset from an immutable release"}]), "/rest")
    );
    w.b.immutable.lock().unwrap().clear();
    assert_eq!(send(&w, del(2, "writer")).await.status, StatusCode::NO_CONTENT);
    assert!(!w.b.blobs.contains(Namespace::ReleaseAssets, HELLO_SHA));
}
