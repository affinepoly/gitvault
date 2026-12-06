//! Handlers for app/api/discussions.rb.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{parse_repo_id, principal, Authed};
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_discussions::ids::IssueNumber;
use gitvault_discussions::{Category, Discussion, DiscussionError, DiscussionStore};

use crate::serial::{comment_body, discussion_body};
use crate::{DiscussionRepo, DiscussionsBackend};

type Res = Result<Response, ApiError>;

fn render<B: DiscussionsBackend>(b: &B, r: Res) -> Response {
    r.unwrap_or_else(|e| e.render(&b.config().api))
}

fn storage(e: DiscussionError) -> ApiError {
    match e {
        DiscussionError::NotFound | DiscussionError::Forbidden => ApiError::not_found(),
        _ => ApiError::status(503),
    }
}

/// `show_discussion` / `list_discussions` (config/access_control/discussions_access.rb:17-29): public repositories are
/// readable by everyone, private ones need read access.
fn readable<B: DiscussionsBackend>(b: &B, p: &Principal, repo: &DiscussionRepo) -> bool {
    repo.public || b.authz().decide(p, Action::ReadRefs, repo.id) == Decision::Allow
}

/// `find_repo!` (unknown or unreadable is 404) then
/// `find_repo_with_discussions_enabled!` (discussions.rb:64-68): 410 when off.
async fn repo<B: DiscussionsBackend>(b: &B, auth: &Authed, headers: &HeaderMap, id: &str) -> Result<DiscussionRepo, ApiError> {
    let p = principal(auth, b.authn(), headers)?;
    let repo_id = parse_repo_id(id)?;
    let repo = b.repo(repo_id).await.ok_or_else(ApiError::not_found)?;
    if !readable(b, &p, &repo) {
        return Err(ApiError::not_found());
    }
    if !repo.discussions_enabled {
        return Err(ApiError::new(410, "Discussions are disabled for this repo"));
    }
    Ok(repo)
}

async fn discussion<B: DiscussionsBackend>(b: &B, repo: &DiscussionRepo, number: &str) -> Result<(Discussion, Category), ApiError> {
    let n: u64 = number.parse().map_err(|_| ApiError::not_found())?;
    let d = b.store().discussion(repo.id, IssueNumber(n)).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
    let c = b.store().category(d.category).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
    Ok((d, c))
}

fn page<T: Clone>(items: &[T], query: &HashMap<String, String>, url: String, raw: Option<&str>) -> (Vec<T>, Option<axum::http::HeaderValue>) {
    let mut p = Paginator::new(query.get("page").map(String::as_str), query.get("per_page").map(String::as_str));
    p.collection_size = Some(items.len() as u64);
    let slice = items.iter().skip(p.offset() as usize).take(p.per_page as usize).cloned().collect();
    let mut links = LinkCollection::new(url, raw);
    p.add_links(&mut links, false);
    (slice, links.to_header())
}

fn with_link(mut res: Response, link: Option<axum::http::HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `discussions/list-for-repo` (discussions.rb:23-38): oldest first, paginated.
pub async fn list<B: DiscussionsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        let all = b.store().list_discussions(repo.id).await.map_err(storage)?;
        let url = format!("{}/repositories/{}/discussions", b.config().api.api_base, id);
        let (items, link) = page(&all, &query, url, raw.as_deref());
        let mut out = Vec::with_capacity(items.len());
        for d in &items {
            let c = b.store().category(d.category).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
            out.push(discussion_body(&*b, &repo, d, &c).await);
        }
        Ok(with_link(json_response(StatusCode::OK, &out), link))
    }
    .await;
    render(&*b, r)
}

/// `discussions/get` (discussions.rb:6-20).
pub async fn get_one<B: DiscussionsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        let (d, c) = discussion(&*b, &repo, &number).await?;
        Ok(json_response(StatusCode::OK, &discussion_body(&*b, &repo, &d, &c).await))
    }
    .await;
    render(&*b, r)
}

/// `discussions/list-discussion-comments` (discussions.rb:41-61): every
/// comment, replies included, oldest first.
pub async fn comments<B: DiscussionsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        let (d, _) = discussion(&*b, &repo, &number).await?;
        let all = b.store().list_comments(d.id).await.map_err(storage)?;
        let url = format!("{}/repositories/{}/discussions/{}/comments", b.config().api.api_base, id, number);
        let (items, link) = page(&all, &query, url, raw.as_deref());
        let mut out = Vec::with_capacity(items.len());
        for c in &items {
            out.push(comment_body(&*b, &repo, d.number.0, c).await);
        }
        Ok(with_link(json_response(StatusCode::OK, &out), link))
    }
    .await;
    render(&*b, r)
}
