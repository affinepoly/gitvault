//! Handlers. Legacy line numbers refer to `app/api/notifications.rb` unless
//! noted.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::value::RawValue;
use serde_json::Value;

use gitvault_api::auth::AcceptedScopes;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{allowed, control_access, find_repo, principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::Backend;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_notify::ports::{EntryStore, SubscriptionStore};
use gitvault_notify::subscription::{apply_ignore, apply_subscribe, subscribe_options, RepositorySubscription, ThreadSubscription, WatchLevel};
use gitvault_notify::thread::{EntryState, ListFilter, Mark, NotificationEntry, Subject, SummaryId, LIMIT_PER_USER, PER_PAGE};
use gitvault_notify::{RepoId, ThreadRef, UnixTime, UserId};

use crate::json::{empty, extend_object, json, raw, raw_text, Obj};
use crate::time::{http_date, parse_time, TimeError};
use crate::{NotifyBackend, NotifyLookups, SummaryInfo, ACCEPTED_SCOPES, POLL_INTERVAL};

type R = Result<Response, ApiError>;

/// Default `forbid: true` message (`app/platform/authorization.rb:1897`).
const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";
const SCHEMA_DOC: &str = "/v3/#schema";

/// Runs a handler body; errors are rendered with the deployment's docs base.
/// Notification endpoints declare `@accepted_scopes = Scopes` (21-23).
async fn run<B: NotifyBackend>(b: &B, scoped: bool, f: impl Future<Output = R>) -> Response {
    let mut res = match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    };
    if scoped {
        res.extensions_mut().insert(AcceptedScopes(ACCEPTED_SCOPES.to_vec()));
    }
    res
}

fn who<B: NotifyBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> Result<Principal, ApiError> {
    principal(authed, b.api().authn(), headers)
}

/// `allow_integrations: false, allow_user_via_granular_actor: false`, and
/// `challenge_api!` from `setup_response_for_uncredentialed_access`
/// (557-563): anonymous callers get 401 where challenged, else 404.
/// Classic token scopes are not checked (see the crate docs).
fn notifications_user(p: &Principal, challenge: bool) -> Result<UserId, ApiError> {
    match p {
        Principal::Anonymous => Err(if challenge { ApiError::status(401) } else { ApiError::not_found() }),
        Principal::Installation { .. } => Err(ApiError::new(403, CredentialKind::App.forbidden_message())),
        Principal::Actor { id, .. } => match p.grant().map(|g| g.kind()) {
            Some(k @ (CredentialKind::App | CredentialKind::FineGrainedToken)) => {
                Err(ApiError::new(403, k.forbidden_message()))
            }
            _ => Ok(UserId(*id)),
        },
    }
}

fn readable<B: NotifyBackend>(b: &B, p: &Principal, repo: RepoId) -> bool {
    allowed(b.api(), p, Action::ReadRefs, repo)
}

fn unavailable<E>(_: E) -> ApiError {
    // `deliver_notifications_unavailable!` (notifications_dependency.rb:11).
    ApiError::status(503)
}

/// `int_id_param!(key: :thread_id)` then `find_rollup_summary_by_id`
/// (543-555): a non-numeric id is 0, which finds nothing.
fn current_summary<B: NotifyBackend>(b: &B, id: &str) -> Option<SummaryInfo> {
    let n = if !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) { id.parse().unwrap_or(0) } else { 0 };
    b.lookups().summary(SummaryId(n))
}

/// ActiveRecord boolean deserialization (`parse_bool`, helpers_dependency.rb:10).
fn parse_bool(v: Option<&String>) -> bool {
    match v.map(String::as_str) {
        None | Some("") => false,
        Some(s) => !matches!(s, "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF"),
    }
}

fn time_error(e: TimeError, message: Option<String>) -> ApiError {
    // `parse_time!` (input_dependency.rb:389-404).
    let message = message.unwrap_or_else(|| match e {
        TimeError::OutOfRange => "Time values must be in the range 1000-01-01T00:00:00Z to 9999-12-31T23:59:59Z".into(),
        TimeError::Unparseable => "Time values must be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ".into(),
    });
    let mut err = ApiError::new(422, message);
    err.documentation_path = Some(SCHEMA_DOC);
    err
}

/// `time_param!` (input_dependency.rb:380-387).
fn time_param(q: &HashMap<String, String>, key: &str) -> Result<Option<UnixTime>, ApiError> {
    match q.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => parse_time(s).map(|t| Some(UnixTime(t))).map_err(|e| {
            time_error(e, Some(format!("The {key} parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ")))
        }),
    }
}

/// The JSON body of a write; empty is `{}` and a non-object is treated as
/// `{}` (schema validation is skipped in legacy). Malformed JSON is the
/// legacy 400 (input_dependency.rb:178).
fn body_object(body: &Bytes) -> Result<serde_json::Map<String, Value>, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Default::default());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Ok(Default::default()),
        Err(_) => Err(ApiError::new(400, "Problems parsing JSON")),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

fn with_header(mut res: Response, name: header::HeaderName, value: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, v);
    }
    res
}

fn poll(res: Response) -> Response {
    with_header(res, header::HeaderName::from_static("x-poll-interval"), POLL_INTERVAL)
}

fn link(mut res: Response, pager: &Paginator, url: String, raw_query: Option<&str>) -> Response {
    let mut links = LinkCollection::new(url, raw_query);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `api_error(:Subscription, :subscribed, :invalid)` in a 422
/// (`deliver_error_data`, error_dependency.rb:62-110).
fn subscription_invalid<B: NotifyBackend>(b: &B) -> Response {
    let cfg = b.api().config();
    let body = Obj::new()
        .set("message", "Validation Failed")
        .set_raw(
            "errors",
            raw(&[Obj::new().set("resource", "Subscription").set("field", "subscribed").set("code", "invalid")]),
        )
        .set("documentation_url", &format!("{}/rest", cfg.docs_base))
        .set("status", "422");
    json(StatusCode::UNPROCESSABLE_ENTITY, &body)
}

// ---------------------------------------------------------------------------
// Serializers (app/api/serializer/notifications_dependency.rb)

fn thread_url<B: NotifyBackend>(b: &B, id: SummaryId) -> String {
    // `rollup_summary_url` (173).
    format!("{}/notifications/threads/{}", b.api().config().api_base, id.0)
}

fn subject_hash(s: Option<Subject>) -> Obj {
    // `rollup_summary_thread_hash` (136-155): `{}` without a thread.
    match s {
        None => Obj::new(),
        Some(s) => Obj::new()
            .set("title", &s.title)
            .set("url", &s.url)
            .set("latest_comment_url", &s.latest_comment_url)
            .set("type", &s.kind),
    }
}

struct SummaryView {
    id: SummaryId,
    unread: Option<bool>,
    reason: Option<&'static str>,
    updated_at: UnixTime,
    last_read_at: Option<UnixTime>,
    thread: ThreadRef,
}

/// `rollup_summary_hash` (51-75). `None` when the repository is gone.
fn summary_hash<B: NotifyBackend>(b: &B, v: SummaryView, repo_json: &RawValue) -> Option<Obj> {
    let repo_url = serde_json::from_str::<Value>(repo_json.get())
        .ok()?
        .get("url")?
        .as_str()?
        .to_owned();
    let repository = extend_object(
        repo_json,
        Obj::new()
            .set("notifications_url", &format!("{repo_url}/notifications{{?since,all,participating}}"))
            .set("subscription_url", &format!("{repo_url}/subscription")),
    );
    let url = thread_url(b, v.id);
    Some(
        Obj::new()
            .set("id", &v.id.0.to_string())
            .set("unread", &v.unread)
            .set("reason", v.reason.unwrap_or("subscribed"))
            .set("updated_at", &xmlschema(v.updated_at.0))
            .set("last_read_at", &v.last_read_at.map(|t| xmlschema(t.0)))
            .set_raw("subject", subject_hash(b.lookups().subject(&v.thread)).into_raw())
            .set_raw("repository", repository)
            // `rollup_summary_rels` (177-182).
            .set("url", &url)
            .set("subscription_url", &format!("{url}/subscription")),
    )
}

fn entry_view(e: &NotificationEntry) -> SummaryView {
    SummaryView {
        id: e.summary,
        unread: Some(e.state == EntryState::Unread),
        reason: e.reason.map(|r| r.as_str()),
        updated_at: e.updated_at,
        last_read_at: e.last_read_at,
        thread: e.thread.clone(),
    }
}

/// `newsies_subscription_hash` (77-88); a missing row is the invalid
/// subscription (all false, nulls).
fn thread_subscription_hash<B: NotifyBackend>(b: &B, s: Option<&ThreadSubscription>, summary: SummaryId) -> Obj {
    let url = thread_url(b, summary);
    Obj::new()
        .set("subscribed", &s.is_some_and(ThreadSubscription::subscribed))
        .set("ignored", &s.is_some_and(|s| s.ignored))
        .set("reason", &s.and_then(|s| s.reason.clone()))
        .set("created_at", &s.map(|s| xmlschema(s.created_at.0)))
        .set("url", &format!("{url}/subscription"))
        .set("thread_url", &url)
}

/// `repository_subscription_hash` (90-100).
fn repository_subscription_hash<B: NotifyBackend>(b: &B, s: &RepositorySubscription, repo: &RepoInfo) -> Obj {
    let repo_url = format!("{}/repos/{}/{}", b.api().config().api_base, repo.owner_login, repo.name);
    Obj::new()
        .set("subscribed", &s.subscribed)
        .set("ignored", &s.muted)
        .set("reason", &None::<String>)
        .set("created_at", &s.created_at.map(|t| xmlschema(t.0)))
        .set("url", &format!("{repo_url}/subscription"))
        .set("repository_url", &repo_url)
}

// ---------------------------------------------------------------------------
// Inbox

/// `deliver_summaries` (580-623) with `newsies_filter` (625-640).
#[allow(clippy::too_many_arguments)]
async fn deliver_summaries<B: NotifyBackend>(
    b: &B,
    p: &Principal,
    user: UserId,
    repo: Option<RepoId>,
    q: &HashMap<String, String>,
    raw_query: Option<&str>,
    headers: &HeaderMap,
    url: String,
) -> R {
    let all = parse_bool(q.get("all"));
    let participating = parse_bool(q.get("participating"));
    let since = time_param(q, "since")?;
    let before = time_param(q, "before")?;

    let none_match = headers.get(header::IF_NONE_MATCH).is_some_and(|v| !v.is_empty());
    let caching_time = match headers.get(header::IF_MODIFIED_SINCE).and_then(|v| v.to_str().ok()) {
        Some(v) if !none_match && !v.trim().is_empty() => Some(UnixTime(parse_time(v).map_err(|e| {
            time_error(
                e,
                Some("Unable to parse If-Modified-Since request header. Please make sure value is in an acceptable format.".into()),
            )
        })?)),
        _ => None,
    };

    // DEFAULT_PER_PAGE = MAX_PER_PAGE = 50 (19).
    let mut pager = Paginator::with_limits(
        q.get("page").map(String::as_str),
        q.get("per_page").map(String::as_str),
        PER_PAGE as u64,
        PER_PAGE as u64,
    );
    let filter = ListFilter {
        unread_only: !all,
        participating,
        since: caching_time.or(since),
        before,
        repo,
        page: 1,
        per_page: LIMIT_PER_USER,
    };
    let entries = b.entries().list(user, &filter).await.map_err(unavailable)?;
    // `newsies_lists_to_allow` (668-703): only repositories the request may
    // read; `rollup_summary_hash` drops entries whose repository is gone.
    let visible: Vec<(NotificationEntry, Box<RawValue>)> = entries
        .into_iter()
        .filter(|e| readable(b, p, e.thread.repo))
        .filter_map(|e| {
            let r = b.lookups().simple_repository(e.thread.repo)?;
            Some((e, raw_text(r)))
        })
        .collect();
    pager.collection_size = Some(visible.len() as u64);
    let page: Vec<_> = visible.iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();

    if page.is_empty() && caching_time.is_some() {
        return Ok(poll(empty(StatusCode::NOT_MODIFIED)));
    }
    let last_modified = page.first().map(|(e, _)| e.updated_at);
    let body: Vec<Obj> = page.iter().filter_map(|(e, r)| summary_hash(b, entry_view(e), r)).collect();
    let mut res = poll(json(StatusCode::OK, &body));
    if let Some(t) = last_modified {
        res = with_header(res, header::LAST_MODIFIED, &http_date(t.0));
    }
    Ok(link(res, &pager, url, raw_query))
}

/// GET /notifications (27-51).
pub async fn list<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw_query): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let user = notifications_user(&p, true)?;
        let url = format!("{}/notifications", b.api().config().api_base);
        deliver_summaries(&*b, &p, user, None, &q, raw_query.as_deref(), &headers, url).await
    })
    .await
}

/// GET /repositories/{id}/notifications (240-254).
pub async fn list_repo<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw_query): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let user = notifications_user(&p, false)?;
        control_access(b.api(), &p, &repo, Action::ReadRefs)?;
        let url = format!("{}/repositories/{}/notifications", b.api().config().api_base, id);
        deliver_summaries(&*b, &p, user, Some(repo.id), &q, raw_query.as_deref(), &headers, url).await
    })
    .await
}

/// The mark-as-read body (62-88, 270-290): `unread` or `read: false` is a
/// no-op 204; otherwise everything updated before `last_read_at` (default
/// now) is marked read, 205.
async fn mark_read_body<B: NotifyBackend>(b: &B, user: UserId, repo: Option<RepoId>, body: &Bytes) -> R {
    let data = body_object(body)?;
    if truthy(data.get("unread")) || (data.contains_key("read") && !truthy(data.get("read"))) {
        return Ok(empty(StatusCode::NO_CONTENT));
    }
    let now = b.now();
    let time = match data.get("last_read_at") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => now,
        Some(Value::String(s)) if s.trim().is_empty() => now,
        Some(Value::String(s)) => UnixTime(parse_time(s).map_err(|e| time_error(e, None))?),
        Some(_) => return Err(time_error(TimeError::Unparseable, None)),
    };
    // `mark_as_read` (529-539). The 202 "marked in the background" answer
    // needs a store that can defer; see the crate report.
    b.entries().mark_all_read(user, time, repo, now).await.map_err(unavailable)?;
    Ok(empty(StatusCode::RESET_CONTENT))
}

/// PUT /notifications (54-89).
pub async fn mark_all<B: NotifyBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, body: Bytes) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let user = notifications_user(&p, true)?;
        mark_read_body(&*b, user, None, &body).await
    })
    .await
}

/// PUT /repositories/{id}/notifications (257-291).
pub async fn mark_repo<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let user = notifications_user(&p, false)?;
        control_access(b.api(), &p, &repo, Action::ReadRefs)?;
        mark_read_body(&*b, user, Some(repo.id), &body).await
    })
    .await
}

/// GET /notifications/threads: deprecated, 301 to /notifications (294-303,
/// `deliver_redirect!` delivery_dependency.rb:302-315).
pub async fn threads_redirect<B: NotifyBackend>(State(b): State<Arc<B>>) -> Response {
    let cfg = b.api().config();
    let url = format!("{}/notifications", cfg.api_base);
    let body = Obj::new()
        .set("message", "Moved Permanently")
        .set("url", &url)
        .set("documentation_url", &format!("{}/v3/activity/notifications/#list-your-notifications", cfg.docs_base));
    let res = json(StatusCode::MOVED_PERMANENTLY, &body);
    let mut res = with_header(res, header::LOCATION, &url);
    res.extensions_mut().insert(AcceptedScopes(ACCEPTED_SCOPES.to_vec()));
    res
}

// ---------------------------------------------------------------------------
// Threads

/// Thread endpoints with `forbid: true`: the caller, then read access to the
/// thread's repository (403 with the default forbid message).
fn thread_access<B: NotifyBackend>(b: &B, p: &Principal, summary: Option<&SummaryInfo>) -> Result<UserId, ApiError> {
    let user = notifications_user(p, true)?;
    match summary {
        Some(s) if readable(b, p, s.thread.repo) => Ok(user),
        _ => Err(ApiError::new(403, FORBID_MESSAGE)),
    }
}

/// GET /notifications/threads/{thread_id} (129-159).
pub async fn get_thread<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let summary = current_summary(&*b, &thread_id).ok_or_else(ApiError::not_found)?;
        let user = thread_access(&*b, &p, Some(&summary))?;
        let entry = b.entries().entry(user, summary.id).await.map_err(unavailable)?;
        let repo_json = b.lookups().simple_repository(summary.thread.repo).map(raw_text).ok_or_else(ApiError::not_found)?;
        let view = SummaryView {
            id: summary.id,
            unread: entry.as_ref().map(|e| e.state == EntryState::Unread),
            reason: entry.as_ref().and_then(|e| e.reason).map(|r| r.as_str()),
            updated_at: summary.updated_at,
            last_read_at: entry.as_ref().and_then(|e| e.last_read_at),
            thread: summary.thread.clone(),
        };
        let body = summary_hash(&*b, view, &repo_json).ok_or_else(ApiError::not_found)?;
        Ok(poll(json(StatusCode::OK, &body)))
    })
    .await
}

/// PATCH|POST /notifications/threads/{thread_id} (162-200): `status` absent
/// or "read" marks read (205); any other status is a 404.
pub async fn mark_thread_read<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        let data = body_object(&body)?;
        let summary = current_summary(&*b, &thread_id);
        match data.get("status") {
            None | Some(Value::Null) => {}
            Some(Value::String(s)) if s == "read" => {}
            Some(_) => return Err(ApiError::not_found()),
        }
        let p = who(&*b, &authed, &headers)?;
        let user = thread_access(&*b, &p, summary.as_ref())?;
        let summary = summary.expect("checked by thread_access");
        b.entries().mark(user, &[summary.id], Mark::Read, b.now()).await.map_err(unavailable)?;
        Ok(empty(StatusCode::RESET_CONTENT))
    })
    .await
}

/// DELETE /notifications/threads/{thread_id} (202-237): done, 204.
pub async fn mark_thread_done<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let summary = current_summary(&*b, &thread_id).ok_or_else(ApiError::not_found)?;
        let p = who(&*b, &authed, &headers)?;
        let user = thread_access(&*b, &p, Some(&summary))?;
        b.entries().mark(user, &[summary.id], Mark::Done, b.now()).await.map_err(unavailable)?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

// ---------------------------------------------------------------------------
// Thread subscriptions

/// GET /notifications/threads/{thread_id}/subscription (306-338): the row,
/// or 404 when there is none.
pub async fn get_thread_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let summary = current_summary(&*b, &thread_id).ok_or_else(ApiError::not_found)?;
        let user = thread_access(&*b, &p, Some(&summary))?;
        let sub = b.subscriptions().thread_subscription(user, &summary.thread).await.map_err(unavailable)?;
        match sub {
            Some(s) => Ok(json(StatusCode::OK, &thread_subscription_hash(&*b, Some(&s), summary.id))),
            None => Err(ApiError::not_found()),
        }
    })
    .await
}

/// `Notifications::Subscriptions.unsubscribe_from_thread`
/// (packages/notifications/app/models/notifications/subscriptions.rb:98-150):
/// an ignore row when the user watches the repository or the thread type,
/// otherwise the thread subscription is deleted.
async fn unsubscribe_from_thread<B: NotifyBackend>(b: &B, user: UserId, thread: &ThreadRef) -> Result<(), ApiError> {
    let subs = b.subscriptions();
    let repo_sub = subs.repository_subscription(user, thread.repo).await.map_err(unavailable)?;
    let watching = (repo_sub.subscribed && !repo_sub.muted) || repo_sub.thread_types.contains(&thread.thread_type);
    if watching {
        let existing = subs.thread_subscription(user, thread).await.map_err(unavailable)?;
        subs.put_thread_subscription(apply_ignore(existing, user, thread.clone(), b.now()))
            .await
            .map_err(unavailable)
    } else {
        subs.delete_thread_subscription(user, thread).await.map_err(unavailable)
    }
}

/// PUT /notifications/threads/{thread_id}/subscription (341-396).
pub async fn set_thread_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let summary = current_summary(&*b, &thread_id).ok_or_else(ApiError::not_found)?;
        let user = thread_access(&*b, &p, Some(&summary))?;
        let data = body_object(&body)?;
        if truthy(data.get("ignored")) && truthy(data.get("subscribed")) {
            return Ok(subscription_invalid(&*b));
        }
        let thread = &summary.thread;
        if truthy(data.get("ignored")) {
            unsubscribe_from_thread(&*b, user, thread).await?;
        } else {
            // `subscribe_to_thread(..., "manual")`; the service refuses while
            // the repository is muted (lib/newsies/service.rb:152-177).
            let subs = b.subscriptions();
            let repo_sub = subs.repository_subscription(user, thread.repo).await.map_err(unavailable)?;
            if !repo_sub.muted {
                let existing = subs.thread_subscription(user, thread).await.map_err(unavailable)?;
                let (reason, force) = subscribe_options("manual", None);
                let row = apply_subscribe(existing, user, thread.clone(), &reason, force, &[], b.now());
                subs.put_thread_subscription(row).await.map_err(unavailable)?;
            }
        }
        let sub = b.subscriptions().thread_subscription(user, thread).await.map_err(unavailable)?;
        Ok(json(StatusCode::OK, &thread_subscription_hash(&*b, sub.as_ref(), summary.id)))
    })
    .await
}

/// DELETE /notifications/threads/{thread_id}/subscription (399-430).
pub async fn delete_thread_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(thread_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        body_object(&body)?;
        let summary = current_summary(&*b, &thread_id);
        let p = who(&*b, &authed, &headers)?;
        let user = thread_access(&*b, &p, summary.as_ref())?;
        let summary = summary.expect("checked by thread_access");
        unsubscribe_from_thread(&*b, user, &summary.thread).await?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

// ---------------------------------------------------------------------------
// Repository subscriptions (watching)

async fn repo_for_user<B: NotifyBackend>(b: &B, p: &Principal, id: &str) -> Result<(UserId, RepoInfo), ApiError> {
    let repo = find_repo(b.api(), id).await?;
    let user = notifications_user(p, false)?;
    control_access(b.api(), p, &repo, Action::ReadRefs)?;
    Ok((user, repo))
}

/// GET /repositories/{id}/subscription (433-452): 404 unless watching or
/// ignoring (custom thread-type watches are ignored, as in legacy).
pub async fn get_repo_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let (user, repo) = repo_for_user(&*b, &p, &id).await?;
        let sub = b.subscriptions().repository_subscription(user, repo.id).await.map_err(unavailable)?;
        if sub.subscribed || sub.muted {
            Ok(json(StatusCode::OK, &repository_subscription_hash(&*b, &sub, &repo)))
        } else {
            Err(ApiError::not_found())
        }
    })
    .await
}

/// PUT /repositories/{id}/subscription (455-497): `ignored` mutes,
/// anything else watches; both is a 422.
pub async fn set_repo_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        let p = who(&*b, &authed, &headers)?;
        let (user, repo) = repo_for_user(&*b, &p, &id).await?;
        let data = body_object(&body)?;
        if truthy(data.get("ignored")) && truthy(data.get("subscribed")) {
            return Ok(subscription_invalid(&*b));
        }
        let level = if truthy(data.get("ignored")) { WatchLevel::Ignoring } else { WatchLevel::Watching };
        let subs = b.subscriptions();
        let existing = subs.repository_subscription(user, repo.id).await.map_err(unavailable)?;
        let mut next = RepositorySubscription::from_level(&level, b.now());
        if (existing.subscribed || existing.muted) && existing.created_at.is_some() {
            next.created_at = existing.created_at;
        }
        subs.put_repository_subscription(user, repo.id, next).await.map_err(unavailable)?;
        let sub = subs.repository_subscription(user, repo.id).await.map_err(unavailable)?;
        Ok(json(StatusCode::OK, &repository_subscription_hash(&*b, &sub, &repo)))
    })
    .await
}

/// DELETE /repositories/{id}/subscription (500-526).
pub async fn delete_repo_subscription<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, true, async {
        body_object(&body)?;
        let p = who(&*b, &authed, &headers)?;
        let (user, repo) = repo_for_user(&*b, &p, &id).await?;
        b.subscriptions()
            .put_repository_subscription(user, repo.id, RepositorySubscription::default())
            .await
            .map_err(unavailable)?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// GET /repositories/{id}/subscribers
/// (repository_activity_subscriptions.rb:134-170): users watching, paged.
/// Integrations and fine-grained tokens are allowed.
pub async fn watchers<B: NotifyBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw_query): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, false, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        control_access(b.api(), &p, &repo, Action::ReadRefs)?;
        let subs = b.subscriptions().list_subscribers(repo.id).await.map_err(unavailable)?;
        let users: Vec<Box<RawValue>> = subs
            .iter()
            .filter(|s| !s.ignored)
            .filter_map(|s| b.lookups().user(s.user).map(raw_text))
            .collect();
        let mut pager = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
        pager.collection_size = Some(users.len() as u64);
        let page: Vec<&Box<RawValue>> = users.iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();
        let res = json(StatusCode::OK, &page);
        let url = format!("{}/repositories/{}/subscribers", b.api().config().api_base, id);
        Ok(link(res, &pager, url, raw_query.as_deref()))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleans() {
        assert!(parse_bool(Some(&"true".to_string())));
        assert!(parse_bool(Some(&"yes".to_string())));
        assert!(!parse_bool(Some(&"0".to_string())));
        assert!(!parse_bool(Some(&String::new())));
        assert!(!parse_bool(None));
    }
}
