//! Request steps shared by every LFS route, the batch API and the basic
//! transfer routes. Citations are `app/api/lfs.rb` unless stated otherwise.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::response::default_message;
use gitvault_api::shared::time::xmlschema;
use gitvault_blobs::{is_sha256_hex, BlobError, BlobStore, Namespace, PutOptions};
use gitvault_core::auth::{Action, AuthError, Authenticator, Authorizer, Decision, Principal};
use gitvault_git_http::access::{self, Credentials, Failure};

use crate::body::BodySource;
use crate::schema::{batch_request_errors, ruby_inspect, to_sentence};
use crate::store::{LfsObject, LfsObjectStore, ObjectState};
use crate::token::{self, Operation, SshBatchToken};
use crate::{LfsBackend, LfsQuota, LfsRepo, Sku, BATCH_LIMIT, LFS_MEDIA_TYPE};

/// `LFS_NEED_PUSH` (`lfs.rb:417`).
pub const LFS_NEED_PUSH: &str = "You need Push access to upload Git LFS objects.";
/// `LFS_DISABLED` (`lfs.rb:418`).
pub const LFS_DISABLED: &str = "Git LFS is disabled for this repository.";
/// `LFS_DISABLED_GLOBAL` (`lfs.rb:419`).
pub const LFS_DISABLED_GLOBAL: &str = "Git LFS is disabled for your instance.";
/// `ensure_budget_remaining!` (`lfs.rb:559`).
pub const BUDGET_EXCEEDED: &str =
    "This repository exceeded its LFS budget. The account responsible for the budget should increase it to restore access.";
pub const OBJECT_MISSING: &str = "Object does not exist on the server";

// ------------------------------------------------------------- errors

/// `deliver_error` with the LFS overrides (`lfs.rb:404`): the legacy error
/// body, served as the LFS media type, with `LFS-Authenticate` on a 401.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsError {
    pub status: StatusCode,
    pub message: String,
}

impl LfsError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status: StatusCode::from_u16(status).expect("valid status"), message: message.into() }
    }

    /// The legacy default message for the status.
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }

    pub fn render(&self, documentation_url: &str) -> Response {
        #[derive(Serialize)]
        struct ErrorBody<'a> {
            message: &'a str,
            documentation_url: &'a str,
            status: String,
        }
        let body = ErrorBody { message: &self.message, documentation_url, status: self.status.as_u16().to_string() };
        let mut res = lfs_json(self.status, &body);
        if self.status == StatusCode::UNAUTHORIZED {
            res.headers_mut().insert("lfs-authenticate", HeaderValue::from_static(access::CHALLENGE));
        }
        res
    }
}

pub(crate) type R<T = Response> = Result<T, LfsError>;

pub(crate) fn lfs_json<T: Serialize>(status: StatusCode, body: &T) -> Response {
    let bytes = serde_json::to_vec(body).expect("bodies serialize");
    let mut res = (status, bytes).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/vnd.git-lfs+json; charset=utf-8"));
    res
}

pub(crate) async fn run<B: LfsBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(&b.settings().documentation_url),
    }
}

fn storage<E>(_: E) -> LfsError {
    LfsError::status(500)
}

// ------------------------------------------------------------- authentication

/// Who is calling.
pub(crate) struct Login {
    pub principal: Principal,
    /// `request_credentials_present?` (`lfs.rb:400`).
    pub credentials_present: bool,
    /// A `RemoteAuth` token, checked by the transfer routes.
    pub remote_token: Option<String>,
}

impl Login {
    pub fn logged_in(&self) -> bool {
        !matches!(self.principal, Principal::Anonymous)
    }
}

/// `reject_for_bad_credentials!` (`lfs.rb:388`): 403 when credentials were
/// sent, 401 otherwise.
fn bad_credentials(present: bool) -> LfsError {
    if present {
        LfsError::new(403, "Bad credentials")
    } else {
        LfsError::status(401)
    }
}

fn auth_error(e: AuthError) -> LfsError {
    match e {
        AuthError::BadCredentials => bad_credentials(true),
        AuthError::Unavailable => LfsError::status(503),
    }
}

/// `login_from_api_auth` / `login_from_remote_auth` (`lfs.rb:69`): Basic with
/// a token (the git host's parser), a `token`/`Bearer` header, or a
/// `RemoteAuth` transfer token. Password authentication is not supported.
pub(crate) fn login<B: LfsBackend>(b: &B, headers: &HeaderMap) -> R<Login> {
    let Some(raw) = headers.get(header::AUTHORIZATION) else {
        return Ok(Login { principal: Principal::Anonymous, credentials_present: false, remote_token: None });
    };
    let raw = raw.to_str().map_err(|_| bad_credentials(true))?;
    let (scheme, rest) = raw.split_once(' ').unwrap_or((raw, ""));
    let rest = rest.trim();
    let principal = if scheme.eq_ignore_ascii_case("remoteauth") {
        return Ok(Login { principal: Principal::Anonymous, credentials_present: true, remote_token: Some(rest.to_owned()) });
    } else if scheme.eq_ignore_ascii_case("basic") {
        let creds = access::parse_credentials(headers);
        if creds == Credentials::None {
            return Err(bad_credentials(true));
        }
        access::authenticate(b.authn(), &creds).map_err(|f| match f {
            Failure::Unavailable => LfsError::status(503),
            _ => bad_credentials(true),
        })?
    } else if ["token", "bearer"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) && !rest.is_empty() {
        b.authn().authenticate(Some(rest)).map_err(auth_error)?
    } else {
        return Err(bad_credentials(true));
    };
    Ok(Login { principal, credentials_present: true, remote_token: None })
}

/// A `RemoteAuth` token on the batch endpoint must be an SSH batch token
/// (from `git-lfs-authenticate`) for this repository and operation; it
/// becomes the key owner's principal, and the batch access rules apply to
/// that principal as to any other caller.
async fn ssh_login<B: LfsBackend>(b: &B, login: Login, owner: &str, name: &str, upload: bool) -> R<Login> {
    let Some(t) = &login.remote_token else { return Ok(login) };
    let repo = current_repository(b, &Method::POST, owner, name, true).await?;
    let subject = SshBatchToken::verify(&b.settings().token_secret, t, repo.id(), upload, b.now())
        .ok_or_else(|| bad_credentials(true))?;
    let principal = b.ssh_principal(subject).await.ok_or_else(|| bad_credentials(true))?;
    Ok(Login { principal, credentials_present: true, remote_token: None })
}

// ------------------------------------------------------------- access

/// `get_media_blob` or `create_media_blob`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Create,
}

/// What a route requires: the access, whether the LFS `Accept` type is
/// required (the basic transfer requests do not send it), and the 403
/// message for a caller who can read but not push.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rule {
    pub access: Access,
    pub check_accept: bool,
    pub need_push: &'static str,
}

impl Rule {
    pub fn new(access: Access, need_push: &'static str) -> Self {
        Self { access, check_accept: true, need_push }
    }
}

/// `MEDIA_MIME_TYPES & medias` (`lfs.rb:364`).
pub(crate) fn accepts_lfs(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|m| m.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case(LFS_MEDIA_TYPE))
}

/// `current_repository` (`lfs.rb:362`): the repository, with the LFS
/// statuses for a missing (`missing_repository_status_code`, `:395`) or
/// disabled one.
pub(crate) async fn current_repository<B: LfsBackend>(
    b: &B,
    method: &Method,
    owner: &str,
    name: &str,
    credentials_present: bool,
) -> R<LfsRepo> {
    let repo = b.resolve(owner, name).await.ok_or_else(|| bad_credentials(credentials_present))?;
    if repo.disabled {
        return Err(LfsError::status(if method == Method::GET { 410 } else { 403 }));
    }
    Ok(repo)
}

fn decide<B: LfsBackend>(b: &B, p: &Principal, action: Action, repo: &LfsRepo) -> bool {
    b.authz().decide(p, action, repo.id()) == Decision::Allow
}

/// `control_access` (`lfs.rb:421`) then `deliver_authorization_error!`
/// (`app/platform/authorization.rb:423`): anonymous callers without
/// credentials are challenged (401), a push denied to someone who can see
/// the repository is a 403 with `need_push`, anything else a 404; then the
/// global and per-repository LFS switches.
pub(crate) async fn control_access<B: LfsBackend>(
    b: &B,
    headers: &HeaderMap,
    method: &Method,
    login: &Login,
    owner: &str,
    name: &str,
    rule: Rule,
) -> R<LfsRepo> {
    let Rule { access, check_accept, need_push } = rule;
    if check_accept && !accepts_lfs(headers) {
        return Err(LfsError::new(406, "Not Acceptable"));
    }
    if login.remote_token.is_some() {
        return Err(bad_credentials(true));
    }
    let repo = current_repository(b, method, owner, name, login.credentials_present).await?;
    let p = &login.principal;
    let mut forbidden = None;
    if login.logged_in() && access == Access::Create && (repo.repo.public || decide(b, p, Action::ReadRefs, &repo)) {
        forbidden = Some(need_push);
    }
    let allowed = match access {
        Access::Read => repo.repo.public || decide(b, p, Action::ReadRefs, &repo),
        Access::Create => decide(b, p, Action::WriteRef, &repo),
    };
    if !allowed {
        return Err(if !login.credentials_present && !login.logged_in() {
            LfsError::status(401)
        } else if let Some(m) = forbidden {
            LfsError::new(403, m)
        } else {
            LfsError::status(404)
        });
    }
    lfs_switches(b, &repo)?;
    Ok(repo)
}

fn lfs_switches<B: LfsBackend>(b: &B, repo: &LfsRepo) -> R<()> {
    if !b.settings().enabled {
        return Err(LfsError::new(403, LFS_DISABLED_GLOBAL));
    }
    if !repo.lfs_enabled {
        return Err(LfsError::new(403, LFS_DISABLED));
    }
    Ok(())
}

// ------------------------------------------------------------- ping

/// `GET /lfs/:owner/:repo/_ping` (`lfs.rb:304`).
pub async fn ping() -> &'static str {
    "ok"
}

// ------------------------------------------------------------- batch

#[derive(Serialize)]
struct AuthHeader {
    #[serde(rename = "Authorization")]
    authorization: String,
}

#[derive(Serialize)]
struct VerifyHeader {
    #[serde(rename = "Authorization")]
    authorization: String,
    #[serde(rename = "Accept")]
    accept: &'static str,
}

#[derive(Serialize)]
struct Link {
    href: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<AuthHeader>,
    expires_at: String,
    expires_in: u64,
}

#[derive(Serialize)]
struct VerifyLink {
    href: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<VerifyHeader>,
}

#[derive(Serialize, Default)]
struct Actions {
    #[serde(skip_serializing_if = "Option::is_none")]
    download: Option<Link>,
    #[serde(skip_serializing_if = "Option::is_none")]
    upload: Option<Link>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verify: Option<VerifyLink>,
}

#[derive(Serialize)]
struct ObjError {
    code: u16,
    message: String,
}

/// One object of the response: `{oid, size}` plus `error` or `actions`
/// (`encode_batch`, `lfs.rb:207`).
#[derive(Serialize)]
struct BatchObject {
    oid: String,
    size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ObjError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions: Option<Actions>,
}

#[derive(Serialize)]
struct BatchResponse {
    objects: Vec<BatchObject>,
}

/// `receive(Hash, required: false)` (`app/api/app/input_dependency.rb:161`).
fn receive_hash(raw: &[u8]) -> R<Map<String, Value>> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(raw) {
        Err(_) => Err(LfsError::new(400, "Problems parsing JSON")),
        Ok(Value::Object(m)) => Ok(m),
        Ok(Value::Null | Value::Bool(false)) => Ok(Map::new()),
        Ok(_) => Err(LfsError::new(400, "Body should be a JSON object")),
    }
}

fn object_href(b: &impl LfsBackend, repo: &LfsRepo, oid: &str) -> String {
    format!("{}/{}/{}.git/info/lfs/objects/{oid}", b.settings().server_url, repo.repo.info.owner_login, repo.repo.info.name)
}

struct Minted {
    expires_at: i64,
    ttl: u64,
}

impl Minted {
    fn link<B: LfsBackend>(&self, b: &B, repo: &LfsRepo, actor: Option<u64>, op: Operation, oid: &str) -> Link {
        Link {
            href: object_href(b, repo, oid),
            header: token::issue(&b.settings().token_secret, actor, repo.id(), op, oid, self.expires_at)
                .map(|t| AuthHeader { authorization: format!("RemoteAuth {t}") }),
            expires_at: xmlschema(self.expires_at.max(0)),
            expires_in: self.ttl,
        }
    }
}

/// `parse_objects` (`lfs.rb:197`): `oid` must not be blank; `size.to_i`.
fn parse_objects(objs: &[Value]) -> R<Vec<(String, i64)>> {
    objs.iter()
        .map(|o| {
            let oid = o.get("oid").and_then(Value::as_str).unwrap_or("");
            if oid.trim().is_empty() {
                return Err(LfsError::validation("Invalid OID in payload"));
            }
            let size = match o.get("size") {
                Some(Value::Number(n)) => n.as_i64().unwrap_or_else(|| n.as_f64().map(|f| f as i64).unwrap_or(0)),
                _ => 0,
            };
            Ok((oid.to_owned(), size))
        })
        .collect()
}

impl LfsError {
    fn validation(message: impl Into<String>) -> Self {
        Self::new(422, message)
    }
}

/// `Media::Blob#oid_is_non_empty_sha256` and the size numericality
/// (`media/blob.rb:1024`, `:56`), as `errors.full_messages`.
fn object_errors(oid: &str, size: i64, max: u64) -> Vec<String> {
    let mut errs = Vec::new();
    if oid.trim().is_empty() {
        errs.push("Oid is required".to_owned());
    } else if oid == "0".repeat(64) || !is_sha256_hex(oid) {
        errs.push("Oid is invalid".to_owned());
    }
    if size <= -1 {
        errs.push("Size must be greater than -1".to_owned());
    } else if size as u64 > max {
        errs.push(format!("Size must be less than or equal to {max}"));
    }
    errs
}

/// `POST /lfs/:owner/:repo/objects/batch` (`lfs.rb:75`).
pub async fn batch<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        // attempt_login (:52): the body first, then credentials.
        let data = receive_hash(&body)?;
        let login = login(&*b, &headers)?;
        let errs = batch_request_errors(&data);
        if !errs.is_empty() {
            return Err(LfsError::validation(format!("JSON Validation errors in request: {}", to_sentence(&errs))));
        }
        let operation = data.get("operation").cloned().unwrap_or(Value::Null);
        let upload = match operation.as_str() {
            Some("upload") => true,
            Some("download") => false,
            _ => return Err(LfsError::validation(format!("Invalid operation: {}", ruby_inspect(&operation)))),
        };
        let login = ssh_login(&*b, login, &owner, &name, upload).await?;
        let access = if upload { Access::Create } else { Access::Read };
        let repo =
            control_access(&*b, &headers, &Method::POST, &login, &owner, &name, Rule::new(access, LFS_NEED_PUSH)).await?;
        let actor = login.principal.actor_id();
        let sku = if upload { Sku::Storage } else { Sku::Bandwidth };
        if b.quota().budget_exceeded(sku, repo.id(), actor).await {
            return Err(LfsError::new(403, BUDGET_EXCEEDED));
        }
        let objs = data.get("objects").and_then(Value::as_array).cloned().unwrap_or_default();
        if objs.is_empty() {
            return Err(LfsError::validation("No objects specified."));
        }
        if objs.len() > BATCH_LIMIT {
            return Err(LfsError::new(413, format!("More than {BATCH_LIMIT} objects specified.")));
        }
        let objects = parse_objects(&objs)?;
        let oids: Vec<String> = objects.iter().map(|(o, _)| o.to_ascii_lowercase()).collect();
        let ttl = b.settings().action_ttl;
        let minted = Minted { expires_at: b.now() + ttl as i64, ttl };
        let out = if upload {
            encode_upload(&*b, &repo, actor, &objects, &oids, &minted).await?
        } else {
            encode_download(&*b, &repo, actor, &objects, &oids, &minted).await?
        };
        Ok(lfs_json(StatusCode::OK, &BatchResponse { objects: out }))
    })
    .await
}

fn find<'a>(rows: &'a [LfsObject], oid: &str) -> Option<&'a LfsObject> {
    rows.iter().find(|r| r.oid.eq_ignore_ascii_case(oid))
}

/// `encode_download_batch` (`lfs.rb:110`).
async fn encode_download<B: LfsBackend>(
    b: &B,
    repo: &LfsRepo,
    actor: Option<u64>,
    objects: &[(String, i64)],
    oids: &[String],
    minted: &Minted,
) -> R<Vec<BatchObject>> {
    let rows = b.objects().fetch_all(repo.network_id, oids).await.map_err(storage)?;
    Ok(objects
        .iter()
        .map(|(oid, size)| {
            let mut o = BatchObject { oid: oid.clone(), size: *size, error: None, actions: None };
            match find(&rows, oid) {
                Some(row) if row.size as i64 != *size => {
                    o.error = Some(ObjError { code: 422, message: format!("Object {oid} is not {size} bytes") });
                }
                Some(row) if row.state == ObjectState::Archived => {
                    o.error = Some(ObjError { code: 410, message: OBJECT_MISSING.into() });
                }
                Some(row) if row.state == ObjectState::Verified => {
                    o.actions = Some(Actions {
                        download: Some(minted.link(b, repo, actor, Operation::Download, oid)),
                        ..Default::default()
                    });
                }
                _ => o.error = Some(ObjError { code: 404, message: OBJECT_MISSING.into() }),
            }
            o
        })
        .collect())
}

/// `encode_upload_batch` (`lfs.rb:145`) over `Media::Blob.init_all`
/// (`media/blob.rb:633`).
async fn encode_upload<B: LfsBackend>(
    b: &B,
    repo: &LfsRepo,
    actor: Option<u64>,
    objects: &[(String, i64)],
    oids: &[String],
    minted: &Minted,
) -> R<Vec<BatchObject>> {
    let max = b.quota().max_blob_size(repo.id());
    let existing = b.objects().fetch_all(repo.network_id, oids).await.map_err(storage)?;
    let mut errors: Vec<Vec<String>> = Vec::with_capacity(objects.len());
    let mut new_rows = Vec::new();
    for (oid, size) in objects {
        match find(&existing, oid) {
            Some(row) if matches!(row.state, ObjectState::Verified | ObjectState::Archived) => {
                errors.push(if row.size as i64 != *size { vec!["Size cannot change".into()] } else { Vec::new() });
            }
            row => {
                // Existing `saved` rows are not new records: the size limit is
                // the largest possible (`max_blob_size`, `:1046`).
                let limit = if row.is_some() { crate::MAX_ASSET_SIZE } else { max };
                let errs = object_errors(oid, *size, limit);
                if errs.is_empty() {
                    new_rows.push(LfsObject {
                        network_id: repo.network_id,
                        oid: oid.to_ascii_lowercase(),
                        size: *size as u64,
                        state: ObjectState::Saved,
                        pusher_id: actor,
                        originating_repo: repo.id(),
                    });
                }
                errors.push(errs);
            }
        }
    }
    if !new_rows.is_empty() {
        b.objects().save_all(new_rows).await.map_err(storage)?;
    }
    let verify_href = |oid: &str| format!("{}/verify", object_href(b, repo, oid));
    Ok(objects
        .iter()
        .zip(errors)
        .map(|((oid, size), errs)| {
            let mut o = BatchObject { oid: oid.clone(), size: *size, error: None, actions: None };
            if !errs.is_empty() {
                o.error = Some(ObjError { code: 422, message: to_sentence(&errs) });
            } else if find(&existing, oid).is_some_and(|r| r.state == ObjectState::Verified) {
                // Already stored: nothing to do.
            } else {
                let verify_token =
                    token::issue(&b.settings().token_secret, actor, repo.id(), Operation::Verify, oid, minted.expires_at);
                o.actions = Some(Actions {
                    upload: Some(minted.link(b, repo, actor, Operation::Upload, oid)),
                    verify: Some(VerifyLink {
                        href: verify_href(oid),
                        header: verify_token.map(|t| VerifyHeader {
                            authorization: format!("RemoteAuth {t}"),
                            accept: LFS_MEDIA_TYPE,
                        }),
                    }),
                    ..Default::default()
                });
            }
            o
        })
        .collect())
}

// ------------------------------------------------------------- transfer

/// Access for a transfer route: a `RemoteAuth` token for exactly this
/// repository, operation and oid, or ordinary credentials with the batch
/// access rules. Returns the repository and the acting user.
async fn transfer_access<B: LfsBackend>(
    b: &B,
    headers: &HeaderMap,
    method: &Method,
    owner: &str,
    name: &str,
    oid: &str,
    op: Operation,
) -> R<(LfsRepo, Option<u64>)> {
    if !is_sha256_hex(oid) {
        return Err(LfsError::status(404));
    }
    let login = login(b, headers)?;
    if let Some(t) = &login.remote_token {
        let repo = current_repository(b, method, owner, name, true).await?;
        let grant = token::verify(&b.settings().token_secret, t, repo.id(), op, oid, b.now())
            .ok_or_else(|| bad_credentials(true))?;
        lfs_switches(b, &repo)?;
        return Ok((repo, grant.actor_id));
    }
    let access = if op == Operation::Download { Access::Read } else { Access::Create };
    let repo =
        control_access(b, headers, method, &login, owner, name, Rule { check_accept: op == Operation::Verify, ..Rule::new(access, LFS_NEED_PUSH) })
            .await?;
    Ok((repo, login.principal.actor_id()))
}

async fn object_row<B: LfsBackend>(b: &B, repo: &LfsRepo, oid: &str) -> R<Option<LfsObject>> {
    let oids = [oid.to_ascii_lowercase()];
    Ok(b.objects().fetch_all(repo.network_id, &oids).await.map_err(storage)?.into_iter().next())
}

/// Basic transfer upload: `PUT .../objects/{oid}`. The object must have
/// been announced by a batch upload; the body must hash to the oid and have
/// the announced size. Then the object is verified.
pub async fn upload<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, oid)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    run(&*b, async {
        let (repo, _) = transfer_access(&*b, &headers, &Method::PUT, &owner, &name, &oid, Operation::Upload).await?;
        let row = object_row(&*b, &repo, &oid).await?.ok_or_else(|| LfsError::new(404, OBJECT_MISSING))?;
        if row.state == ObjectState::Verified {
            return Ok(StatusCode::OK.into_response());
        }
        let opts = PutOptions { max_size: row.size, expected_size: Some(row.size), expected_oid: Some(row.oid.clone()) };
        match b.blobs().put(Namespace::Lfs, BodySource(body), opts).await {
            Ok(_) => {}
            Err(BlobError::SizeMismatch { .. } | BlobError::TooLarge { .. }) => {
                return Err(LfsError::validation(format!("Object {oid} is not {} bytes", row.size)))
            }
            Err(BlobError::DigestMismatch { .. }) => {
                return Err(LfsError::validation(format!("Object {oid} does not match its content")))
            }
            Err(BlobError::Source(_)) => return Err(LfsError::status(400)),
            Err(e) => return Err(storage(e)),
        }
        b.objects().mark_verified(repo.network_id, &row.oid).await.map_err(storage)?;
        Ok(StatusCode::OK.into_response())
    })
    .await
}

/// Basic transfer download: `GET .../objects/{oid}`.
pub async fn download<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, oid)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    run(&*b, async {
        let (repo, _) = transfer_access(&*b, &headers, &Method::GET, &owner, &name, &oid, Operation::Download).await?;
        let row = object_row(&*b, &repo, &oid).await?;
        match row.as_ref().map(|r| r.state) {
            Some(ObjectState::Verified) => {}
            Some(ObjectState::Archived) => return Err(LfsError::new(410, OBJECT_MISSING)),
            _ => return Err(LfsError::new(404, OBJECT_MISSING)),
        }
        let blob = b
            .blobs()
            .open(Namespace::Lfs, &oid)
            .await
            .map_err(storage)?
            .ok_or_else(|| LfsError::new(404, OBJECT_MISSING))?;
        let mut res = Response::new(Body::from_stream(blob.body));
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        res.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(blob.size));
        Ok(res)
    })
    .await
}

/// The verify action: `POST .../objects/{oid}/verify` with `{oid, size}`
/// (`confirm`, `lfs.rb:265`): 404 without a row, 200 when the stored object
/// has the size, 422 otherwise.
pub async fn verify<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, oid)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let (repo, _) = transfer_access(&*b, &headers, &Method::POST, &owner, &name, &oid, Operation::Verify).await?;
        let data = receive_hash(&body)?;
        let row = object_row(&*b, &repo, &oid).await?.ok_or_else(|| LfsError::status(404))?;
        if let Some(size) = data.get("size").and_then(Value::as_u64) {
            if size != row.size {
                return Err(LfsError::validation(format!("Object {oid} is not {size} bytes")));
            }
        }
        if row.state == ObjectState::Verified {
            return Ok(StatusCode::OK.into_response());
        }
        match b.blobs().stat(Namespace::Lfs, &row.oid).await.map_err(storage)? {
            Some(n) if n == row.size => {
                b.objects().mark_verified(repo.network_id, &row.oid).await.map_err(storage)?;
                Ok(StatusCode::OK.into_response())
            }
            _ => Err(LfsError::status(422)),
        }
    })
    .await
}
