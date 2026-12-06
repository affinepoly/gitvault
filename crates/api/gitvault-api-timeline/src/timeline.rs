//! The issue timeline (app/api/issue_timeline.rb).

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_api::Backend;
use gitvault_timeline::event::EventType;
use gitvault_timeline::ports::{CommentStore, EventStore};
use gitvault_timeline::timeline::{assemble, ItemRef, TimelineQuery, Visibility};

use crate::comments::{facts, viewer};
use crate::json::{comment_hash, event_hash, CommentShape, J};
use crate::request::{ctx, domain, ensure_enabled, issue_by_number, read_access, respond, Pager, Result};
use crate::TimelineBackend;

/// `REST_EVENT_TO_ITEM_TYPE` (issue_timeline.rb:15-22).
const REST_EVENT_TO_ITEM_TYPE: [(&str, &str); 6] = [
    ("commented", "IssueComment"),
    ("cross-referenced", "CrossReferencedEvent"),
    ("committed", "PullRequestCommit"),
    ("reviewed", "PullRequestReview"),
    ("line-commented", "PullRequestReviewThread"),
    ("commit-commented", "PullRequestCommitCommentThread"),
];

/// `excluded_timeline_event_names!` / `timeline_filter_options!`
/// (issue_timeline.rb:82-103).
fn filter_options(q: &HashMap<String, String>) -> Result<TimelineQuery> {
    let mut out = TimelineQuery::default();
    let Some(raw) = q.get("exclude").filter(|s| !s.trim().is_empty()) else { return Ok(out) };
    let mut names: Vec<String> = Vec::new();
    for n in raw.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    for n in &names {
        let item = REST_EVENT_TO_ITEM_TYPE.iter().find(|(k, _)| k == n);
        match (EventType::parse(n), item) {
            (Some(t), _) => out.exclude_event_types.push(t),
            (None, Some((_, ty))) => out.exclude_item_types.push((*ty).to_owned()),
            (None, None) => return Err(ApiError::new(400, format!("Unsupported exclude event '{n}' passed")).into()),
        }
    }
    Ok(out)
}

/// issues/list-events-for-timeline (issue_timeline.rb:29-73). Comments and
/// events come from this crate's stores; cross references, pull request
/// commits, reviews and review threads from
/// [`TimelineBackend::extra_timeline_items`], merged in sort order.
pub async fn list<B: TimelineBackend>(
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
        let query = filter_options(&q)?;
        let comments = b.comments().list_for_issue(issue.id).await.map_err(|e| domain("IssueComment", e))?;
        let events = b.events().list_for_issue(issue.id).await.map_err(|e| domain("IssueEvent", e))?;
        let v = viewer(&c);
        let mut vis = Visibility::default();
        let authors = comments.iter().filter_map(|cm| cm.user_id).chain(events.iter().filter_map(|e| e.actor_id));
        for u in authors {
            if b.is_spammy(u) && v != Some(u) {
                vis.spammy_users.insert(u);
            }
        }
        // Referenced commits from other repositories: shown when public.
        for e in &events {
            if let Some(r) = e.commit_repo_id {
                if r == c.repo.id || b.repo_settings(r).public {
                    vis.readable_commit_repos.insert(r);
                }
            }
        }
        let tl = assemble(&comments, &events, &[], &vis, &query);
        let extras = b
            .extra_timeline_items(&c.repo, &issue, &c.p)
            .await
            .into_iter()
            .filter(|x| !query.exclude_item_types.iter().any(|t| t == x.type_name))
            .filter(|x| query.since.is_none_or(|s| x.at > s));
        enum Entry {
            P(gitvault_timeline::timeline::Placeholder),
            X(crate::ExtraItem),
        }
        let key = |e: &Entry| match e {
            Entry::P(p) => (p.at, p.kind.priority(), p.id),
            Entry::X(x) => (x.at, x.priority, x.id),
        };
        let mut entries: Vec<Entry> = tl.placeholders.into_iter().map(Entry::P).chain(extras.map(Entry::X)).collect();
        entries.sort_by_key(key);
        let mut pager = Pager::new(&q);
        let mut body = Vec::new();
        for e in pager.slice(entries) {
            let p = match e {
                Entry::P(p) => p,
                Entry::X(x) => {
                    body.push(J::V(x.json));
                    continue;
                }
            };
            match p.item() {
                ItemRef::Comment(cid) => {
                    let Some(cm) = comments.iter().find(|cm| cm.id == cid) else { continue };
                    let f = facts(&*b, &c, cm.id).await?;
                    let mut h = comment_hash(&*b, &c.repo, &issue, cm, &f, CommentShape::Rest);
                    h.set("event", "commented");
                    h.set("actor", crate::json::safe_user_hash(&*b, cm.user_id));
                    body.push(J::from(h));
                }
                ItemRef::Event(eid) => {
                    let Some(e) = events.iter().find(|e| e.id == eid) else { continue };
                    let mut h = event_hash(&*b, &c.repo, e, None, false).await;
                    if matches!(e.event, EventType::Assigned | EventType::Unassigned) {
                        let assigner = h.remove("assigner").unwrap_or(J::V(serde_json::Value::Null));
                        h.set("actor", assigner);
                    }
                    body.push(J::from(h));
                }
                ItemRef::CrossReference(_) => {}
            }
        }
        Ok(pager.respond(b.api().config(), &uri, &J::A(body)))
    })
    .await
}
