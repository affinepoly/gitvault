//! Issue events (app/api/issue_events.rb).

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;

use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::Authed;
use gitvault_api::Backend;
use gitvault_issues::{Issue, IssueStore};
use gitvault_timeline::event::IssueEvent;
use gitvault_timeline::ids::UserId;
use gitvault_timeline::ports::EventStore;

use crate::json::{event_hash, J};
use crate::request::{
    ctx, domain, ensure_enabled, int_id, issue_by_number, issues_error, read_access, respond, Ctx, Pager, Result,
    PAGINATION_LIMIT,
};
use crate::{IssueAccess, TimelineBackend};

const RESOURCE: &str = "IssueEvent";

/// The issue event loader's actor checks (issue_event.rb loader:87-107):
/// events by spammy actors are hidden unless allowlisted or the viewer's own.
pub fn event_visible<B: TimelineBackend>(b: &B, e: &IssueEvent, viewer: Option<UserId>) -> bool {
    match e.actor_id {
        Some(a) => !b.is_spammy(a) || e.event.shown_for_spammy_actor() || viewer == Some(a),
        None => true,
    }
}

/// Every event of the repository with its issue.
async fn repo_events<B: TimelineBackend>(b: &B, c: &Ctx) -> Result<Vec<(IssueEvent, Issue)>> {
    let mut out = Vec::new();
    for issue in b.issues().list_issues(c.repo.id).await.map_err(issues_error)? {
        for e in b.events().list_for_issue(issue.id).await.map_err(|e| domain(RESOURCE, e))? {
            out.push((e, issue.clone()));
        }
    }
    Ok(out)
}

/// issues/list-events (issue_events.rb:13-64). Classic project events are
/// left out (`event_types_to_exclude`: `:list_projects` is not modelled),
/// and pull request events on issues.
pub async fn list_for_issue<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let issue = issue_by_number(&*b, &c, &number).await?;
        read_access(&*b, &c, issue.is_pull_request())?;
        ensure_enabled(&c, &issue)?;
        let v = c.p.actor_id().map(UserId);
        let mut rows: Vec<IssueEvent> = b
            .events()
            .list_for_issue(issue.id)
            .await
            .map_err(|e| domain(RESOURCE, e))?
            .into_iter()
            .filter(|e| !e.event.is_project_classic())
            .filter(|e| issue.is_pull_request() || !e.event.is_pull_request())
            .filter(|e| event_visible(&*b, e, v))
            .collect();
        // `placeholders.sort_by(&:sort_key)`: time, then id.
        rows.sort_by_key(|e| (e.created_at, e.id));
        let mut pager = Pager::new(&q);
        let mut body = Vec::new();
        for e in pager.slice(rows) {
            body.push(event_hash(&*b, &c.repo, &e, None, false).await.into());
        }
        Ok(pager.respond(b.api().config(), &uri, &J::A(body)))
    })
    .await
}

/// issues/list-events-for-repo (issue_events.rb:66-113): newest first
/// (`created_at DESC, id DESC`); only pull request events when issues are
/// disabled; each event carries its `issue`.
pub async fn list_for_repo<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let issues_read = b.permits(&c.p, IssueAccess::Read, &c.repo, false);
        let pulls_read = b.permits(&c.p, IssueAccess::Read, &c.repo, true);
        if !issues_read && !pulls_read {
            return Err(ApiError::not_found().into());
        }
        let mut pager = Pager::new(&q);
        pager.cap(PAGINATION_LIMIT)?;
        let only_prs = !issues_read || !c.settings.has_issues;
        let only_issues = !pulls_read;
        let mut rows: Vec<(IssueEvent, Issue)> = repo_events(&*b, &c)
            .await?
            .into_iter()
            .filter(|(_, i)| !(only_prs && !i.is_pull_request()) && !(only_issues && i.is_pull_request()))
            .collect();
        rows.sort_by_key(|(e, _)| std::cmp::Reverse((e.created_at, e.id)));
        let mut body = Vec::new();
        for (e, issue) in pager.slice(rows) {
            body.push(event_hash(&*b, &c.repo, &e, Some(&issue), false).await.into());
        }
        Ok(pager.respond(b.api().config(), &uri, &J::A(body)))
    })
    .await
}

/// issues/get-event (issue_events.rb:116-142).
pub async fn get_one<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, event_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let want = int_id(&event_id);
        let v = c.p.actor_id().map(UserId);
        let (e, issue) = repo_events(&*b, &c)
            .await?
            .into_iter()
            .find(|(e, _)| e.id.0 == want)
            .filter(|(e, _)| event_visible(&*b, e, v))
            .ok_or_else(ApiError::not_found)?;
        read_access(&*b, &c, issue.is_pull_request())?;
        ensure_enabled(&c, &issue)?;
        let body = event_hash(&*b, &c.repo, &e, Some(&issue), false).await;
        Ok(json_response(StatusCode::OK, &body))
    })
    .await
}
