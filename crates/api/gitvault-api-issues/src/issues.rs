//! Issue endpoints (`app/api/issues.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value};

use gitvault_api::shared::request::Authed;
use gitvault_authz::RepoRole;
use gitvault_issues::ids::{MilestoneId, UserId};
use gitvault_issues::permissions::can;
use gitvault_issues::{Issue, IssueAction, IssueError, IssueState, IssueStore, NewIssue, StateReason};

use crate::access::{deny_write, ensure_writable, find_issue, read_ctx, Ctx};
use crate::body::{empty, ok, IssueOpts, Page, Renderer};
use crate::error::{api_error, domain, internal, invalid_request, msg, not_found, opt_string, parse_object, ErrorEntry, Failure, Result};
use crate::labels::labels_for;
use crate::IssuesBackend;

pub(crate) async fn run(cfg: &gitvault_api::ApiConfig, work: impl std::future::Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

fn full() -> IssueOpts {
    IssueOpts { full: true, repositories: false }
}

/// Renders the stored row, so what the store owns (timestamps, the comment
/// counter) is current after a save.
pub(crate) async fn render_one<B: IssuesBackend>(b: &B, ctx: &Ctx, issue: &Issue, opts: IssueOpts, status: StatusCode) -> Result<Response> {
    let r = Renderer::load(b, &ctx.repo, &ctx.principal).await?;
    let stored = b.issues().issue_by_id(issue.id).await.map_err(internal)?;
    Ok(ok(status, &r.issue(b, &ctx.repo, stored.as_ref().unwrap_or(issue), opts).await?))
}

// ------------------------------------------------------------- list

/// issues/list-for-repo: `GET /repositories/:repository_id/issues`
/// (issues.rb:876-1037).
pub async fn list<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let state = q.get("state").map(String::as_str);
        if let Some(s) = state {
            if !matches!(s, "open" | "closed" | "all") {
                return Err(api_error("Issue", "state", "invalid", Some(Value::String(s.to_owned()))));
            }
        }
        let store = b.issues();
        let renderer = Renderer::load(&*b, &ctx.repo, &ctx.principal).await?;
        let mut rows = store.list_issues(ctx.repo.id).await.map_err(internal)?;

        // Default state filter is open (issues.rb:938-941).
        match state.unwrap_or("open") {
            "open" => rows.retain(|i| i.state == IssueState::Open),
            "closed" => rows.retain(|i| i.state == IssueState::Closed),
            _ => {}
        }
        if let Some(labels) = q.get("labels").filter(|s| !s.is_empty()) {
            let wanted: Vec<String> = labels.split(',').map(|s| s.trim().to_lowercase()).collect();
            rows.retain(|i| {
                let have: Vec<String> = renderer.issue_labels(i).iter().map(|l| l.lowercase_name()).collect();
                wanted.iter().all(|w| have.contains(w))
            });
        }
        if let Some(m) = q.get("milestone") {
            match m.as_str() {
                "*" => rows.retain(|i| i.milestone.is_some()),
                "none" => rows.retain(|i| i.milestone.is_none()),
                n => {
                    let id = match n.parse::<u64>() {
                        Ok(num) => store.milestone(ctx.repo.id, num).await.map_err(internal)?.map(|m| m.id),
                        Err(_) => None,
                    };
                    rows.retain(|i| id.is_some() && i.milestone == id);
                }
            }
        }
        if let Some(a) = q.get("assignee") {
            match a.as_str() {
                "*" => rows.retain(|i| !i.assignees.is_empty()),
                "none" => rows.retain(|i| i.assignees.is_empty()),
                login => {
                    let u = b.user_by_login(login);
                    rows.retain(|i| u.is_some_and(|u| i.assignees.contains(&u)));
                }
            }
        }
        if let Some(c) = q.get("creator") {
            let u = b.user_by_login(c);
            rows.retain(|i| u == Some(i.author));
        }
        // Sort (issues.rb:920-925): created (default), updated, comments;
        // desc by default. Ties break on the number (creation order).
        let asc = q.get("direction").map(String::as_str) == Some("asc");
        match q.get("sort").map(String::as_str) {
            Some("updated") => rows.sort_by_key(|i| (i.updated_at, i.number.0)),
            Some("comments") => rows.sort_by_key(|i| (i.comments, i.number.0)),
            _ => rows.sort_by_key(|i| (i.created_at, i.number.0)),
        }
        if !asc {
            rows.reverse();
        }

        let page = Page::new(&q, rows.len());
        let mut out = Vec::new();
        for i in page.slice(&rows) {
            out.push(renderer.issue(&*b, &ctx.repo, i, full()).await?);
        }
        Ok(page.respond(&out, format!("{}/repositories/{}/issues", cfg.api_base, id), raw.as_deref()))
    })
    .await
}

// ------------------------------------------------------------- get

/// issues/get: `GET /repositories/:repository_id/issues/:issue_number`
/// (issues.rb:1199-1227).
pub async fn get_one<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let issue = find_issue(&*b, &ctx, &number).await?;
        render_one(&*b, &ctx, &issue, full(), StatusCode::OK).await
    })
    .await
}

// ------------------------------------------------------------- create

/// Logins from `assignee`/`assignees` (`Array.wrap(...).filter(&:present?)`);
/// every one must resolve (issues.rb:1080-1090), else 422 on the key.
fn resolve_logins<B: IssuesBackend>(b: &B, key: &'static str, raw: &Value) -> Result<Vec<UserId>> {
    let items: Vec<&Value> = match raw {
        Value::Null => vec![],
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    let logins: Vec<String> = items
        .into_iter()
        .filter_map(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            Value::Null | Value::Bool(false) => None,
            Value::String(_) => None,
            other => Some(other.to_string()),
        })
        .collect();
    let found: Vec<UserId> = logins.iter().filter_map(|l| b.user_by_login(l)).collect();
    if found.len() != logins.len() {
        return Err(api_error("Issue", key, "invalid", Some(raw.clone())));
    }
    Ok(found)
}

/// `find_or_error!(data["milestone"], :milestone)` (issues.rb:1092-1094).
async fn resolve_milestone<B: IssuesBackend>(b: &B, ctx: &Ctx, raw: &Value) -> Result<Option<MilestoneId>> {
    let number = match raw {
        Value::Null => return Ok(None),
        Value::Number(n) => n.as_f64().map(|f| f as u64),
        Value::String(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    };
    let found = match number {
        Some(n) => b.issues().milestone(ctx.repo.id, n).await.map_err(internal)?.map(|m| m.id),
        None => None,
    };
    found.map(Some).ok_or_else(|| api_error("Issue", "milestone", "invalid", Some(raw.clone())))
}

fn title_of(data: &Map<String, Value>) -> Result<Option<String>> {
    match data.get("title") {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(invalid_request("For 'properties/title', the value is not a string or integer.")),
    }
}

/// Validation failures on create: `api_error(:Issue, attr, :invalid,
/// message: full_message.downcase, value: nil)` (issues.rb:1170-1174).
fn create_invalid(e: IssueError) -> Failure {
    match e {
        IssueError::Invalid(v) => Failure::Errors {
            status: 422,
            message: None,
            errors: v
                .iter()
                .map(|e| ErrorEntry::Api {
                    message: Some(format!("{} {}", e.field.replace('_', " "), e.message).to_lowercase()),
                    value: Some(Value::Null),
                    resource: "Issue",
                    field: e.field,
                    code: "invalid",
                })
                .collect(),
        },
        other => domain("Issue", other),
    }
}

/// issues/create: `POST /repositories/:repository_id/issues` (issues.rb:1040-1196).
pub async fn create<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        // control_access :open_issue (no challenge, no forbid): 404.
        let Some(actor) = ctx.actor() else { return Err(not_found()) };
        ensure_writable(&ctx.repo)?;
        let data = parse_object(&body)?;
        let Some(title) = title_of(&data)? else {
            return Err(invalid_request("\"title\" wasn't supplied."));
        };
        let text = opt_string(&data, "body")?;

        if data.contains_key("assignee") && data.contains_key("assignees") {
            return Err(msg(422, "You cannot pass both `assignee` and `assignees`. Only one may be provided."));
        }
        let mut assignees = Vec::new();
        for key in ["assignee", "assignees"] {
            if let Some(raw) = data.get(key) {
                assignees = resolve_logins(&*b, key, raw)?;
                if key == "assignee" {
                    assignees.truncate(1);
                }
            }
        }
        let milestone = resolve_milestone(&*b, &ctx, data.get("milestone").unwrap_or(&Value::Null)).await?;
        let labels = labels_for(&*b, &ctx, data.get("labels").unwrap_or(&Value::Null)).await?;

        let mut new = NewIssue::new(ctx.repo.id, actor, title);
        new.body = text;
        // Labels, assignees and milestone need triage (issues_access.rb:126-133);
        // the domain drops them otherwise.
        if ctx.at_least(RepoRole::Triage) {
            let assignable = b.assignable_users(ctx.repo.id);
            if assignees.iter().any(|u| !assignable.contains(u)) {
                let key = if data.contains_key("assignee") { "assignee" } else { "assignees" };
                return Err(api_error("Issue", key, "invalid", data.get(key).cloned()));
            }
            new.labels = labels.iter().map(|l| l.id).collect();
            new.assignees = assignees;
            new.milestone = milestone;
        }
        let issue = b.issues().create_issue(new, b.assignee_limit(ctx.repo.id)).await.map_err(create_invalid)?;
        render_one(&*b, &ctx, &issue, full(), StatusCode::CREATED).await
    })
    .await
}

// ------------------------------------------------------------- update

/// `Issue.state_reasons`.
fn reason_is_valid(v: &Value) -> Option<Option<StateReason>> {
    match v {
        Value::Null => Some(None),
        Value::String(s) => StateReason::parse(s).map(Some),
        _ => None,
    }
}

/// issues/update: `PATCH|POST /repositories/:repository_id/issues/:issue_number`
/// (issues.rb:1229-2120). Issue types, fields, suggestions/intents and
/// duplicate marking are not ported.
pub async fn update<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let mut issue = find_issue(&*b, &ctx, &number).await?;
        let Some(access) = ctx.access() else { return Err(deny_write(&*b, &ctx)) };
        // control_access :custom_role_update_issue (issues.rb:1244-1251).
        if issue.author != access.user && !ctx.at_least(RepoRole::Triage) {
            return Err(deny_write(&*b, &ctx));
        }
        ensure_writable(&ctx.repo)?;
        let mut data = parse_object(&body)?;

        // COLLAB_ONLY_ATTRIBUTES (issues.rb:586, 1262-1266).
        if !can(&access, IssueAction::SetCollabOnlyAttributesOnCreate, &issue) {
            for k in ["assignee", "assignees", "labels", "milestone", "type", "issue_field_values"] {
                data.remove(k);
            }
        }
        // can_edit_content? (issues.rb:1275-1279, 2484-2493).
        if !can(&access, IssueAction::EditTitleBody, &issue) {
            data.remove("title");
            data.remove("body");
        }

        // state_reason (issues.rb:1833-1838): "completed" is dropped.
        let mut reason: Option<StateReason> = None;
        if let Some(v) = data.get("state_reason") {
            if v.as_str() == Some("completed") {
                data.remove("state_reason");
            } else {
                match reason_is_valid(v) {
                    Some(r) => reason = r,
                    None => return Err(msg(422, "Please specify a valid state reason.")),
                }
            }
        }
        // state as a string or {value: ...} (issues.rb:1843-1868).
        let state: Option<String> = match data.get("state") {
            Some(Value::Object(o)) => match o.get("value").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                Some(s) => Some(s.to_owned()),
                None => return Err(msg(422, "state.value is required when state is provided as an object.")),
            },
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };

        if data.contains_key("assignee") && data.contains_key("assignees") {
            return Err(msg(422, "You cannot pass both `assignee` and `assignees`. Only one may be provided."));
        }
        for key in ["assignee", "assignees"] {
            if let Some(raw) = data.get(key) {
                let mut users = resolve_logins(&*b, key, raw)?;
                if key == "assignee" {
                    users.truncate(1);
                }
                issue.set_assignees(users, b.assignee_limit(ctx.repo.id)).map_err(|e| domain("Issue", e))?;
            }
        }
        // milestone (issues.rb:1581-1594): a blank value clears it.
        match data.get("milestone") {
            None => {}
            Some(Value::Null) => issue.milestone = None,
            Some(Value::String(s)) if s.is_empty() => issue.milestone = None,
            Some(raw) => issue.milestone = resolve_milestone(&*b, &ctx, raw).await?,
        }
        if let Some(raw) = data.get("labels") {
            if !raw.is_null() {
                let labels = labels_for(&*b, &ctx, raw).await?;
                issue.set_labels(labels.iter().map(|l| l.id).collect()).map_err(|e| domain("Issue", e))?;
            }
        }
        let title = title_of(&data)?;
        let text = if data.contains_key("body") { Some(opt_string(&data, "body")?) } else { None };
        Issue::validate_edit(title.as_deref(), text.as_ref().and_then(|t| t.as_deref())).map_err(|e| domain("Issue", e))?;
        if let Some(t) = title {
            issue.title = t;
        }
        if let Some(t) = text {
            issue.body = t;
        }

        if let Some(s) = state {
            let lower = s.to_lowercase();
            if lower.starts_with("close") {
                let changing = reason != issue.state_reason;
                if issue.state == IssueState::Open || changing {
                    if issue.state == IssueState::Closed && changing && !can(&access, IssueAction::Reopen, &issue) {
                        return Err(msg(403, "Insufficient permissions to update the state_reason."));
                    }
                    if can(&access, IssueAction::Close, &issue) {
                        issue.close(access.user, reason).map_err(|e| domain("Issue", e))?;
                    }
                }
            } else if lower.starts_with("open") && issue.state == IssueState::Closed && can(&access, IssueAction::Reopen, &issue) {
                issue.reopen().map_err(|e| domain("Issue", e))?;
            }
        }

        b.issues().save_issue(&issue).await.map_err(|e| domain("Issue", e))?;
        render_one(&*b, &ctx, &issue, full(), StatusCode::OK).await
    })
    .await
}

// ------------------------------------------------------------- lock

/// issues/lock: `PUT /repositories/:repository_id/issues/:issue_number/lock`
/// (issues.rb:2132-2193). Optional `lock_reason`.
pub async fn lock<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let mut issue = find_issue(&*b, &ctx, &number).await?;
        let allowed = ctx.access().is_some_and(|a| can(&a, IssueAction::Lock, &issue));
        if !allowed {
            return Err(deny_write(&*b, &ctx));
        }
        ensure_writable(&ctx.repo)?;
        let data = parse_object(&body)?;
        let reason = opt_string(&data, "lock_reason")?.filter(|s| !s.is_empty());
        issue.lock(reason.as_deref()).map_err(|e| domain("Issue", e))?;
        b.issues().save_issue(&issue).await.map_err(|e| domain("Issue", e))?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// issues/unlock: `DELETE /repositories/:repository_id/issues/:issue_number/lock`
/// (issues.rb:2210-2259).
pub async fn unlock<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let mut issue = find_issue(&*b, &ctx, &number).await?;
        let allowed = ctx.access().is_some_and(|a| can(&a, IssueAction::Unlock, &issue));
        if !allowed {
            return Err(deny_write(&*b, &ctx));
        }
        ensure_writable(&ctx.repo)?;
        if issue.unlock() {
            b.issues().save_issue(&issue).await.map_err(|e| domain("Issue", e))?;
        }
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}
