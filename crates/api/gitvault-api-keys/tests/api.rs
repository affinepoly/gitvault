use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::auth::AuthOutcome;
use gitvault_api::ApiConfig;
use gitvault_api_keys::memory::MemKeysBackend;
use gitvault_api_keys::{routes, KeysConfig};
use gitvault_auth::token::{FineGrantedAccess, Grant as FgGrant, PermissionLevel, RepositorySelection, Target, TokenAccess};
use gitvault_auth::{TokenGrant, TokenInfo, TokenKind};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_keys::gpgverify::{DecodedKey, DecodedPublicKey, KeyUsage};
use gitvault_keys::validate::KeyRules;

const MONA: u64 = 1;
const HUBOT: u64 = 2;
const T0: i64 = 1_700_000_000;
const DOCS: &str = "https://docs.example.com";
const API: &str = "https://api.example.com";
const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
const ED25519_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGb0sjJj0Ke2mWn+fkNzTBVwhJ0k6Fu4e/2sMpuKH6Sl";
const ED25519_C: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBzGq7xd2Rr0n2ZQyvVfOtbV6W1N1zbbgD6GXy3Q8eN9";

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

fn setup() -> (Arc<MemKeysBackend>, Router) {
    setup_with(|_| {})
}

fn setup_with(f: impl FnOnce(&mut MemKeysBackend)) -> (Arc<MemKeysBackend>, Router) {
    let config = KeysConfig {
        api: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
        auth_name: "LDAP".into(),
        enterprise_admin_help_url: "https://help.example.com/enterprise".into(),
        rules: KeyRules::default(),
        email_verification_enabled: true,
    };
    let mut b = MemKeysBackend::new(config, T0);
    f(&mut b);
    let b = Arc::new(b);
    b.authn.insert("mona", MONA);
    b.authn.insert("hubot", HUBOT);
    b.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: Grant::new(Kind(CredentialKind::App)) },
    );
    b.keys.users.add_user(MONA, "mona");
    b.keys.users.add_user(HUBOT, "hubot");
    b.keys.users.add_email(10, MONA, "mona@example.com", true);
    (b.clone(), routes::<MemKeysBackend>().with_state(b))
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

async fn call(app: &Router, method: &str, path: &str, token: Option<&str>, body: Option<&str>) -> Res {
    call_with(app, method, path, token, body, None).await
}

async fn call_with(app: &Router, method: &str, path: &str, token: Option<&str>, body: Option<&str>, outcome: Option<AuthOutcome>) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let mut req = req.body(Body::from(body.unwrap_or("").to_owned())).unwrap();
    if let Some(o) = outcome {
        req.extensions_mut().insert(o);
    }
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, headers, body }
}

fn err(status: u16, message: &str, doc: &str) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}{doc}"), "status": status.to_string()})
}

const D_LIST: &str = "/rest/users/keys#list-public-ssh-keys-for-the-authenticated-user";
const D_CREATE: &str = "/rest/users/keys#create-a-public-ssh-key-for-the-authenticated-user";
const D_GET: &str = "/rest/users/keys#get-a-public-ssh-key-for-the-authenticated-user";

async fn add_key(app: &Router, token: &str, key: &str, title: Option<&str>) -> Res {
    let body = match title {
        Some(t) => json!({"key": key, "title": t}),
        None => json!({"key": key}),
    };
    call(app, "POST", "/user/keys", Some(token), Some(&body.to_string())).await
}

#[tokio::test]
async fn ssh_key_lifecycle() {
    let (_b, app) = setup();
    let r = add_key(&app, "mona", &format!("{ED25519} mona@laptop"), None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        r.body,
        json!({
            "id": 1, "key": ED25519, "created_at": "2023-11-14T22:13:20Z", "last_used": null,
            "url": format!("{API}/user/keys/1"), "title": "mona@laptop", "verified": true, "read_only": false
        })
    );
    // Field order follows the legacy hash.
    let r = call(&app, "GET", "/user/keys/1", Some("mona"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let keys: Vec<&String> = r.body.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 8);

    let r = call(&app, "GET", "/user/keys", Some("mona"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);

    let r = call(&app, "GET", "/user/1/keys", None, None).await;
    assert_eq!(r.body, json!([{"id": 1, "key": ED25519, "created_at": "2023-11-14T22:13:20Z", "last_used": null}]));

    // Another user's key is a 404.
    assert_eq!(call(&app, "GET", "/user/keys/1", Some("hubot"), None).await.body, err(404, "Not Found", D_GET));
    assert_eq!(call(&app, "DELETE", "/user/keys/1", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);

    let r = call(&app, "DELETE", "/user/keys/1", Some("mona"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/user/keys/1", Some("mona"), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ssh_key_validation() {
    let fp = gitvault_keys::ssh::SshPublicKey::parse_openssh(ED25519_C).unwrap().fingerprint_sha256();
    let (b, app) = setup_with(|b| b.keys.blocklist = gitvault_keys::blocklist::MemBlocklist::new([fp]));
    let r = add_key(&app, "mona", "ssh-rsa nope", Some("x")).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body,
        json!({
            "message": "Validation Failed",
            "errors": [{"resource": "PublicKey", "code": "custom", "field": "key",
                        "message": "key is invalid. You must supply a key in OpenSSH public key format"}],
            "documentation_url": format!("{DOCS}{D_CREATE}"),
            "status": "422"
        })
    );
    assert_eq!(add_key(&app, "mona", ED25519, None).await.status, StatusCode::CREATED);
    let r = add_key(&app, "hubot", ED25519, None).await;
    assert_eq!(r.body["errors"][0]["message"], "key is already in use");

    // No email on the account.
    b.keys.users.accounts.lock().unwrap().get_mut(&HUBOT).unwrap().has_email = false;
    let r = add_key(&app, "hubot", ED25519_B, None).await;
    assert_eq!(
        r.body["errors"],
        json!([{"resource": "PublicKey", "code": "custom",
                "message": "To be extra safe, please add an email address to your account before creating a public key."}])
    );

    // Blocklisted key.
    let r = add_key(&app, "mona", ED25519_C, None).await;
    assert_eq!(r.body["errors"][0]["message"], "key is blocked because its private key has been compromised.");

    assert_eq!(
        call(&app, "POST", "/user/keys", Some("mona"), Some("{")).await.body,
        err(400, "Problems parsing JSON", D_CREATE)
    );

    // Blocked user agents and LDAP-managed users.
    let req = Request::builder()
        .method("POST")
        .uri("/user/keys")
        .header("authorization", "token mona")
        .header("user-agent", "GitKraken/7.7.1")
        .body(Body::from(json!({"key": ED25519_B}).to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    b.ldap_managed.lock().unwrap().insert(MONA);
    let r = add_key(&app, "mona", ED25519_B, None).await;
    assert_eq!(
        r.body,
        json!({"message": "SSH keys must be added in the LDAP Identity Provider",
               "documentation_url": "https://help.example.com/enterprise/articles/ldap-sync", "status": "403"})
    );
}

#[tokio::test]
async fn access_rules() {
    let (_b, app) = setup();
    assert_eq!(call(&app, "GET", "/user/keys", None, None).await.body, err(401, "Requires authentication", D_LIST));
    assert_eq!(call(&app, "GET", "/user/keys", Some("bogus"), None).await.body, err(401, "Bad credentials", D_LIST));
    assert_eq!(
        call(&app, "GET", "/user/keys", Some("inst"), None).await.body,
        err(403, "Resource not accessible by integration", D_LIST)
    );
    assert_eq!(call(&app, "GET", "/user/keys/1", None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&app, "GET", "/user/gpg_keys", None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&app, "GET", "/user/ssh_signing_keys/1", None, None).await.status, StatusCode::UNAUTHORIZED);
    // Public listings are open, also to installations; unknown users are 404.
    assert_eq!(call(&app, "GET", "/user/1/keys", Some("inst"), None).await.status, StatusCode::OK);
    assert_eq!(call(&app, "GET", "/user/999/keys", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/user/abc/gpg_keys", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/user/2/ssh_signing_keys", None, None).await.body, json!([]));
}

fn classic(scopes: &[&str]) -> AuthOutcome {
    let s: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    let grant = TokenGrant::new(TokenKind::ClassicPat, &TokenAccess::Scopes(s.clone()));
    let principal = Principal::with_grant(MONA, Arc::new(grant.clone()));
    let token = TokenInfo {
        token_id: 1,
        actor_id: MONA,
        kind: TokenKind::ClassicPat,
        scopes: Some(s),
        fine_grained: None,
        expires_at: None,
        grant: Grant::new(grant),
    };
    AuthOutcome { principal, token: Some(token) }
}

fn fine_grained(permission: &str, level: PermissionLevel) -> AuthOutcome {
    let access = FineGrantedAccess {
        grants: vec![FgGrant {
            target: Target::User(MONA),
            repository_selection: RepositorySelection::None,
            repository_ids: vec![],
            permissions: BTreeMap::from([(permission.to_owned(), level)]),
        }],
    };
    let grant = TokenGrant::FineGrained(access.clone());
    AuthOutcome {
        principal: Principal::with_grant(MONA, Arc::new(grant.clone())),
        token: Some(TokenInfo {
            token_id: 2,
            actor_id: MONA,
            kind: TokenKind::FineGrained,
            scopes: None,
            fine_grained: Some(access),
            expires_at: None,
            grant: Grant::new(grant),
        }),
    }
}

#[tokio::test]
async fn credentials_narrow() {
    let (_b, app) = setup();
    add_key(&app, "mona", ED25519, None).await;
    let body = json!({"key": ED25519_B}).to_string();

    let read = classic(&["read:public_key"]);
    assert_eq!(call_with(&app, "GET", "/user/keys", None, None, Some(read.clone())).await.status, StatusCode::OK);
    assert_eq!(call_with(&app, "POST", "/user/keys", None, Some(&body), Some(read)).await.status, StatusCode::NOT_FOUND);
    let write = classic(&["write:public_key"]);
    assert_eq!(call_with(&app, "POST", "/user/keys", None, Some(&body), Some(write.clone())).await.status, StatusCode::CREATED);
    assert_eq!(call_with(&app, "DELETE", "/user/keys/1", None, None, Some(write)).await.status, StatusCode::NOT_FOUND);
    let admin = classic(&["admin:public_key"]);
    assert_eq!(call_with(&app, "DELETE", "/user/keys/1", None, None, Some(admin)).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call_with(&app, "GET", "/user/gpg_keys", None, None, Some(classic(&["repo"]))).await.status, StatusCode::NOT_FOUND);

    let fg = fine_grained("keys", PermissionLevel::Read);
    assert_eq!(call_with(&app, "GET", "/user/keys", None, None, Some(fg.clone())).await.status, StatusCode::OK);
    let r = call_with(&app, "DELETE", "/user/keys/2", None, None, Some(fg)).await;
    assert_eq!(r.body["message"], "Resource not accessible by personal access token");

    // A narrowing principal without the token details fails closed.
    let mut bare = classic(&["admin:public_key"]);
    bare.token = None;
    assert_eq!(call_with(&app, "GET", "/user/keys", None, None, Some(bare)).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn pagination() {
    let (_b, app) = setup();
    for k in [ED25519, ED25519_B, ED25519_C] {
        assert_eq!(add_key(&app, "mona", k, None).await.status, StatusCode::CREATED);
    }
    let r = call(&app, "GET", "/user/keys?per_page=2", Some("mona"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert_eq!(
        r.headers["link"],
        format!("<{API}/user/keys?per_page=2&page=2>; rel=\"next\", <{API}/user/keys?per_page=2&page=2>; rel=\"last\"")
    );
    let r = call(&app, "GET", "/user/1/keys?per_page=2&page=2", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
}

fn decoded() -> DecodedPublicKey {
    let key = |fp: u8, signing: bool| DecodedKey {
        raw_data: vec![fp; 4],
        fingerprint: vec![fp; 20],
        created_at: Some((T0, 0)),
        expiration_at: None,
        usage: KeyUsage { signing, certification: !signing, ..KeyUsage::default() },
        revoked: false,
        compromised: false,
    };
    DecodedPublicKey {
        primary_key: Some(key(0xA1, false)),
        subkeys: vec![key(0xB2, true)],
        bad_subkeys: vec![],
        user_id_emails: vec!["mona@example.com".into(), "other@example.com".into()],
    }
}

#[tokio::test]
async fn gpg_keys() {
    let (b, app) = setup();
    b.keys.gpg.keys.lock().unwrap().insert("ARMOR".into(), decoded());
    let r = call(&app, "POST", "/user/gpg_keys", Some("mona"), Some(&json!({"armored_public_key": "ARMOR", "name": "laptop"}).to_string())).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        r.body,
        json!({
            "id": 1, "primary_key_id": null, "key_id": "A1A1A1A1A1A1A1A1", "raw_key": "ARMOR", "public_key": "oaGhoQ==",
            "emails": [{"email": "mona@example.com", "verified": true}, {"email": "other@example.com", "verified": false}],
            "subkeys": [{
                "id": 2, "primary_key_id": 1, "key_id": "B2B2B2B2B2B2B2B2", "raw_key": null, "public_key": "srKysg==",
                "emails": [], "subkeys": [], "can_sign": true, "can_encrypt_comms": false, "can_encrypt_storage": false,
                "can_certify": false, "created_at": "2023-11-14T22:13:20.000Z", "expires_at": null, "revoked": false
            }],
            "can_sign": false, "can_encrypt_comms": false, "can_encrypt_storage": false, "can_certify": true,
            "created_at": "2023-11-14T22:13:20.000Z", "expires_at": null, "revoked": false, "name": "laptop"
        })
    );
    let r = call(&app, "POST", "/user/gpg_keys", Some("mona"), Some(r#"{"armored_public_key": "ARMOR"}"#)).await;
    assert_eq!(
        r.body,
        json!({"message": "Validation Failed",
               "errors": [{"resource": "GpgKey", "code": "custom",
                           "message": "The key was not added because one or more subkeys already exist: B2B2B2B2B2B2B2B2"}],
               "documentation_url": format!("{DOCS}/v3/users/gpg_keys"), "status": "422"})
    );
    let r = call(&app, "POST", "/user/gpg_keys", Some("mona"), Some("{}")).await;
    assert_eq!(r.body["message"], "Invalid request.\n\nInvalid input: object is missing required key: armored_public_key.");

    assert_eq!(call(&app, "GET", "/user/gpg_keys/2", Some("mona"), None).await.body["primary_key_id"], 1);
    assert_eq!(call(&app, "GET", "/user/gpg_keys/1", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/user/1/gpg_keys", None, None).await.body.as_array().unwrap().len(), 1);
    assert_eq!(call(&app, "GET", "/user/gpg_keys", Some("mona"), None).await.body[0]["subkeys"][0]["id"], 2);

    let r = call(&app, "DELETE", "/user/gpg_keys/2", Some("mona"), None).await;
    assert_eq!(r.body, err(422, "Subkeys cannot be deleted directly. Delete the primary key instead.", "/v3/users/gpg_keys"));
    let r = call(&app, "DELETE", "/user/gpg_keys/1", Some("mona"), Some(r#"{"x": 1}"#)).await;
    assert_eq!(r.body["message"], "Invalid request.\n\n\"x\" is not a permitted key.");
    assert_eq!(call(&app, "DELETE", "/user/gpg_keys/1", Some("mona"), None).await.status, StatusCode::NO_CONTENT);
    assert!(b.keys.gpg_keys.all().is_empty());
}

#[tokio::test]
async fn signing_keys() {
    let (_b, app) = setup();
    let post = |body: Value| {
        let app = app.clone();
        async move { call(&app, "POST", "/user/ssh_signing_keys", Some("mona"), Some(&body.to_string())).await }
    };
    let r = post(json!({"title": "x"})).await;
    assert_eq!(r.body["message"], "Invalid request.\n\nInvalid input: object is missing required key: key.");
    let r = post(json!({"key": "AAAA"})).await;
    assert_eq!(
        r.body["message"],
        "Invalid request.\n\nInvalid property /key: AAAA does not match `/^ssh-(rsa|dss|ed25519) |^ecdsa-sha2-nistp(256|384|521) |^(sk-ssh-ed25519|sk-ecdsa-sha2-nistp256)@openssh.com /`."
    );
    let r = post(json!({"key": ED25519, "title": "sign"})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body, json!({"id": 1, "key": ED25519, "title": "sign", "created_at": "2023-11-14T22:13:20.000Z"}));
    assert_eq!(post(json!({"key": ED25519})).await.body["errors"][0]["message"], "key is already in use");

    // Hubot's auth key cannot become Mona's signing key, nor the reverse.
    add_key(&app, "hubot", ED25519_B, None).await;
    assert_eq!(post(json!({"key": ED25519_B})).await.body["errors"][0]["message"], "key is already in use");
    assert_eq!(add_key(&app, "hubot", ED25519, None).await.body["errors"][0]["message"], "key is already in use");
    // Mona may reuse her own auth key for signing.
    add_key(&app, "mona", ED25519_C, None).await;
    assert_eq!(post(json!({"key": ED25519_C})).await.status, StatusCode::CREATED);

    assert_eq!(call(&app, "GET", "/user/ssh_signing_keys", Some("mona"), None).await.body.as_array().unwrap().len(), 2);
    assert_eq!(call(&app, "GET", "/user/1/ssh_signing_keys", None, None).await.body.as_array().unwrap().len(), 2);
    assert_eq!(call(&app, "GET", "/user/ssh_signing_keys/1", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "DELETE", "/user/ssh_signing_keys/1", Some("mona"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/user/ssh_signing_keys/1", Some("mona"), None).await.status, StatusCode::NOT_FOUND);
}
