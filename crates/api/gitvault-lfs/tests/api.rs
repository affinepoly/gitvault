//! LFS batch, transfer and locking endpoints end to end over in-memory
//! stores. Messages and statuses come from `app/api/lfs.rb`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_blobs::{LocalFsBlobStore, MemBlobStore, Namespace};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemGrants, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_git_http::GitRepo;
use gitvault_lfs::memory::MemLfs;
use gitvault_lfs::{LfsRepo, LfsSettings, ObjectState};

type B<S = MemBlobStore> = MemLfs<MemGrants, MemTokens, S>;

const NOW: i64 = 1_800_000_000;
const DOC: &str = "https://support.gitvault.test/contact";
const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
const LFS: &str = "application/vnd.git-lfs+json";

fn tok(c: char) -> String {
    format!("ghp_{}", c.to_string().repeat(36))
}

fn basic(token: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x:{token}")))
}

fn repo(id: u64, name: &str, public: bool, lfs_enabled: bool) -> LfsRepo {
    LfsRepo {
        repo: GitRepo {
            info: RepoInfo {
                id: RepoId::new(id).unwrap(),
                owner_login: "octo".into(),
                name: name.into(),
                default_branch: "main".into(),
                archived: false,
                locked: false,
                merge_queue_enabled: false,
            },
            owner_id: 9,
            public,
        },
        network_id: id,
        lfs_enabled,
        disabled: false,
    }
}

struct World<S: gitvault_blobs::BlobStore = MemBlobStore> {
    b: Arc<B<S>>,
    app: axum::Router,
}

/// Users: 1 writer `w`, 2 reader `r`, 3 admin `a`, 4 stranger `s`.
/// Repositories: `octo/hello` (42, private), `octo/pub` (43, public),
/// `octo/nolfs` (44, LFS off, writer has write).
fn world_with<S: gitvault_blobs::BlobStore>(blobs: S, secret: &[u8]) -> World<S> {
    let grants = MemGrants::default();
    let id = |n| RepoId::new(n).unwrap();
    grants.grant(1, Action::WriteRef, id(42));
    grants.grant(1, Action::WriteRef, id(44));
    grants.grant(2, Action::ReadRefs, id(42));
    grants.grant(3, Action::AdminRepo, id(42));
    grants.make_public(id(43));
    let tokens = MemTokens::default();
    for (c, user) in [('w', 1), ('r', 2), ('a', 3), ('s', 4)] {
        tokens.insert(&tok(c), user);
    }
    let settings = LfsSettings {
        server_url: "https://gitvault.test".into(),
        documentation_url: DOC.into(),
        enabled: true,
        token_secret: secret.to_vec(),
        action_ttl: 3600,
    };
    let b = Arc::new(MemLfs::new(grants, tokens, blobs, settings, NOW));
    b.add_repo(repo(42, "hello", false, true));
    b.add_repo(repo(43, "pub", true, true));
    b.add_repo(repo(44, "nolfs", false, false));
    for (id, login) in [(1, "writer"), (2, "reader"), (3, "admin")] {
        b.logins.lock().unwrap().insert(id, login.into());
    }
    let app = gitvault_lfs::routes::<B<S>>().with_state(b.clone());
    World { b, app }
}

fn world() -> World {
    world_with(MemBlobStore::default(), b"secret")
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

async fn send<S: gitvault_blobs::BlobStore>(w: &World<S>, req: Request<Body>) -> Res {
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Res { status, headers, body }
}

async fn batch<S: gitvault_blobs::BlobStore>(w: &World<S>, repo: &str, auth: Option<&str>, body: Value) -> Res {
    let mut r = Request::builder().method("POST").uri(format!("/lfs/octo/{repo}/objects/batch")).header("accept", LFS);
    if let Some(a) = auth {
        r = r.header("authorization", a);
    }
    send(w, r.body(Body::from(body.to_string())).unwrap()).await
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": DOC, "status": status.to_string()})
}

fn up(oid: &str, size: i64) -> Value {
    json!({"operation": "upload", "objects": [{"oid": oid, "size": size}]})
}

fn down(oid: &str, size: i64) -> Value {
    json!({"operation": "download", "objects": [{"oid": oid, "size": size}]})
}

fn header_of(link: &Value) -> String {
    link["header"]["Authorization"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn upload_transfer_verify_download_round_trip() {
    let w = world();
    let wr = basic(&tok('w'));
    let res = batch(&w, "hello", Some(&wr), up(HELLO, 5)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["content-type"], "application/vnd.git-lfs+json; charset=utf-8");
    let obj = &res.json()["objects"][0];
    assert_eq!((obj["oid"].clone(), obj["size"].clone()), (json!(HELLO), json!(5)));
    let upload = &obj["actions"]["upload"];
    assert_eq!(upload["href"], format!("https://gitvault.test/octo/hello.git/info/lfs/objects/{HELLO}"));
    assert_eq!(upload["expires_at"], "2027-01-15T09:00:00Z");
    assert_eq!(upload["expires_in"], 3600);
    let verify = &obj["actions"]["verify"];
    assert_eq!(verify["href"], format!("https://gitvault.test/octo/hello.git/info/lfs/objects/{HELLO}/verify"));
    assert_eq!(verify["header"]["Accept"], LFS);
    assert_eq!(w.b.objects.get(42, HELLO).unwrap().state, ObjectState::Saved);

    // Not downloadable before the upload.
    let res = batch(&w, "hello", Some(&wr), down(HELLO, 5)).await;
    assert_eq!(res.json()["objects"][0]["error"], json!({"code": 404, "message": "Object does not exist on the server"}));

    // Wrong content is refused; the right content is stored and verified.
    let put = |body: &'static str| {
        Request::builder()
            .method("PUT")
            .uri(format!("/lfs/octo/hello/objects/{HELLO}"))
            .header("authorization", header_of(upload))
            .body(Body::from(body))
            .unwrap()
    };
    let res = send(&w, put("world")).await;
    assert_eq!(res.json(), err(422, &format!("Object {HELLO} does not match its content")));
    assert_eq!(send(&w, put("hi")).await.json(), err(422, &format!("Object {HELLO} is not 5 bytes")));
    assert_eq!(send(&w, put("hello")).await.status, StatusCode::OK);
    assert_eq!(w.b.objects.get(42, HELLO).unwrap().state, ObjectState::Verified);
    assert!(w.b.blobs.contains(Namespace::Lfs, HELLO));

    let vr = Request::builder()
        .method("POST")
        .uri(format!("/lfs/octo/hello/objects/{HELLO}/verify"))
        .header("authorization", verify["header"]["Authorization"].as_str().unwrap())
        .header("accept", LFS)
        .body(Body::from(json!({"oid": HELLO, "size": 5}).to_string()))
        .unwrap();
    assert_eq!(send(&w, vr).await.status, StatusCode::OK);

    // Uploading again: already there, no actions.
    let res = batch(&w, "hello", Some(&wr), up(HELLO, 5)).await;
    assert_eq!(res.json(), json!({"objects": [{"oid": HELLO, "size": 5}]}));
    let res = batch(&w, "hello", Some(&wr), up(HELLO, 6)).await;
    assert_eq!(res.json()["objects"][0]["error"], json!({"code": 422, "message": "Size cannot change"}));

    // Readers download through the action link.
    let res = batch(&w, "hello", Some(&basic(&tok('r'))), down(HELLO, 5)).await;
    let link = &res.json()["objects"][0]["actions"]["download"];
    let get = Request::builder().uri(format!("/lfs/octo/hello/objects/{HELLO}")).header("authorization", header_of(link)).body(Body::empty()).unwrap();
    let res = send(&w, get).await;
    assert_eq!((res.status, res.body.as_slice()), (StatusCode::OK, b"hello".as_slice()));
    assert_eq!(res.headers["content-type"], "application/octet-stream");
    // A download token does not upload, and does not work elsewhere.
    let put2 = Request::builder().method("PUT").uri(format!("/lfs/octo/hello/objects/{HELLO}")).header("authorization", header_of(link)).body(Body::from("hello")).unwrap();
    assert_eq!(send(&w, put2).await.json(), err(403, "Bad credentials"));
    let res = batch(&w, "hello", Some(&wr), down(HELLO, 4)).await;
    assert_eq!(res.json()["objects"][0]["error"], json!({"code": 422, "message": format!("Object {HELLO} is not 4 bytes")}));
}

#[tokio::test]
async fn transfer_with_basic_credentials_and_local_storage() {
    let dir = tempfile::tempdir().unwrap();
    // No token secret: actions carry no header; the client's credentials work.
    let w = world_with(LocalFsBlobStore::new(dir.path()), b"");
    let wr = basic(&tok('w'));
    let res = batch(&w, "hello", Some(&wr), up(HELLO, 5)).await;
    assert!(res.json()["objects"][0]["actions"]["upload"].get("header").is_none());
    let put = Request::builder().method("PUT").uri(format!("/lfs/octo/hello/objects/{HELLO}")).header("authorization", &wr).body(Body::from("hello")).unwrap();
    assert_eq!(send(&w, put).await.status, StatusCode::OK);
    assert!(dir.path().join("lfs/2c/f2").join(HELLO).exists());
    // Readers may not upload.
    let put = Request::builder().method("PUT").uri(format!("/lfs/octo/hello/objects/{HELLO}")).header("authorization", basic(&tok('r'))).body(Body::from("hello")).unwrap();
    assert_eq!(send(&w, put).await.json(), err(403, "You need Push access to upload Git LFS objects."));
    let get = Request::builder().uri(format!("/lfs/octo/hello/objects/{HELLO}")).header("authorization", basic(&tok('r'))).body(Body::empty()).unwrap();
    assert_eq!(send(&w, get).await.body, b"hello");
}

#[tokio::test]
async fn authentication_and_access() {
    let w = world();
    // Anonymous on a private repository: challenged.
    let res = batch(&w, "hello", None, down(HELLO, 5)).await;
    assert_eq!((res.status, res.json()), (StatusCode::UNAUTHORIZED, err(401, "Requires authentication")));
    assert_eq!(res.headers["lfs-authenticate"], "Basic realm=\"GitVault\"");
    // Missing repository: 401 anonymous, 403 "Bad credentials" with credentials.
    assert_eq!(batch(&w, "nope", None, down(HELLO, 5)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(batch(&w, "nope", Some(&basic(&tok('w'))), down(HELLO, 5)).await.json(), err(403, "Bad credentials"));
    // Bad token, password: 403 "Bad credentials".
    assert_eq!(batch(&w, "hello", Some(&basic(&tok('z'))), down(HELLO, 5)).await.json(), err(403, "Bad credentials"));
    let pw = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("user:hunter2"));
    assert_eq!(batch(&w, "hello", Some(&pw), down(HELLO, 5)).await.json(), err(403, "Bad credentials"));
    // `token` scheme works too.
    assert_eq!(batch(&w, "hello", Some(&format!("token {}", tok('r'))), down(HELLO, 5)).await.status, StatusCode::OK);
    // A stranger cannot see the private repository.
    assert_eq!(batch(&w, "hello", Some(&basic(&tok('s'))), down(HELLO, 5)).await.json(), err(404, "Not Found"));
    // Readers cannot upload: the push message.
    assert_eq!(
        batch(&w, "hello", Some(&basic(&tok('r'))), up(HELLO, 5)).await.json(),
        err(403, "You need Push access to upload Git LFS objects.")
    );
    // Public repository: anonymous download, upload challenged; a stranger gets the push message.
    assert_eq!(batch(&w, "pub", None, down(HELLO, 5)).await.status, StatusCode::OK);
    assert_eq!(batch(&w, "pub", None, up(HELLO, 5)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        batch(&w, "pub", Some(&basic(&tok('s'))), up(HELLO, 5)).await.json(),
        err(403, "You need Push access to upload Git LFS objects.")
    );
    // LFS switched off.
    assert_eq!(batch(&w, "nolfs", Some(&basic(&tok('w'))), up(HELLO, 5)).await.json(), err(403, "Git LFS is disabled for this repository."));
    // Accept header.
    let r = Request::builder().method("POST").uri("/lfs/octo/hello/objects/batch").header("authorization", basic(&tok('w'))).body(Body::from(down(HELLO, 5).to_string())).unwrap();
    assert_eq!(send(&w, r).await.json(), err(406, "Not Acceptable"));
    // Budget.
    w.b.quota.exceeded.lock().unwrap().insert((RepoId::new(42).unwrap(), "git_lfs_bandwidth"));
    assert_eq!(
        batch(&w, "hello", Some(&basic(&tok('w'))), down(HELLO, 5)).await.json(),
        err(403, "This repository exceeded its LFS budget. The account responsible for the budget should increase it to restore access.")
    );
    assert_eq!(batch(&w, "hello", Some(&basic(&tok('w'))), up(HELLO, 5)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn ssh_batch_tokens_act_as_the_key_owner() {
    use gitvault_lfs::token::SshSubject;
    use gitvault_lfs::SshAuthentication;
    let w = world();
    let hello = RepoId::new(42).unwrap();
    let auth = |user, upload| {
        let doc = SshAuthentication::json(&w.b.settings, "octo", "hello", hello, SshSubject::User(user), upload, NOW).unwrap();
        let doc: Value = serde_json::from_str(&doc).unwrap();
        assert_eq!(doc["href"], "https://gitvault.test/octo/hello.git/info/lfs");
        assert_eq!(doc["expires_in"], if upload { 6 * 3600 } else { 600 });
        doc["header"]["Authorization"].as_str().unwrap().to_owned()
    };
    let up_body = up(HELLO, 5);
    let down_body = down(HELLO, 5);
    // The writer's upload token uploads; the reader's download token cannot.
    assert_eq!(batch(&w, "hello", Some(&auth(1, true)), up_body.clone()).await.status, StatusCode::OK);
    assert_eq!(batch(&w, "hello", Some(&auth(2, false)), up_body.clone()).await.status, StatusCode::FORBIDDEN);
    // Access is checked again: an upload token of a reader is still refused.
    assert_eq!(batch(&w, "hello", Some(&auth(2, true)), up_body).await.status, StatusCode::FORBIDDEN);
    assert_eq!(batch(&w, "hello", Some(&auth(2, false)), down_body.clone()).await.status, StatusCode::OK);
    // Another repository, or a forged token, is refused.
    assert_eq!(batch(&w, "pub", Some(&auth(2, false)), down_body.clone()).await.status, StatusCode::FORBIDDEN);
    assert_eq!(batch(&w, "hello", Some("RemoteAuth x.y"), down_body).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn oversized_batch_bodies_are_refused_before_authentication() {
    let w = world();
    let big = Request::builder()
        .method("POST")
        .uri("/lfs/octo/hello/objects/batch")
        .header("accept", LFS)
        .body(Body::from(vec![b' '; gitvault_lfs::MAX_BATCH_BODY + 1]))
        .unwrap();
    assert_eq!(send(&w, big).await.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn request_validation() {
    let w = world();
    let wr = basic(&tok('w'));
    let res = batch(&w, "hello", Some(&wr), json!({"operation": "upload"})).await;
    assert_eq!(res.json(), err(422, "JSON Validation errors in request: #: failed schema #: \"objects\" wasn't supplied."));
    let res = batch(&w, "hello", Some(&wr), json!({"operation": "copy", "objects": []})).await;
    assert_eq!(res.json(), err(422, "Invalid operation: \"copy\""));
    let res = batch(&w, "hello", Some(&wr), json!({"operation": "upload", "objects": []})).await;
    assert_eq!(res.json(), err(422, "No objects specified."));
    let many: Vec<Value> = (0..101).map(|_| json!({"oid": HELLO, "size": 1})).collect();
    let res = batch(&w, "hello", Some(&wr), json!({"operation": "upload", "objects": many})).await;
    assert_eq!(res.json(), err(413, "More than 100 objects specified."));
    let res = batch(&w, "hello", Some(&wr), up("", 1)).await;
    assert_eq!(res.json(), err(422, "Invalid OID in payload"));
    let r = Request::builder().method("POST").uri("/lfs/octo/hello/objects/batch").header("accept", LFS).body(Body::from("{")).unwrap();
    assert_eq!(send(&w, r).await.json(), err(400, "Problems parsing JSON"));

    let res = batch(&w, "hello", Some(&wr), json!({"operation": "upload", "objects": [
        {"oid": "xyz", "size": -1},
        {"oid": "0".repeat(64), "size": 1},
        {"oid": HELLO, "size": 6 * 1024 * 1024 * 1024u64},
    ]}))
    .await;
    let errors: Vec<Value> = res.json()["objects"].as_array().unwrap().iter().map(|o| o["error"]["message"].clone()).collect();
    assert_eq!(
        errors,
        vec![
            json!("Oid is invalid and Size must be greater than -1"),
            json!("Oid is invalid"),
            json!("Size must be less than or equal to 5368709120"),
        ]
    );
}

#[tokio::test]
async fn ping() {
    let w = world();
    let res = send(&w, Request::builder().uri("/lfs/octo/hello/_ping").body(Body::empty()).unwrap()).await;
    assert_eq!((res.status, res.body.as_slice()), (StatusCode::OK, b"ok".as_slice()));
}

async fn lock_req<S: gitvault_blobs::BlobStore>(w: &World<S>, method: &str, path: &str, token: char, body: Option<Value>) -> Res {
    let r = Request::builder()
        .method(method)
        .uri(format!("/lfs/octo/hello/locks{path}"))
        .header("accept", LFS)
        .header("authorization", basic(&tok(token)));
    send(w, r.body(body.map(|b| Body::from(b.to_string())).unwrap_or_default()).unwrap()).await
}

#[tokio::test]
async fn locks() {
    let w = world();
    let res = lock_req(&w, "POST", "", 'w', Some(json!({"path": "a.psd", "ref": {"name": "refs/heads/main"}}))).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(
        res.json(),
        json!({"lock": {"id": "1", "path": "a.psd", "locked_at": "2027-01-15T08:00:00Z", "owner": {"name": "writer"}}})
    );
    let res = lock_req(&w, "POST", "", 'a', Some(json!({"path": "a.psd"}))).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["message"], "already created lock");
    assert_eq!(res.json()["lock"]["owner"]["name"], "writer");
    lock_req(&w, "POST", "", 'a', Some(json!({"path": "b.psd"}))).await;
    assert_eq!(
        lock_req(&w, "POST", "", 'r', Some(json!({"path": "c.psd"}))).await.json(),
        err(403, "You must have push access to create a lock")
    );

    let res = lock_req(&w, "GET", "?limit=1", 'r', None).await;
    assert_eq!(res.json()["locks"].as_array().unwrap().len(), 1);
    assert_eq!(res.json()["next_cursor"], "2");
    let res = lock_req(&w, "GET", "?cursor=2", 'r', None).await;
    assert_eq!(res.json()["locks"][0]["path"], "b.psd");
    assert!(res.json().get("next_cursor").is_none());
    assert_eq!(lock_req(&w, "GET", "?path=a.psd", 'r', None).await.json()["locks"][0]["id"], "1");

    let res = lock_req(&w, "POST", "/verify", 'w', Some(json!({}))).await;
    assert_eq!(res.json()["ours"][0]["path"], "a.psd");
    assert_eq!(res.json()["theirs"][0]["path"], "b.psd");
    assert_eq!(lock_req(&w, "POST", "/verify", 'r', Some(json!({}))).await.status, StatusCode::FORBIDDEN);

    // Someone else's lock needs force, and force needs admin.
    assert_eq!(lock_req(&w, "POST", "/2/unlock", 'w', Some(json!({}))).await.json()["message"], "You can only delete your own locks unless you force it");
    assert_eq!(lock_req(&w, "POST", "/2/unlock", 'w', Some(json!({"force": true}))).await.json()["message"], "You must have admin access to force delete a lock");
    let res = lock_req(&w, "POST", "/1/unlock", 'a', Some(json!({"force": true}))).await;
    assert_eq!((res.status, res.json()["lock"]["path"].clone()), (StatusCode::OK, json!("a.psd")));
    assert_eq!(lock_req(&w, "POST", "/1/unlock", 'a', None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(lock_req(&w, "POST", "/2/unlock", 'a', None).await.status, StatusCode::OK);
}
