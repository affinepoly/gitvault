//! Response bodies and pagination.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::json_response;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_api::shared::time::xmlschema;
use gitvault_repo_admin::autolink::Autolink;
use gitvault_repo_admin::deploy_key::{DeployKey, KeyScreen};
use gitvault_repo_admin::invitation::Invitation;
use gitvault_repos::{AccountLookup, Repository};

use crate::json::{opt_str, raw, Obj, J};
use crate::{AdminLookups, RepoAdminBackend};

pub fn ok(body: &impl Serialize) -> Response {
    json_response(StatusCode::OK, body)
}

pub fn status_json(status: u16, body: &impl Serialize) -> Response {
    json_response(StatusCode::from_u16(status).expect("valid status"), body)
}

pub fn empty(status: u16) -> Response {
    StatusCode::from_u16(status).expect("valid status").into_response()
}

fn nwo(repo: &Repository) -> String {
    format!("{}/{}", repo.owner_login, repo.name)
}

/// `public_key_hash` for a deploy key (app/api/serializer/user_dependency.rb:429).
pub fn deploy_key_hash<B: RepoAdminBackend>(b: &B, repo: &Repository, k: &DeployKey) -> Obj {
    let cfg = gitvault_api::Backend::config(b.api());
    let added_by = k.creator_id.and_then(|id| b.accounts().by_id(id)).map(|a| a.login);
    Obj::new()
        .put("id", k.id)
        .put("key", k.key.as_str())
        .put("created_at", xmlschema(k.created_at))
        .put_j("last_used", opt_str(k.accessed_at.map(xmlschema)))
        .put("url", format!("{}/repos/{}/keys/{}", cfg.api_base, nwo(repo), k.id))
        .put("title", k.title())
        .put("verified", k.verified)
        .put("read_only", k.read_only)
        .put_j("added_by", opt_str(added_by))
        .put("enabled", !b.key_screen().deploy_keys_disabled(repo.id))
}

/// `autolink_hash` (app/api/serializer/repositories_dependency.rb:1268).
pub fn autolink_hash(l: &Autolink) -> Obj {
    Obj::new()
        .put("id", l.id)
        .put("key_prefix", l.key_prefix.as_str())
        .put("url_template", l.url_template.as_str())
        .put("is_alphanumeric", l.is_alphanumeric)
}

/// `RepositoryInvitation#permalink` (repository_invitation.rb:579).
fn permalink<B: RepoAdminBackend>(b: &B, repo: &Repository) -> String {
    format!("{}/{}/invitations", b.web_base(), nwo(repo))
}

/// The fields shared by `repository_invitation_hash` and
/// `fgp_repository_invitation_hash` (repositories_dependency.rb:1001-1034).
fn invitation_fields<B: RepoAdminBackend>(b: &B, repo: &Repository, inv: &Invitation) -> Obj {
    let cfg = gitvault_api::Backend::config(b.api());
    Obj::new()
        .put("id", inv.id)
        // `implements_node templates: [[:ri, :repo_id, :id]], as: "RI"` (objects/repository_invitation.rb:10).
        .put("node_id", repo_scoped_node_id("RI", repo.id, inv.id))
        .put_j("repository", raw(b.lookups().simple_repository(repo)))
        .put_j("invitee", raw(b.lookups().user(inv.invitee_id)))
        .put_j("inviter", raw(b.lookups().user(inv.inviter_id)))
        .put("permissions", inv.permission_string())
        .put("created_at", xmlschema(inv.created_at))
        .put("url", format!("{}/user/repository_invitations/{}", cfg.api_base, inv.id))
        .put("html_url", permalink(b, repo))
}

/// `repository_invitation_hash` (repositories_dependency.rb:1001).
pub fn invitation_hash<B: RepoAdminBackend>(b: &B, repo: &Repository, inv: &Invitation) -> Obj {
    invitation_fields(b, repo, inv)
}

/// `fgp_repository_invitation_hash` (repositories_dependency.rb:1021).
pub fn fgp_invitation_hash<B: RepoAdminBackend>(b: &B, repo: &Repository, inv: &Invitation) -> Obj {
    invitation_fields(b, repo, inv).put("expired", inv.expired(b.now()))
}

/// Query pairs, form-decoded.
pub fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The last value of a query parameter (Rack).
pub fn param<'a>(q: &'a [(String, String)], key: &str) -> Option<&'a str> {
    q.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// `paginate_rel`: one page of `items` and the `Link` header
/// (app/api/app/pagination_dependency.rb).
pub fn paginate<B: RepoAdminBackend, T>(b: &B, items: Vec<T>, path: &str, raw_query: Option<&str>) -> (Vec<T>, Option<HeaderValue>) {
    let q = query_pairs(raw_query);
    let mut pager = Paginator::new(param(&q, "page"), param(&q, "per_page"));
    pager.collection_size = Some(items.len() as u64);
    let page: Vec<T> = items.into_iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();
    let cfg = gitvault_api::Backend::config(b.api());
    let mut links = LinkCollection::new(format!("{}{}", cfg.api_base, path), raw_query);
    pager.add_links(&mut links, false);
    (page, links.to_header())
}

pub fn with_link(mut res: Response, link: Option<HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

pub fn array(items: Vec<Obj>) -> J {
    J::A(items.into_iter().map(J::O).collect())
}
