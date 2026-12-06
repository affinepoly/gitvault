//! Handlers. Line numbers refer to `app/api/user_public_keys.rb` (keys),
//! `user_gpg_keys.rb` (GPG) and `user_ssh_signing_keys.rb` (signing).

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_api::auth::AcceptedScopes;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_core::auth::{CredentialKind, Principal};
use gitvault_core::StorageError;
use gitvault_keys::gpg::{allowed_email, GpgKey};
use gitvault_keys::ports::{GpgKeyStore, Page, PublicKeyStore, SigningKeyStore, UserDirectory};
use gitvault_keys::service::{self, CreateError, KeyPorts, NewSshKey};
use gitvault_keys::signing::prefetch;

use crate::error::{Doc, KeyError};
use crate::input::{self, InputError, Prop};
use crate::json;
use crate::policy::{CredentialDecision, KeyCredentialPolicy, KeyKind, Need};
use crate::KeysBackend;

type R = Result<Response, KeyError>;

mod doc {
    pub const LIST_KEYS: &str = "/rest/users/keys#list-public-ssh-keys-for-the-authenticated-user";
    pub const GET_KEY: &str = "/rest/users/keys#get-a-public-ssh-key-for-the-authenticated-user";
    pub const CREATE_KEY: &str = "/rest/users/keys#create-a-public-ssh-key-for-the-authenticated-user";
    pub const DELETE_KEY: &str = "/rest/users/keys#delete-a-public-ssh-key-for-the-authenticated-user";
    pub const USER_KEYS: &str = "/rest/users/keys#list-public-keys-for-a-user";
    pub const LIST_GPG: &str = "/rest/users/gpg-keys#list-gpg-keys-for-the-authenticated-user";
    pub const GET_GPG: &str = "/rest/users/gpg-keys#get-a-gpg-key-for-the-authenticated-user";
    pub const CREATE_GPG: &str = "/rest/users/gpg-keys#create-a-gpg-key-for-the-authenticated-user";
    pub const DELETE_GPG: &str = "/rest/users/gpg-keys#delete-a-gpg-key-for-the-authenticated-user";
    pub const USER_GPG: &str = "/rest/users/gpg-keys#list-gpg-keys-for-a-user";
    /// The explicit `documentation_url` of GPG create/delete errors.
    pub const V3_GPG: &str = "/v3/users/gpg_keys";
    pub const LIST_SIGNING: &str = "/rest/users/ssh-signing-keys#list-ssh-signing-keys-for-the-authenticated-user";
    pub const GET_SIGNING: &str = "/rest/users/ssh-signing-keys#get-an-ssh-signing-key-for-the-authenticated-user";
    pub const CREATE_SIGNING: &str = "/rest/users/ssh-signing-keys#create-a-ssh-signing-key-for-the-authenticated-user";
    pub const DELETE_SIGNING: &str = "/rest/users/ssh-signing-keys#delete-an-ssh-signing-key-for-the-authenticated-user";
    pub const USER_SIGNING: &str = "/rest/users/ssh-signing-keys#list-ssh-signing-keys-for-a-user";
}

/// `PublicKeyHelpers::BLOCKED_USER_AGENTS` (public_key_helpers.rb:8-13).
const BLOCKED_USER_AGENTS: [&str; 3] = ["GitKraken/7.6", "GitKraken/7.7", "GitKraken/8.0.0"];

async fn run<B: KeysBackend>(b: &B, scopes: Option<Vec<&'static str>>, f: impl Future<Output = R>) -> Response {
    let mut res = match f.await {
        Ok(r) => r,
        Err(e) => e.render(&b.config().api.docs_base),
    };
    if let Some(s) = scopes {
        res.extensions_mut().insert(AcceptedScopes(s));
    }
    res
}

/// The caller and the auth middleware's token, if it ran.
struct Caller {
    principal: Principal,
    token: Option<gitvault_auth::TokenInfo>,
}

fn caller<B: KeysBackend>(b: &B, authed: &Authed, headers: &HeaderMap, doc: &'static str) -> Result<Caller, KeyError> {
    let principal = principal(authed, b.authn(), headers).map_err(|e| KeyError::new(e.status.as_u16(), e.message, doc))?;
    let token = authed.0.as_ref().and_then(|o| o.token.clone());
    Ok(Caller { principal, token })
}

/// `current_user` for endpoints with `challenge: true, allow_integrations:
/// false`: anonymous is 401, an installation 403.
fn current_user(c: &Caller, doc: &'static str) -> Result<u64, KeyError> {
    match &c.principal {
        Principal::Anonymous => Err(KeyError::status(401, doc)),
        Principal::Installation { .. } => Err(KeyError::new(403, CredentialKind::App.forbidden_message(), doc)),
        Principal::Actor { id, .. } => Ok(*id),
    }
}

fn credential<B: KeysBackend>(b: &B, c: &Caller, owner: u64, kind: KeyKind, need: Need, doc: &'static str) -> Result<(), KeyError> {
    match b.policy().decide(&c.principal, c.token.as_ref(), owner, kind, need) {
        CredentialDecision::Allow => Ok(()),
        CredentialDecision::NotFound => Err(KeyError::status(404, doc)),
        CredentialDecision::Forbidden(m) => Err(KeyError::new(403, m, doc)),
    }
}

/// `deliver_update_denied_using_ldap_sync!` (ldap_dependency.rb:9-13).
fn ldap_denied<B: KeysBackend>(b: &B, message: String) -> KeyError {
    KeyError {
        status: 403,
        message,
        errors: None,
        doc: Doc::Absolute(format!("{}/articles/ldap-sync", b.config().enterprise_admin_help_url)),
    }
}

fn storage(doc: &'static str) -> impl Fn(StorageError) -> KeyError {
    move |e| KeyError::storage(&e, doc)
}

fn input_error(e: InputError, doc: &'static str) -> KeyError {
    match e {
        InputError::Parse => KeyError::new(400, "Problems parsing JSON", doc),
        InputError::Invalid(m) => KeyError::new(422, format!("Invalid request.\n\n{m}"), doc),
    }
}

fn pager(q: &HashMap<String, String>) -> Paginator {
    Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str))
}

/// A paginated JSON array with its `Link` header.
fn page_response<T: Serialize>(items: &[T], mut p: Paginator, total: u64, url: String, raw_query: Option<&str>) -> Response {
    p.collection_size = Some(total);
    let mut res = json_response(StatusCode::OK, &items);
    let mut links = LinkCollection::new(url, raw_query);
    p.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `find_user!`: an unknown or non-numeric id is a 404.
async fn find_user<B: KeysBackend>(b: &B, id: &str, doc: &'static str) -> Result<u64, KeyError> {
    let id: u64 = id.parse().map_err(|_| KeyError::status(404, doc))?;
    match b.ports().users().account(id).await.map_err(storage(doc))? {
        Some(a) => Ok(a.id),
        None => Err(KeyError::status(404, doc)),
    }
}

fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

// ---------------------------------------------------------------- SSH keys

/// GET /user/keys (13-23).
pub async fn list_keys<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::LIST_KEYS;
    run(&*b, Some(KeyKind::Ssh.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::Ssh, Need::Read, d)?;
        let p = pager(&q);
        let page = b.ports().public_keys().list_for_user(user, false, p.offset(), p.per_page).await.map_err(storage(d))?;
        let base = &b.config().api.api_base;
        let items: Vec<_> = page.items.iter().map(|k| json::public_key(base, k)).collect();
        Ok(page_response(&items, p, page.total, format!("{base}/user/keys"), raw.as_deref()))
    })
    .await
}

/// GET /user/keys/:key_id (26-38): another user's key is a 404.
pub async fn get_key<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(key_id): Path<String>,
) -> Response {
    let d = doc::GET_KEY;
    run(&*b, Some(KeyKind::Ssh.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let key = b.ports().public_keys().get_for_user(user, input::int_id(&key_id)).await.map_err(storage(d))?;
        let key = key.ok_or_else(|| KeyError::status(404, d))?;
        credential(&*b, &c, user, KeyKind::Ssh, Need::Read, d)?;
        Ok(json_response(StatusCode::OK, &json::public_key(&b.config().api.api_base, &key)))
    })
    .await
}

/// POST /user/keys (41-86).
pub async fn create_key<B: KeysBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, body: Bytes) -> Response {
    let d = doc::CREATE_KEY;
    run(&*b, Some(KeyKind::Ssh.accepted_scopes(Need::Write)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::Ssh, Need::Write, d)?;
        if b.managed_by_identity_provider(user, KeyKind::Ssh) {
            return Err(ldap_denied(&*b, format!("SSH keys must be added in the {} Identity Provider", b.config().auth_name)));
        }
        let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
        if BLOCKED_USER_AGENTS.iter().any(|blocked| ua.contains(blocked)) {
            return Err(KeyError::new(403, "This application is not permitted to perform this operation.", d));
        }
        // receive_with_schema("user-key", "create", skip_validation: true)
        let data = input::object(input::parse(&body).map_err(|e| input_error(e, d))?);
        let new = NewSshKey {
            user_id: user,
            title: input::value_to_s(data.get("title")),
            key: input::value_to_s(data.get("key")),
            oauth_authorization_id: None,
        };
        match service::create_public_key(b.ports(), new, &b.config().rules, b.now()).await {
            Ok(k) => Ok(json_response(StatusCode::CREATED, &json::public_key(&b.config().api.api_base, &k))),
            Err(e) => Err(create_error(e, "PublicKey", d)),
        }
    })
    .await
}

fn create_error(e: CreateError, resource: &'static str, d: &'static str) -> KeyError {
    match e {
        CreateError::Invalid(errors) => KeyError::validation(resource, &errors, d),
        CreateError::AlreadyInUse => KeyError::new(422, "Validation failed: Key is already in use", d),
        CreateError::Blocklist => KeyError::status(500, d),
        CreateError::Storage(s) => KeyError::storage(&s, d),
    }
}

/// DELETE /user/keys/:key_id (89-115).
pub async fn delete_key<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(key_id): Path<String>,
    body: Bytes,
) -> Response {
    let d = doc::DELETE_KEY;
    run(&*b, Some(KeyKind::Ssh.accepted_scopes(Need::Admin)), async {
        input::parse(&body).map_err(|e| input_error(e, d))?;
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let key = b.ports().public_keys().get_for_user(user, input::int_id(&key_id)).await.map_err(storage(d))?;
        let key = key.ok_or_else(|| KeyError::status(404, d))?;
        credential(&*b, &c, user, KeyKind::Ssh, Need::Admin, d)?;
        if b.managed_by_identity_provider(user, KeyKind::Ssh) {
            return Err(ldap_denied(&*b, format!("SSH keys must be removed in the {} Identity Provider.", b.config().auth_name)));
        }
        b.ports().public_keys().delete(key.id).await.map_err(storage(d))?;
        Ok(no_content())
    })
    .await
}

/// GET /user/:user_id/keys (117-125): verified keys, public, simple form.
pub async fn user_keys<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::USER_KEYS;
    run(&*b, None, async {
        caller(&*b, &authed, &headers, d)?;
        let user = find_user(&*b, &user_id, d).await?;
        let p = pager(&q);
        let page = b.ports().public_keys().list_for_user(user, true, p.offset(), p.per_page).await.map_err(storage(d))?;
        let items: Vec<_> = page.items.iter().map(json::simple_public_key).collect();
        let url = format!("{}/user/{user_id}/keys", b.config().api.api_base);
        Ok(page_response(&items, p, page.total, url, raw.as_deref()))
    })
    .await
}

// ---------------------------------------------------------------- GPG keys

/// Serializes a key with each email's `verified` (`allowed_email?`).
async fn gpg_body<B: KeysBackend>(b: &B, key: &GpgKey, subkeys: &[GpgKey], d: &'static str) -> Result<json::GpgKeyBody, KeyError> {
    let users = b.ports().users();
    let primary = match key.primary_key_id {
        None => key.clone(),
        Some(pid) => b.ports().gpg_keys().get(pid).await.map_err(storage(d))?.map_or_else(|| key.clone(), |(p, _)| p),
    };
    let emails: Vec<&str> = key.emails.iter().map(|e| e.email.as_str()).collect();
    let facts = prefetch(users, &primary, &emails, b.config().email_verification_enabled).await.map_err(storage(d))?;
    Ok(json::gpg_key(key, subkeys, &|email| allowed_email(&primary, Some(email), &facts)))
}

async fn gpg_page<B: KeysBackend>(b: &B, page: Page<(GpgKey, Vec<GpgKey>)>, d: &'static str) -> Result<Vec<json::GpgKeyBody>, KeyError> {
    let mut out = Vec::with_capacity(page.items.len());
    for (k, subs) in &page.items {
        out.push(gpg_body(b, k, subs, d).await?);
    }
    Ok(out)
}

/// GET /user/gpg_keys (8-20).
pub async fn list_gpg<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::LIST_GPG;
    run(&*b, Some(KeyKind::Gpg.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::Gpg, Need::Read, d)?;
        let p = pager(&q);
        let page = b.ports().gpg_keys().list_primary_for_user(user, p.offset(), p.per_page).await.map_err(storage(d))?;
        let total = page.total;
        let items = gpg_page(&*b, page, d).await?;
        Ok(page_response(&items, p, total, format!("{}/user/gpg_keys", b.config().api.api_base), raw.as_deref()))
    })
    .await
}

/// `read_gpg_key` / `remove_gpg_key` ownership: a missing key or another
/// user's key is a 404 (users_access.rb:229-257).
async fn own_gpg<B: KeysBackend>(b: &B, user: u64, id: &str, d: &'static str) -> Result<(GpgKey, Vec<GpgKey>), KeyError> {
    match b.ports().gpg_keys().get(input::int_id(id)).await.map_err(storage(d))? {
        Some((k, subs)) if k.user_id == user => Ok((k, subs)),
        _ => Err(KeyError::status(404, d)),
    }
}

/// GET /user/gpg_keys/:gpg_key_id (23-35).
pub async fn get_gpg<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let d = doc::GET_GPG;
    run(&*b, Some(KeyKind::Gpg.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let (k, subs) = own_gpg(&*b, user, &id, d).await?;
        credential(&*b, &c, user, KeyKind::Gpg, Need::Read, d)?;
        Ok(json_response(StatusCode::OK, &gpg_body(&*b, &k, &subs, d).await?))
    })
    .await
}

/// POST /user/gpg_keys (38-68).
pub async fn create_gpg<B: KeysBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, body: Bytes) -> Response {
    let d = doc::CREATE_GPG;
    run(&*b, Some(KeyKind::Gpg.accepted_scopes(Need::Write)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::Gpg, Need::Write, d)?;
        if b.managed_by_identity_provider(user, KeyKind::Gpg) {
            return Err(ldap_denied(&*b, format!("GPG keys must be added in the {} Identity Provider", b.config().auth_name)));
        }
        let data = input::parse(&body).map_err(|e| input_error(e, d))?;
        let props = [Prop { name: "name", pattern: None }, Prop { name: "armored_public_key", pattern: None }];
        input::openapi(data.as_ref(), &props, &["armored_public_key"]).map_err(|e| input_error(e, d))?;
        let data = input::object(data);
        let armored = input::value_to_s(data.get("armored_public_key")).unwrap_or_default();
        let name = input::value_to_s(data.get("name")).unwrap_or_default();
        match service::create_gpg_key(b.ports(), user, &armored, &name, true, b.now()).await {
            Ok((k, subs)) => Ok(json_response(StatusCode::CREATED, &gpg_body(&*b, &k, &subs, d).await?)),
            Err(e) => Err(create_error(e, "GpgKey", doc::V3_GPG)),
        }
    })
    .await
}

/// DELETE /user/gpg_keys/:gpg_key_id (71-98).
pub async fn delete_gpg<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let d = doc::DELETE_GPG;
    run(&*b, Some(KeyKind::Gpg.accepted_scopes(Need::Admin)), async {
        let data = input::parse(&body).map_err(|e| input_error(e, d))?;
        input::gpg_delete_schema(data.as_ref()).map_err(|e| input_error(e, d))?;
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let (k, _) = own_gpg(&*b, user, &id, d).await?;
        credential(&*b, &c, user, KeyKind::Gpg, Need::Admin, d)?;
        if b.managed_by_identity_provider(user, KeyKind::Gpg) {
            return Err(ldap_denied(&*b, format!("GPG keys must be removed in the {} Identity Provider.", b.config().auth_name)));
        }
        if k.is_subkey() {
            return Err(KeyError::new(422, "Subkeys cannot be deleted directly. Delete the primary key instead.", doc::V3_GPG));
        }
        b.ports().gpg_keys().delete(k.id).await.map_err(storage(d))?;
        Ok(no_content())
    })
    .await
}

/// GET /user/:user_id/gpg_keys (100-110).
pub async fn user_gpg<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::USER_GPG;
    run(&*b, None, async {
        caller(&*b, &authed, &headers, d)?;
        let user = find_user(&*b, &user_id, d).await?;
        let p = pager(&q);
        let page = b.ports().gpg_keys().list_primary_for_user(user, p.offset(), p.per_page).await.map_err(storage(d))?;
        let total = page.total;
        let items = gpg_page(&*b, page, d).await?;
        let url = format!("{}/user/{user_id}/gpg_keys", b.config().api.api_base);
        Ok(page_response(&items, p, total, url, raw.as_deref()))
    })
    .await
}

// ------------------------------------------------------------ signing keys

/// GET /user/ssh_signing_keys (8-18).
pub async fn list_signing<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::LIST_SIGNING;
    run(&*b, Some(KeyKind::SshSigning.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::SshSigning, Need::Read, d)?;
        let p = pager(&q);
        let page = b.ports().signing_keys().list_for_user(user, p.offset(), p.per_page).await.map_err(storage(d))?;
        let items: Vec<_> = page.items.iter().map(json::signing_key).collect();
        let url = format!("{}/user/ssh_signing_keys", b.config().api.api_base);
        Ok(page_response(&items, p, page.total, url, raw.as_deref()))
    })
    .await
}

/// GET /user/ssh_signing_keys/:ssh_signing_key_id (21-31).
pub async fn get_signing<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let d = doc::GET_SIGNING;
    run(&*b, Some(KeyKind::SshSigning.accepted_scopes(Need::Read)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let key = b.ports().signing_keys().get_for_user(user, input::int_id(&id)).await.map_err(storage(d))?;
        let key = key.ok_or_else(|| KeyError::status(404, d))?;
        credential(&*b, &c, user, KeyKind::SshSigning, Need::Read, d)?;
        Ok(json_response(StatusCode::OK, &json::signing_key(&key)))
    })
    .await
}

/// POST /user/ssh_signing_keys (34-55).
pub async fn create_signing<B: KeysBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, body: Bytes) -> Response {
    let d = doc::CREATE_SIGNING;
    run(&*b, Some(KeyKind::SshSigning.accepted_scopes(Need::Write)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        credential(&*b, &c, user, KeyKind::SshSigning, Need::Write, d)?;
        let data = input::parse(&body).map_err(|e| input_error(e, d))?;
        let props = [
            Prop { name: "title", pattern: None },
            Prop { name: "key", pattern: Some((input::SIGNING_KEY_PATTERN, input::signing_key_pattern)) },
        ];
        input::openapi(data.as_ref(), &props, &["key"]).map_err(|e| input_error(e, d))?;
        let data = input::object(data);
        let new = NewSshKey {
            user_id: user,
            title: input::value_to_s(data.get("title")),
            key: input::value_to_s(data.get("key")),
            oauth_authorization_id: None,
        };
        match service::create_signing_key(b.ports(), new, &b.config().rules, b.now()).await {
            Ok(k) => Ok(json_response(StatusCode::CREATED, &json::signing_key(&k))),
            Err(e) => Err(create_error(e, "GitSigningSshPublicKey", d)),
        }
    })
    .await
}

/// DELETE /user/ssh_signing_keys/:ssh_signing_key_id (58-68).
pub async fn delete_signing<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let d = doc::DELETE_SIGNING;
    run(&*b, Some(KeyKind::SshSigning.accepted_scopes(Need::Admin)), async {
        let c = caller(&*b, &authed, &headers, d)?;
        let user = current_user(&c, d)?;
        let key = b.ports().signing_keys().get_for_user(user, input::int_id(&id)).await.map_err(storage(d))?;
        let key = key.ok_or_else(|| KeyError::status(404, d))?;
        credential(&*b, &c, user, KeyKind::SshSigning, Need::Admin, d)?;
        b.ports().signing_keys().delete(key.id).await.map_err(storage(d))?;
        Ok(no_content())
    })
    .await
}

/// GET /user/:user_id/ssh_signing_keys (70-80).
pub async fn user_signing<B: KeysBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let d = doc::USER_SIGNING;
    run(&*b, None, async {
        caller(&*b, &authed, &headers, d)?;
        let user = find_user(&*b, &user_id, d).await?;
        let p = pager(&q);
        let page = b.ports().signing_keys().list_for_user(user, p.offset(), p.per_page).await.map_err(storage(d))?;
        let items: Vec<_> = page.items.iter().map(json::signing_key).collect();
        let url = format!("{}/user/{user_id}/ssh_signing_keys", b.config().api.api_base);
        Ok(page_response(&items, p, page.total, url, raw.as_deref()))
    })
    .await
}
