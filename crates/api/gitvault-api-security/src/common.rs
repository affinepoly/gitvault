//! Request steps shared by the security handlers.

use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::node_id::node_id;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::shared::web_base_from_api;
use gitvault_core::auth::{CredentialKind, Principal};
use gitvault_core::RepoId;
use gitvault_security::permissions::SecurityActor;
use gitvault_security::SecurityError;

use crate::access::{has_user_layer, org_user_allows, user_allows, Perm, Verdict};
use crate::model::{SecurityOrg, SecurityRepo, SimpleUser};
use crate::ports::{OrgActor, SecurityAuthz, SecurityDirectory};
use crate::SecurityBackend;

pub type Result<T> = std::result::Result<T, ApiError>;

/// Renders the handler's outcome with the deployment's docs base.
pub fn finish<B: SecurityBackend>(b: &B, r: Result<Response>) -> Response {
    match r {
        Ok(res) => res,
        Err(e) => e.render(b.config()),
    }
}

pub fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

pub fn ok_json<T: Serialize>(body: &T) -> Response {
    json_response(StatusCode::OK, body)
}

/// Port failures. `unavailable` is the area's 503 message.
pub fn port_error(e: SecurityError, unavailable: &str) -> ApiError {
    match e {
        SecurityError::Api(e) => ApiError::new(e.status, e.message),
        SecurityError::NotFound => ApiError::not_found(),
        SecurityError::InvalidReason(r) => ApiError::new(400, format!("Invalid reason: {r:?}")),
        SecurityError::Unavailable => ApiError::new(503, unavailable),
    }
}

pub fn domain_error(e: gitvault_security::ApiError) -> ApiError {
    ApiError::new(e.status, e.message)
}

// ------------------------------------------------------------ callers

/// The caller as seen by one repository.
pub struct RepoCaller {
    pub principal: Principal,
    pub actor: SecurityActor,
}

impl RepoCaller {
    pub fn user_id(&self) -> u64 {
        self.principal.actor_id().unwrap_or(0)
    }
}

pub fn authenticate<B: SecurityBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal> {
    principal(auth, b.authn(), headers)
}

/// `find_repo!`: an unknown or malformed id is a 404.
pub async fn find_repo<B: SecurityBackend>(b: &B, id: &str) -> Result<SecurityRepo> {
    let repo_id = id.parse::<u64>().ok().and_then(RepoId::new).ok_or_else(ApiError::not_found)?;
    b.directory()
        .repo(repo_id)
        .await
        .map_err(|e| port_error(e, "Service unavailable"))?
        .ok_or_else(ApiError::not_found)
}

pub async fn find_org<B: SecurityBackend>(b: &B, id: &str) -> Result<SecurityOrg> {
    let org_id = id.parse::<u64>().map_err(|_| ApiError::not_found())?;
    b.directory()
        .org(org_id)
        .await
        .map_err(|e| port_error(e, "Service unavailable"))?
        .ok_or_else(ApiError::not_found)
}

pub async fn repo_caller<B: SecurityBackend>(b: &B, p: Principal, repo: &SecurityRepo) -> Result<RepoCaller> {
    let actor = match &p {
        Principal::Anonymous => SecurityActor { org_owned: repo.owner_is_org, ..SecurityActor::default() },
        Principal::Installation { bot_id, .. } => {
            SecurityActor { user: *bot_id, is_bot: true, org_owned: repo.owner_is_org, ..SecurityActor::default() }
        }
        Principal::Actor { id, .. } => {
            b.authz().actor(*id, repo).await.map_err(|e| port_error(e, "Service unavailable"))?
        }
    };
    Ok(RepoCaller { principal: p, actor })
}

/// User layer AND credential layer for a repository ability.
pub fn verdict<B: SecurityBackend>(b: &B, c: &RepoCaller, repo: &SecurityRepo, perm: Perm) -> Verdict {
    let granular = c.principal.grant().is_some_and(|g| matches!(g.kind(), CredentialKind::FineGrainedToken | CredentialKind::App));
    if has_user_layer(&c.principal) && !user_allows(&c.actor, repo, perm, granular) {
        return Verdict::Deny;
    }
    match c.principal.grant() {
        None if has_user_layer(&c.principal) => Verdict::Allow,
        None => Verdict::Deny,
        Some(g) if b.authz().credential_permits(g, perm, Some(&repo.repo_facts())) => Verdict::Allow,
        Some(g) => {
            // A credential that cannot even read the repository hides it.
            if perm != Perm::ReadRepo
                && b.authz().credential_permits(g, Perm::ReadRepo, Some(&repo.repo_facts()))
            {
                Verdict::DenyCredential(g.kind())
            } else {
                Verdict::Deny
            }
        }
    }
}

/// `control_access` without `forbid`: a denied user is a 404, a denied
/// credential a 403 with its message.
pub fn control_access<B: SecurityBackend>(b: &B, c: &RepoCaller, repo: &SecurityRepo, perm: Perm) -> Result<()> {
    match verdict(b, c, repo, perm) {
        Verdict::Allow => Ok(()),
        Verdict::Deny => Err(ApiError::not_found()),
        Verdict::DenyCredential(kind) => Err(ApiError::new(403, kind.forbidden_message())),
    }
}

/// `control_access ..., forbid: true, forbid_message:` on a repository the
/// caller can read: any denial is a 403 with the endpoint's message.
pub fn control_access_forbid<B: SecurityBackend>(
    b: &B,
    c: &RepoCaller,
    repo: &SecurityRepo,
    perm: Perm,
    message: &str,
) -> Result<()> {
    if verdict(b, c, repo, perm).allowed() {
        Ok(())
    } else {
        Err(ApiError::new(403, message))
    }
}

/// The read check of the code scanning and Dependabot endpoints
/// (code_scanning_helpers.rb:34-44, dependabot_alerts_helpers.rb:18-36):
/// a repository the caller cannot read is a bare 403 when public, 404 when
/// private.
pub fn ensure_read_repo<B: SecurityBackend>(b: &B, c: &RepoCaller, repo: &SecurityRepo) -> Result<()> {
    if verdict(b, c, repo, Perm::ReadRepo).allowed() {
        Ok(())
    } else if repo.public {
        Err(ApiError::status(403))
    } else {
        Err(ApiError::not_found())
    }
}

/// Organization abilities: members of the security roles and owners; a
/// narrowing credential must also allow it. Denials are 404.
pub async fn org_control_access<B: SecurityBackend>(b: &B, p: &Principal, org: &SecurityOrg, perm: Perm) -> Result<OrgActor> {
    let actor = match p {
        Principal::Actor { id, .. } => {
            b.authz().org_actor(*id, org).await.map_err(|e| port_error(e, "Service unavailable"))?
        }
        _ => OrgActor::default(),
    };
    if has_user_layer(p) && !org_user_allows(&actor) {
        return Err(ApiError::not_found());
    }
    match p.grant() {
        None if has_user_layer(p) => Ok(actor),
        None => Err(ApiError::not_found()),
        Some(g) if b.authz().credential_permits(g, perm, None) => Ok(actor),
        Some(g) => Err(ApiError::new(403, g.kind().forbidden_message())),
    }
}

// ------------------------------------------------------------ requests

/// Query pairs in order, form-decoded. Repeated keys are kept.
pub fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (form_decode(k), form_decode(v))
        })
        .collect()
}

/// The last value of a plain key (Rack), `None` when absent.
pub fn param<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// `params[key].is_a?(Array)`: Rack builds an array for `key[]`.
pub fn param_is_array(pairs: &[(String, String)], key: &str) -> bool {
    let arr = format!("{key}[]");
    pairs.iter().any(|(k, _)| *k == arr)
}

fn form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses a JSON object body; an empty body is `{}`.
pub fn parse_object(body: &[u8]) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(invalid_request("Request body must be a JSON object.")),
        Err(_) => Err(ApiError::new(400, "Problems parsing JSON")),
    }
}

pub fn invalid_request(detail: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{detail}"))
}

/// Optional string field; `null` is absent.
pub fn opt_string(data: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

/// A string field restricted to a schema enum.
pub fn opt_enum(data: &Map<String, Value>, key: &str, allowed: &[&str]) -> Result<Option<String>> {
    match opt_string(data, key)? {
        Some(v) if !allowed.contains(&v.as_str()) => Err(invalid_request(&format!(
            "\"{key}\" must be one of: {}.",
            allowed.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(", ")
        ))),
        v => Ok(v),
    }
}

/// `int_id_param!`: a path id that is not an integer is a 404.
pub fn int_param(s: &str) -> Result<i64> {
    s.parse::<i64>().map_err(|_| ApiError::not_found())
}

// ------------------------------------------------------------ responses

pub fn time(t: u64) -> String {
    xmlschema(t as i64)
}

pub fn opt_time(t: Option<u64>) -> Option<String> {
    t.map(time)
}

pub fn api_url<B: SecurityBackend>(b: &B, path: &str) -> String {
    format!("{}{path}", b.config().api_base)
}

pub fn html_url<B: SecurityBackend>(b: &B, path: &str) -> String {
    format!("{}{path}", web_base_from_api(&b.config().api_base))
}

/// `simple_user_hash`.
#[derive(Serialize)]
pub struct UserBody {
    pub login: String,
    pub id: u64,
    pub node_id: String,
    pub avatar_url: String,
    pub url: String,
    pub html_url: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub site_admin: bool,
}

pub async fn user_body<B: SecurityBackend>(b: &B, id: Option<u64>) -> Result<Option<UserBody>> {
    let Some(id) = id.filter(|i| *i != 0) else { return Ok(None) };
    let user = b.directory().user(id).await.map_err(|e| port_error(e, "Service unavailable"))?;
    Ok(user.map(|u| simple_user(b, &u)))
}

pub fn simple_user<B: SecurityBackend>(b: &B, u: &SimpleUser) -> UserBody {
    let web = web_base_from_api(&b.config().api_base);
    UserBody {
        login: u.login.clone(),
        id: u.id,
        node_id: node_id("U", u.id),
        avatar_url: format!("{web}/avatars/u/{}", u.id),
        url: api_url(b, &format!("/users/{}", u.login)),
        html_url: format!("{web}/{}", u.login),
        kind: if u.bot { "Bot" } else { "User" },
        site_admin: u.site_admin,
    }
}

/// `simple_repository_hash` (reduced).
#[derive(Serialize)]
pub struct RepoBody {
    pub id: u64,
    pub node_id: String,
    pub name: String,
    pub full_name: String,
    pub private: bool,
    pub html_url: String,
    pub url: String,
}

pub fn repo_body<B: SecurityBackend>(b: &B, r: &SecurityRepo) -> RepoBody {
    RepoBody {
        id: r.id.get(),
        node_id: node_id("R", r.id.get()),
        name: r.name.clone(),
        full_name: r.full_name(),
        private: !r.public,
        html_url: html_url(b, &format!("/{}", r.full_name())),
        url: api_url(b, &format!("/repos/{}", r.full_name())),
    }
}

/// Page-number pagination over an in-memory list, with the `Link` header.
pub fn paginate<T>(rows: Vec<T>, pairs: &[(String, String)], url: String, raw: Option<&str>) -> (Vec<T>, Option<axum::http::HeaderValue>) {
    let mut pager = Paginator::new(param(pairs, "page"), param(pairs, "per_page"));
    pager.collection_size = Some(rows.len() as u64);
    let page: Vec<T> = rows.into_iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();
    let mut links = LinkCollection::new(url, raw);
    pager.add_links(&mut links, false);
    (page, links.to_header())
}

pub fn with_link(mut res: Response, link: Option<axum::http::HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}
