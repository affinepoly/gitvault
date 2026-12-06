//! Handlers. Line numbers refer to `app/api/events.rb` unless noted.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_activity::filters::{Viewer, ViewerKind};
use gitvault_activity::json::Json;
use gitvault_activity::reader::{fingerprint_input, page, pagination_limit_exceeded, visible_events};
use gitvault_activity::timeline::TimelineKey;
use gitvault_activity::{OrgId, UserId, POLL_INTERVAL_SECONDS};
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{find_repo, principal, repo_for, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{Action, CredentialKind, Principal};

use crate::response::{event_hash, http_date, parse_http_date, sha256_hex};
use crate::{ActivityBackend, ActivityLookups, UserInfo};

type R = Result<Response, ApiError>;

/// `CacheHeaderSetter::DEFAULTS[:max_age]` (`caching_helpers.rb`); the
/// Stratocaster branch passes no `max_age` (`MAX_AGE = 300` is the conduit
/// branch's).
const MAX_AGE: u32 = 60;

/// Request facts every handler passes on.
struct Req {
    q: HashMap<String, String>,
    raw_query: Option<String>,
    headers: HeaderMap,
    authed: Authed,
}

async fn run<B: ActivityBackend>(b: &B, f: impl Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn who<B: ActivityBackend>(b: &B, r: &Req) -> Result<Principal, ApiError> {
    principal(&r.authed, b.api().authn(), &r.headers)
}

/// The filter viewer for a principal (`timeline.rb:220-232`).
fn viewer(p: &Principal) -> Viewer {
    match p {
        Principal::Anonymous => Viewer::ANONYMOUS,
        Principal::Installation { bot_id, .. } => Viewer { id: Some(UserId(*bot_id)), kind: ViewerKind::Granular },
        Principal::Actor { id, .. } => {
            let kind = match p.grant().map(|g| g.kind()) {
                None => ViewerKind::User,
                Some(CredentialKind::PersonalAccessToken) => ViewerKind::PersonalAccessToken,
                Some(CredentialKind::OauthApp) => ViewerKind::OauthApp,
                Some(CredentialKind::FineGrainedToken | CredentialKind::App) => ViewerKind::Granular,
            };
            Viewer { id: Some(UserId(*id)), kind }
        }
    }
}

fn set(res: &mut Response, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, v);
    }
}

fn poll(mut res: Response) -> Response {
    set(&mut res, HeaderName::from_static("x-poll-interval"), &POLL_INTERVAL_SECONDS.to_string());
    res
}

fn json_response(status: StatusCode, body: String) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

/// `deliver_pagination_cap_exceeded!` (`app/api/app/error_dependency.rb:151-170`).
fn cap_exceeded() -> ApiError {
    let mut e = ApiError::new(422, "In order to keep the API fast for everyone, pagination is limited for this resource.");
    e.documentation_path = Some("/v3/#pagination");
    e
}

fn int_param(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `find_user!`: an unknown id is a 404.
fn find_user<B: ActivityBackend>(b: &B, id: &str) -> Result<UserInfo, ApiError> {
    int_param(id).and_then(|n| b.lookups().user(UserId(n))).ok_or_else(ApiError::not_found)
}

/// The body of `timed_event_delivery` (524-532) around the Stratocaster
/// branch: cap check, timeline read, 503 when unavailable, then `deliver`
/// with the fingerprint ETag and `Last-Modified`.
async fn deliver<B: ActivityBackend>(
    b: &B,
    p: &Principal,
    r: &Req,
    key: TimelineKey,
    hidden_profile: bool,
    path: String,
) -> R {
    let cfg = b.api().config();
    let mut pager =
        Paginator::new(r.q.get("page").map(String::as_str), r.q.get("per_page").map(String::as_str));
    if pagination_limit_exceeded(pager.page, pager.per_page) {
        return Err(cap_exceeded());
    }
    let v = viewer(p);
    let visible = match visible_events(b.store(), b.facts(), &key, &v).await {
        Ok(v) => v,
        // `deliver_empty status: 503`.
        Err(_) => return Ok(json_response(StatusCode::SERVICE_UNAVAILABLE, "{}".into())),
    };
    // `user.private_profile_for?(current_user) ? [] : timeline.events(...)`.
    let events = if hidden_profile {
        &[][..]
    } else {
        pager.collection_size = Some(visible.len() as u64);
        page(&visible, pager.page, pager.per_page)
    };

    let body: Vec<Json> = events.iter().map(|e| event_hash(&cfg.api_base, b.avatars_base(), e)).collect();
    let body = format!("[{}]", body.iter().map(Json::as_str).collect::<Vec<_>>().join(","));
    let etag = format!("\"{}\"", sha256_hex(&fingerprint_input(&key, events)));
    let last_modified = events.iter().map(|e| e.updated_at.0).max();

    let authenticated = !matches!(p, Principal::Anonymous);
    let mut res = json_response(StatusCode::OK, body);
    set(
        &mut res,
        header::CACHE_CONTROL,
        &format!("{}, max-age={MAX_AGE}, s-maxage={MAX_AGE}", if authenticated { "private" } else { "public" }),
    );
    set(
        &mut res,
        header::VARY,
        if authenticated { "Accept, Authorization, Cookie, X-GitVault-OTP" } else { "Accept" },
    );
    set(&mut res, header::ETAG, &etag);
    if let Some(t) = last_modified {
        set(&mut res, header::LAST_MODIFIED, &http_date(t));
    }
    // `set_pagination_headers` (`pagination_dependency.rb:16-34`).
    if pager.collection_size.is_some_and(|n| n > 0) {
        let mut links = LinkCollection::new(format!("{}{path}", cfg.api_base), r.raw_query.as_deref());
        pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
    }

    // Sinatra `etag` then `last_modified` (`caching_helpers.rb:63-90`).
    let inm = r.headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok());
    let not_modified = match inm {
        Some(list) => {
            let list = list.strip_prefix("W/").unwrap_or(list);
            list.trim() == "*" || list.split(',').map(str::trim).any(|t| t == etag)
        }
        None => match (last_modified, r.headers.get(header::IF_MODIFIED_SINCE).and_then(|v| v.to_str().ok())) {
            (Some(lm), Some(since)) => parse_http_date(since).is_some_and(|s| s >= lm),
            _ => false,
        },
    };
    if not_modified {
        let (mut parts, _) = res.into_parts();
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        res = Response::from_parts(parts, Body::empty());
    }
    Ok(res)
}

macro_rules! req {
    ($q:expr, $raw:expr, $headers:expr, $authed:expr) => {
        Req { q: $q, raw_query: $raw, headers: $headers, authed: $authed }
    };
}

/// GET /events (14-49): `public_site_information`, open to everyone.
pub async fn public<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, async {
        let p = who(&*b, &r)?;
        deliver(&*b, &p, &r, TimelineKey::Public, false, "/events".into()).await.map(poll)
    })
    .await
}

async fn repo_timeline<B: ActivityBackend>(b: &B, r: &Req, id: &str, issues: bool) -> R {
    let p = who(b, r)?;
    // `control_access :list_events` / `:list_repo_issue_events`
    // (`config/access_control/repos_access.rb:5-21`): everyone for a public
    // repository, else `repo_metadata_reader`.
    let repo = repo_for(b.api(), &p, id, Action::ReadRefs).await?;
    let (key, suffix) = if issues {
        (TimelineKey::RepoIssues(repo.id), "/events/issues")
    } else {
        (TimelineKey::Repo(repo.id), "/events")
    };
    deliver(b, &p, r, key, false, format!("/repositories/{id}{suffix}")).await.map(poll)
}

/// GET /repositories/{id}/events (52-89).
pub async fn repo<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, repo_timeline(&*b, &r, &id, false)).await
}

/// GET /repositories/{id}/events/issues (92-132, deprecated).
pub async fn repo_issues<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, repo_timeline(&*b, &r, &id, true)).await
}

/// GET /networks/{owner}/{repo}/events (135-176). `control_access
/// :list_network_events` allows everyone, and only for a public repository
/// (`repos_access.rb:91-94`), so a private repository is a 404 for all.
pub async fn network<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, async {
        let p = who(&*b, &r)?;
        let repo = b.lookups().repo_by_nwo(&owner, &name).ok_or_else(ApiError::not_found)?;
        // The repository must still be in the directory (`record_or_404`).
        find_repo(b.api(), &repo.get().to_string()).await?;
        let vis = b.lookups().repository(repo).ok_or_else(ApiError::not_found)?;
        if !vis.public {
            return Err(ApiError::not_found());
        }
        let path = format!("/networks/{owner}/{name}/events");
        deliver(&*b, &p, &r, TimelineKey::Network(vis.network_id), false, path).await.map(poll)
    })
    .await
}

/// GET /organizations/{organization_id}/events (179-218): public
/// organization events, open to everyone.
pub async fn org<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, async {
        let org = int_param(&id).and_then(|n| b.lookups().org(OrgId(n))).ok_or_else(ApiError::not_found)?;
        let p = who(&*b, &r)?;
        let path = format!("/organizations/{id}/events");
        deliver(&*b, &p, &r, TimelineKey::OrgPublic(org.id), false, path).await.map(poll)
    })
    .await
}

/// The user routes: the private key for an `event_reader`, else the public
/// one (`access_allowed?` then `public_site_information`).
async fn user_timeline<B: ActivityBackend>(b: &B, r: &Req, id: &str, received: bool, public_only: bool) -> R {
    let user = find_user(b, id)?;
    let p = who(b, r)?;
    let reader = !public_only && b.lookups().event_reader(&p, user.id);
    let key = match (received, reader) {
        (true, true) => TimelineKey::UserReceivedEvents(user.id),
        (true, false) => TimelineKey::UserPublic(user.id),
        (false, true) => TimelineKey::Actor(user.id),
        (false, false) => TimelineKey::ActorPublic(user.id),
    };
    let hidden = user.private_profile && p.actor_id() != Some(user.id.0);
    let path = format!(
        "/user/{id}/{}{}",
        if received { "received_events" } else { "events" },
        if public_only { "/public" } else { "" }
    );
    deliver(b, &p, r, key, hidden, path).await.map(poll)
}

/// GET /user/{user_id}/received_events (221-302).
pub async fn received<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, user_timeline(&*b, &r, &id, true, false)).await
}

/// GET /user/{user_id}/received_events/public (418-463).
pub async fn received_public<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, user_timeline(&*b, &r, &id, true, true)).await
}

/// GET /user/{user_id}/events (305-366).
pub async fn user_events<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, user_timeline(&*b, &r, &id, false, false)).await
}

/// GET /user/{user_id}/events/public (466-506).
pub async fn user_public<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, user_timeline(&*b, &r, &id, false, true)).await
}

/// GET /user/{user_id}/events/orgs/{org} (370-415): the organization
/// dashboard (`org:N`), filtered to events whose team members included the
/// viewer at dispatch time. `allow_integrations: false`: an installation is
/// refused with the integration message; anyone else without the
/// `user_org_event_reader` role gets a 404.
pub async fn user_org<B: ActivityBackend>(
    State(b): State<Arc<B>>,
    Path((id, org_login)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = req!(q, raw, headers, authed);
    run(&*b, async {
        let user = find_user(&*b, &id)?;
        let org = b.lookups().org_by_login(&org_login).ok_or_else(ApiError::not_found)?;
        let p = who(&*b, &r)?;
        if matches!(p, Principal::Installation { .. }) {
            return Err(ApiError::new(403, CredentialKind::App.forbidden_message()));
        }
        if !b.lookups().user_org_event_reader(&p, user.id, org.id) {
            return Err(ApiError::not_found());
        }
        let path = format!("/user/{id}/events/orgs/{org_login}");
        deliver(&*b, &p, &r, TimelineKey::OrgAll(org.id), false, path).await.map(poll)
    })
    .await
}
