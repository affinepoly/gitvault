//! Assignee endpoints (`app/api/issues.rb:2262-2290`, `app/api/issue_assignees.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_issues::ids::UserId;
use gitvault_issues::permissions::can;
use gitvault_issues::{Issue, IssueAction, IssueStore};

use crate::access::{deny_public, ensure_writable, find_issue, read_ctx, Ctx};
use crate::body::{empty, IssueOpts, Page};
use crate::error::{domain, msg, not_found, parse_object, Result};
use crate::issues::{render_one, run};
use crate::IssuesBackend;

fn can_be_assigned<B: IssuesBackend>(b: &B, ctx: &Ctx, login: &str) -> bool {
    b.user_by_login(login).is_some_and(|u| b.assignable_users(ctx.repo.id).contains(&u))
}

/// issues/list-assignees: `GET /repositories/:repository_id/assignees` (issues.rb:2262-2274).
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
        let users = b.assignable_users(ctx.repo.id);
        let page = Page::new(&q, users.len());
        let out: Vec<Value> = page.slice(&users).iter().map(|u| b.user_json(*u)).collect();
        Ok(page.respond(&out, format!("{}/repositories/{}/assignees", cfg.api_base, id), raw.as_deref()))
    })
    .await
}

/// issues/check-user-can-be-assigned: `GET /repositories/:repository_id/assignees/:username`
/// (issues.rb:2276-2288).
pub async fn check<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        if can_be_assigned(&*b, &ctx, &username) {
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(not_found())
        }
    })
    .await
}

/// issues/check-user-can-be-assigned-to-issue:
/// `GET /repositories/:repository_id/issues/:issue_number/assignees/:username`
/// (issue_assignees.rb:289-308). Commenters are not modelled, so this is the
/// repository's assignees.
pub async fn check_for_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, username)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        find_issue(&*b, &ctx, &number).await?;
        if can_be_assigned(&*b, &ctx, &username) {
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(msg(404, "User cannot be assigned to this issue."))
        }
    })
    .await
}

/// `lookup_assignees_by_login`: unknown logins (and, when adding,
/// unassignable users) are dropped.
fn requested<B: IssuesBackend>(b: &B, ctx: &Ctx, body: &[u8], only_assignable: bool) -> Result<Vec<UserId>> {
    let data = parse_object(body)?;
    let logins: Vec<String> = match data.get("assignees") {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => vec![],
    };
    let assignable = b.assignable_users(ctx.repo.id);
    Ok(logins.iter().filter_map(|l| b.user_by_login(l)).filter(|u| !only_assignable || assignable.contains(u)).collect())
}

async fn assignee_write<B: IssuesBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    number: &str,
) -> Result<(Ctx, Issue)> {
    let ctx = read_ctx(b, auth, headers, id).await?;
    let issue = find_issue(b, &ctx, number).await?;
    // control_access :add_assignee / :remove_assignee, challenge and forbid
    // when public (issue_assignees.rb:45-51, 227-233).
    if !ctx.access().is_some_and(|a| can(&a, IssueAction::Assign, &issue)) {
        return Err(deny_public(b, &ctx));
    }
    ensure_writable(&ctx.repo)?;
    Ok((ctx, issue))
}

/// issues/add-assignees: `POST /repositories/:repository_id/issues/:issue_number/assignees`
/// (issue_assignees.rb:35-198). 201 with the issue.
pub async fn add<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (ctx, mut issue) = assignee_write(&*b, &auth, &headers, &id, &number).await?;
        let mut users = issue.assignees.clone();
        users.extend(requested(&*b, &ctx, &body, true)?);
        issue.set_assignees(users, b.assignee_limit(ctx.repo.id)).map_err(|e| domain("Issue", e))?;
        b.issues().save_issue(&issue).await.map_err(|e| domain("Issue", e))?;
        render_one(&*b, &ctx, &issue, IssueOpts::default(), StatusCode::CREATED).await
    })
    .await
}

/// issues/remove-assignees: `DELETE /repositories/:repository_id/issues/:issue_number/assignees`
/// (issue_assignees.rb:217-286). 200 with the issue.
pub async fn remove<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (ctx, mut issue) = assignee_write(&*b, &auth, &headers, &id, &number).await?;
        let gone = requested(&*b, &ctx, &body, false)?;
        issue.assignees.retain(|u| !gone.contains(u));
        b.issues().save_issue(&issue).await.map_err(|e| domain("Issue", e))?;
        render_one(&*b, &ctx, &issue, IssueOpts::default(), StatusCode::OK).await
    })
    .await
}
