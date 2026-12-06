//! Milestone endpoints (`app/api/milestones.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value};

use gitvault_api::shared::request::Authed;
use gitvault_issues::milestone::DueOn;
use gitvault_issues::permissions::{can_close_milestone, can_delete_label_or_milestone, can_manage_milestones};
use gitvault_issues::{IssueError, IssueStore, Milestone, MilestoneSpec, MilestoneState};

use crate::access::{ensure_writable, parse_number, read_ctx, Ctx};
use crate::body::{empty, milestone_body, ok, Page};
use crate::error::{domain, internal, invalid_request, not_found, opt_string, parse_object, Result};
use crate::issues::run;
use crate::IssuesBackend;

fn invalid(field: &'static str, message: &str) -> crate::error::Failure {
    domain("Milestone", IssueError::invalid(field, message))
}

/// `due_on=`: the date part of an ISO 8601 time (milestone.rb:250-256).
fn parse_due_on(v: &Value) -> Result<Option<DueOn>> {
    let s = match v {
        Value::Null => return Ok(None),
        Value::String(s) if s.is_empty() => return Ok(None),
        Value::String(s) => s,
        _ => return Err(invalid("due_on", "is invalid")),
    };
    let date = s.get(..10).unwrap_or("");
    let parts: Vec<&str> = date.split('-').collect();
    let parsed = match parts.as_slice() {
        [y, m, d] if y.len() == 4 && m.len() == 2 && d.len() == 2 => {
            match (y.parse::<i32>(), m.parse::<u8>(), d.parse::<u8>()) {
                (Ok(year), Ok(month), Ok(day)) if (1..=12).contains(&month) && (1..=31).contains(&day) => {
                    Some(DueOn { year, month, day })
                }
                _ => None,
            }
        }
        _ => None,
    };
    parsed.map(Some).ok_or_else(|| invalid("due_on", "is invalid"))
}

fn parse_state(data: &Map<String, Value>) -> Result<Option<MilestoneState>> {
    match opt_string(data, "state")? {
        None => Ok(None),
        Some(s) => MilestoneState::parse(&s).map(Some).ok_or_else(|| invalid("state", "is not included in the list")),
    }
}

async fn find<B: IssuesBackend>(b: &B, ctx: &Ctx, number: &str) -> Result<Milestone> {
    let n = parse_number(number)?;
    b.issues().milestone(ctx.repo.id, n).await.map_err(internal)?.ok_or_else(not_found)
}

/// issues/list-milestones: `GET /repositories/:repository_id/milestones`
/// (milestones.rb:11-37). `state` open (default), closed, all; `sort`
/// due_on (default) or completeness; `direction` asc (default) or desc.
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
        let mut rows = b.issues().list_milestones(ctx.repo.id).await.map_err(internal)?;
        match q.get("state").map(String::as_str) {
            Some("all") => {}
            Some(s) if s.contains("close") => rows.retain(|m| m.state == MilestoneState::Closed),
            _ => rows.retain(|m| m.state == MilestoneState::Open),
        }
        let desc = q.get("direction").map(String::as_str) == Some("desc");
        if q.get("sort").map(String::as_str) == Some("completeness") {
            rows.sort_by(|a, b| a.progress_percentage().total_cmp(&b.progress_percentage()).then(a.number.cmp(&b.number)));
        } else {
            // Milestones without a due date sort last.
            rows.sort_by_key(|m| (m.due_on.is_none(), m.due_on, m.number));
        }
        if desc {
            rows.reverse();
        }
        let page = Page::new(&q, rows.len());
        let out: Vec<_> = page.slice(&rows).iter().map(|m| milestone_body(&*b, &ctx.repo, m)).collect();
        Ok(page.respond(&out, format!("{}/repositories/{}/milestones", cfg.api_base, id), raw.as_deref()))
    })
    .await
}

/// issues/create-milestone: `POST /repositories/:repository_id/milestones`
/// (milestones.rb:40-67).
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
        // control_access :create_milestone, no forbid: 404.
        let Some(actor) = ctx.actor().filter(|_| can_manage_milestones(ctx.role)) else { return Err(not_found()) };
        ensure_writable(&ctx.repo)?;
        let data = parse_object(&body)?;
        let Some(title) = opt_string(&data, "title")? else { return Err(invalid_request("\"title\" wasn't supplied.")) };
        let spec = MilestoneSpec {
            title,
            description: opt_string(&data, "description")?,
            state: parse_state(&data)?,
            due_on: parse_due_on(data.get("due_on").unwrap_or(&Value::Null))?,
        };
        let m = b.issues().create_milestone(ctx.repo.id, spec, actor).await.map_err(|e| domain("Milestone", e))?;
        Ok(ok(StatusCode::CREATED, &milestone_body(&*b, &ctx.repo, &m)))
    })
    .await
}

/// issues/get-milestone: `GET /repositories/:repository_id/milestones/:milestone_number`
/// (milestones.rb:70-92).
pub async fn get_one<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let m = find(&*b, &ctx, &number).await?;
        Ok(ok(StatusCode::OK, &milestone_body(&*b, &ctx.repo, &m)))
    })
    .await
}

/// issues/update-milestone: `PATCH|POST /repositories/:repository_id/milestones/:milestone_number`
/// (milestones.rb:95-131). Closing or reopening needs write (milestone.rb:296-307).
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
        if ctx.actor().is_none() || !can_manage_milestones(ctx.role) {
            return Err(not_found());
        }
        ensure_writable(&ctx.repo)?;
        let m = find(&*b, &ctx, &number).await?;
        let data = parse_object(&body)?;
        let state = parse_state(&data)?;
        if state.is_some_and(|s| s != m.state) && !can_close_milestone(ctx.role) {
            return Err(invalid("state", "cannot be changed"));
        }
        let spec = MilestoneSpec {
            title: opt_string(&data, "title")?.unwrap_or(m.title.clone()),
            description: if data.contains_key("description") { opt_string(&data, "description")? } else { m.description.clone() },
            state: Some(state.unwrap_or(m.state)),
            due_on: match data.get("due_on") {
                Some(v) => parse_due_on(v)?,
                None => m.due_on,
            },
        };
        let updated = b.issues().update_milestone(m.id, spec).await.map_err(|e| domain("Milestone", e))?;
        Ok(ok(StatusCode::OK, &milestone_body(&*b, &ctx.repo, &updated)))
    })
    .await
}

/// issues/delete-milestone: `DELETE /repositories/:repository_id/milestones/:milestone_number`
/// (milestones.rb:134-159).
pub async fn delete<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        if ctx.actor().is_none() || !can_delete_label_or_milestone(ctx.role) {
            return Err(not_found());
        }
        ensure_writable(&ctx.repo)?;
        let m = find(&*b, &ctx, &number).await?;
        b.issues().delete_milestone(m.id).await.map_err(internal)?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}
