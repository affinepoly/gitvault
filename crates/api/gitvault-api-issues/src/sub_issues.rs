//! Sub-issue endpoints (`app/api/sub_issues.rb`). Priorities are not in the
//! domain model, so sub-issues list in id order and reprioritize is not ported.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::{self, Authed};
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::IssueId;
use gitvault_issues::sub_issue::MAXIMUM_HEIGHT_MESSAGE;
use gitvault_issues::{Issue, IssueError, IssueStore};

use crate::access::{find_issue, read_ctx, Ctx};
use crate::body::{ok, visible_repo, IssueBody, IssueOpts, Page, Renderer};
use crate::error::{domain, internal, msg, not_found, parse_object, Result};
use crate::issues::run;
use crate::IssuesBackend;

const REPOSITORIES: IssueOpts = IssueOpts { full: false, repositories: true };

async fn render<B: IssuesBackend>(b: &B, p: &Principal, repo: &RepoInfo, issue: &Issue, opts: IssueOpts) -> Result<IssueBody> {
    Renderer::load(b, repo, p).await?.issue(b, repo, issue, opts).await
}

/// An issue by database id with its repository, when the caller can read it.
async fn visible_issue<B: IssuesBackend>(b: &B, p: &Principal, id: IssueId) -> Result<Option<(Issue, RepoInfo)>> {
    let Some(issue) = b.issues().issue_by_id(id).await.map_err(internal)? else { return Ok(None) };
    Ok(visible_repo(b, p, issue.repo).await.map(|r| (issue, r)))
}

/// issues/get-parent: `GET /repositories/:repository_id/issues/:issue_number/parent`
/// (sub_issues.rb:16-38).
pub async fn parent<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let issue = find_issue(&*b, &ctx, &number).await?;
        let graph = b.issues().sub_issue_graph().await.map_err(internal)?;
        let none = || msg(404, "No parent issue found");
        let pid = graph.parent(issue.id).ok_or_else(none)?;
        let (parent, prepo) = visible_issue(&*b, &ctx.principal, pid).await?.ok_or_else(none)?;
        Ok(ok(StatusCode::OK, &render(&*b, &ctx.principal, &prepo, &parent, REPOSITORIES).await?))
    })
    .await
}

/// issues/list-sub-issues: `GET /repositories/:repository_id/issues/:issue_number/sub_issues`
/// (sub_issues.rb:41-59). Sub-issues the caller cannot read are left out.
pub async fn list<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let issue = find_issue(&*b, &ctx, &number).await?;
        let graph = b.issues().sub_issue_graph().await.map_err(internal)?;
        let mut rows = Vec::new();
        for c in graph.children(issue.id) {
            if let Some(row) = visible_issue(&*b, &ctx.principal, c).await? {
                rows.push(row);
            }
        }
        let page = Page::new(&q, rows.len());
        let mut out = Vec::new();
        for (child, repo) in page.slice(&rows) {
            out.push(render(&*b, &ctx.principal, repo, child, REPOSITORIES).await?);
        }
        Ok(page.respond(&out, format!("{}/repositories/{}/issues/{}/sub_issues", cfg.api_base, id, number), raw.as_deref()))
    })
    .await
}

/// `sub_issue_id`: the child's database id; unknown is 404 (`find_sub_issue!`, sub_issues.rb:259-263).
async fn sub_issue_from<B: IssuesBackend>(b: &B, body: &[u8]) -> Result<(Issue, Option<bool>)> {
    let data = parse_object(body)?;
    let id = data.get("sub_issue_id").and_then(Value::as_u64).ok_or_else(not_found)?;
    let issue = b.issues().issue_by_id(IssueId(id)).await.map_err(internal)?.ok_or_else(not_found)?;
    Ok((issue, data.get("replace_parent").and_then(Value::as_bool)))
}

fn can_push<B: IssuesBackend>(b: &B, ctx: &Ctx, repo: &RepoInfo) -> bool {
    request::allowed(b, &ctx.principal, Action::WriteRef, repo.id)
}

fn archived(repo: &RepoInfo) -> Result<()> {
    if repo.archived {
        return Err(msg(403, "Repository was archived so is read-only."));
    }
    Ok(())
}

/// "Sub issue may only be an issue" (`full_messages`).
fn full_message(field: &str, message: &str) -> String {
    let human = field.replace('_', " ");
    let mut c = human.chars();
    let cap = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    };
    format!("{cap} {message}")
}

/// Rails `Array#to_sentence`.
fn to_sentence(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// issues/add-sub-issue: `POST /repositories/:repository_id/issues/:issue_number/sub_issues`
/// (sub_issues.rb:62-114). 201 with the parent.
pub async fn add<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let parent = find_issue(&*b, &ctx, &number).await?;
        let (child, replace) = sub_issue_from(&*b, &body).await?;
        let child_repo = directory_get(&*b, child.repo).await.ok_or_else(not_found)?;
        // control_access :add_sub_issue: push on both repositories
        // (permissions_dependency.rb:300-308), no forbid.
        if !can_push(&*b, &ctx, &ctx.repo) || !can_push(&*b, &ctx, &child_repo) {
            return Err(not_found());
        }
        archived(&ctx.repo)?;
        archived(&child_repo)?;
        let store = b.issues();
        if replace == Some(true) {
            let graph = store.sub_issue_graph().await.map_err(internal)?;
            if let Some(old) = graph.parent(child.id) {
                if old != parent.id {
                    if let Some(old_issue) = store.issue_by_id(old).await.map_err(internal)? {
                        if let Some(r) = directory_get(&*b, old_issue.repo).await {
                            archived(&r)?;
                        }
                    }
                    store.remove_sub_issue(old, child.id).await.map_err(internal)?;
                }
            }
        }
        match store.add_sub_issue(parent.id, child.id).await {
            Ok(()) => {}
            Err(IssueError::Invalid(v)) => {
                if v.iter().any(|e| e.message == MAXIMUM_HEIGHT_MESSAGE) {
                    return Err(msg(422, MAXIMUM_HEIGHT_MESSAGE));
                }
                let msgs: Vec<String> = v.iter().map(|e| full_message(e.field, &e.message)).collect();
                return Err(msg(
                    422,
                    format!("An error occurred while adding the sub-issue to the parent issue. {}", to_sentence(&msgs)),
                ));
            }
            Err(e) => return Err(domain("Issue", e)),
        }
        Ok(ok(StatusCode::CREATED, &render(&*b, &ctx.principal, &ctx.repo, &parent, REPOSITORIES).await?))
    })
    .await
}

/// issues/remove-sub-issue: `DELETE /repositories/:repository_id/issues/:issue_number/sub_issue`
/// (sub_issues.rb:118-155). 200 with the parent.
pub async fn remove<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let parent = find_issue(&*b, &ctx, &number).await?;
        let (child, _) = sub_issue_from(&*b, &body).await?;
        let store = b.issues();
        let graph = store.sub_issue_graph().await.map_err(internal)?;
        // control_access :remove_sub_issue on a missing relationship: 404.
        if graph.parent(child.id) != Some(parent.id) || !can_push(&*b, &ctx, &ctx.repo) {
            return Err(not_found());
        }
        archived(&ctx.repo)?;
        if let Some(r) = directory_get(&*b, child.repo).await {
            archived(&r)?;
        }
        if !store.remove_sub_issue(parent.id, child.id).await.map_err(internal)? {
            return Err(msg(400, "An error occurred while removing the sub-issue from the parent issue."));
        }
        Ok(ok(StatusCode::OK, &render(&*b, &ctx.principal, &ctx.repo, &parent, REPOSITORIES).await?))
    })
    .await
}

async fn directory_get<B: IssuesBackend>(b: &B, id: gitvault_core::ids::RepoId) -> Option<RepoInfo> {
    use gitvault_core::ports::RepoDirectory;
    b.directory().get(id).await
}
