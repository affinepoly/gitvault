//! Issue comment endpoints (app/api/issue_comments.rb).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, Authed};
use gitvault_api::Backend;
use gitvault_authz::RepoRole;
use gitvault_core::auth::Action;
use gitvault_issues::ids::IssueId;
use gitvault_issues::{Issue, IssueStore};
use gitvault_timeline::comment::{IssueComment, NewComment};
use gitvault_timeline::ids::{CommentId, UserId};
use gitvault_timeline::ports::CommentStore;
use gitvault_timeline::reaction::ReactionSubject;
use gitvault_timeline::service;

use crate::json::{comment_hash, CommentFacts, CommentShape, J};
use crate::request::{
    ctx, domain, ensure_enabled, int_id, issue_by_number, issues_error, parse_object, read_access, required_string,
    respond, time_param, write_access, Ctx, Pager, Result, PAGINATION_LIMIT,
};
use crate::{CommentDeletion, IssueAccess, TimelineBackend};

const RESOURCE: &str = "IssueComment";

/// `hide_from_user?`: hidden when the author is spammy, except from the author.
pub fn hidden<B: TimelineBackend>(b: &B, author: Option<UserId>, viewer: Option<UserId>) -> bool {
    match author {
        Some(a) => b.is_spammy(a) && viewer != Some(a),
        None => false,
    }
}

pub fn viewer(c: &Ctx) -> Option<UserId> {
    c.p.actor_id().map(UserId)
}

pub async fn facts<B: TimelineBackend>(b: &B, c: &Ctx, comment: CommentId) -> Result<CommentFacts> {
    let counts = service::reaction_counts(b.reactions(), ReactionSubject::IssueComment(comment), true)
        .await
        .map_err(|e| domain(RESOURCE, e))?;
    Ok(CommentFacts { counts, viewer: viewer(c) })
}

pub async fn render<B: TimelineBackend>(
    b: &B,
    c: &Ctx,
    issue: &Issue,
    comment: &IssueComment,
    shape: CommentShape,
) -> Result<J> {
    let f = facts(b, c, comment.id).await?;
    Ok(comment_hash(b, &c.repo, issue, comment, &f, shape).into())
}

/// `filter_and_sort` (issue_comments.rb:477-490): `since` keeps comments
/// updated at or after it; `sort` is `created` (default, any value but
/// `updated`) or `updated`; `direction` is `asc` (default) or anything else
/// for descending.
fn filter_and_sort(q: &HashMap<String, String>, mut rows: Vec<IssueComment>) -> Result<Vec<IssueComment>> {
    if let Some(since) = time_param(q, "since")? {
        let micros = since.saturating_mul(1_000_000);
        rows.retain(|c| c.updated_at.0 >= micros);
    }
    let by_updated = q.get("sort").is_some_and(|s| s.contains("updated")) && !q.get("sort").is_some_and(|s| s.contains("created"));
    let asc = q.get("direction").is_none_or(|d| d == "asc");
    rows.sort_by(|a, b| {
        let key = |c: &IssueComment| if by_updated { c.updated_at } else { c.created_at };
        let o = key(a).cmp(&key(b)).then(a.id.cmp(&b.id));
        if asc { o } else { o.reverse() }
    });
    Ok(rows)
}

/// The comment in this repository (`IssueComments::Public.by_id(id,
/// repository_id:)`) and its issue, or 404.
pub async fn comment_in_repo<B: TimelineBackend>(b: &B, c: &Ctx, id: &str) -> Result<(IssueComment, Issue)> {
    let comment = match b.comments().get(CommentId(int_id(id))).await {
        Ok(cm) if cm.repo_id == c.repo.id => cm,
        Ok(_) | Err(gitvault_timeline::error::TimelineError::NotFound) => return Err(ApiError::not_found().into()),
        Err(e) => return Err(domain(RESOURCE, e)),
    };
    let issue = b
        .issues()
        .issue_by_id(comment.issue_id)
        .await
        .map_err(issues_error)?
        .ok_or_else(ApiError::not_found)?;
    Ok((comment, issue))
}

async fn page<B: TimelineBackend>(
    b: &B,
    c: &Ctx,
    uri: &Uri,
    pager: &mut Pager,
    rows: Vec<(IssueComment, Issue)>,
) -> Result<Response> {
    let mut body = Vec::new();
    for (cm, issue) in pager.slice(rows) {
        body.push(render(b, c, &issue, &cm, CommentShape::Rest).await?);
    }
    Ok(pager.respond(b.api().config(), uri, &J::A(body)))
}

/// issues/list-comments (issue_comments.rb:78-112).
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
        let v = viewer(&c);
        let rows: Vec<IssueComment> = b
            .comments()
            .list_for_issue(issue.id)
            .await
            .map_err(|e| domain(RESOURCE, e))?
            .into_iter()
            .filter(|cm| !hidden(&*b, cm.user_id, v))
            .collect();
        let rows = filter_and_sort(&q, rows)?;
        let mut pager = Pager::new(&q);
        let rows = rows.into_iter().map(|cm| (cm, issue.clone())).collect();
        page(&*b, &c, &uri, &mut pager, rows).await
    })
    .await
}

/// issues/list-comments-for-repo (issue_comments.rb:15-75, `get_comments`
/// :499-559).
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
        let (has_issues, has_prs) = (c.settings.has_issues, c.settings.has_pull_requests);
        // Which issues' comments are listed (:527-543).
        let (want_issues, want_prs) = match (issues_read, pulls_read) {
            (true, true) if has_issues || has_prs => (has_issues, has_prs),
            (true, false) if has_issues => (true, false),
            (false, true) if has_prs => (false, true),
            _ => return Err(ApiError::not_found().into()),
        };
        let v = viewer(&c);
        let mut rows = Vec::new();
        for issue in b.issues().list_issues(c.repo.id).await.map_err(issues_error)? {
            let pr = issue.is_pull_request();
            if (pr && !want_prs) || (!pr && !want_issues) || hidden(&*b, Some(issue.author), v) {
                continue;
            }
            for cm in b.comments().list_for_issue(issue.id).await.map_err(|e| domain(RESOURCE, e))? {
                if !hidden(&*b, cm.user_id, v) {
                    rows.push((cm, issue.clone()));
                }
            }
        }
        let issues: HashMap<_, _> = rows.iter().map(|(cm, i)| (cm.id, i.clone())).collect();
        let sorted = filter_and_sort(&q, rows.into_iter().map(|(cm, _)| cm).collect())?;
        let rows = sorted.into_iter().map(|cm| { let i = issues[&cm.id].clone(); (cm, i) }).collect();
        page(&*b, &c, &uri, &mut pager, rows).await
    })
    .await
}

/// issues/get-comment (issue_comments.rb:231-267).
pub async fn get_one<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        read_access(&*b, &c, issue.is_pull_request())?;
        let pr = issue.is_pull_request();
        if hidden(&*b, cm.user_id, viewer(&c))
            || (!pr && !c.settings.has_issues)
            || (pr && !c.settings.has_pull_requests)
        {
            return Err(ApiError::not_found().into());
        }
        let body = render(&*b, &c, &issue, &cm, CommentShape::Graphql).await?;
        Ok(json_response(StatusCode::OK, &body))
    })
    .await
}

/// issues/create-comment (issue_comments.rb:140-214). The legacy body goes
/// through the GraphQL `addComment` mutation; the reply is
/// `graphql_issue_comment_hash` with 201.
pub async fn create<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let issue = issue_by_number(&*b, &c, &number).await?;
        let pr = issue.is_pull_request();
        let ok = b.permits(&c.p, IssueAccess::Write, &c.repo, pr);
        let readable = allowed(b.api(), &c.p, Action::ReadRefs, c.repo.id);
        write_access(&c, ok, c.settings.public, readable)?;
        ensure_enabled(&c, &issue)?;
        let data = parse_object(&body)?;
        let text = required_string(&data, "body")?;
        let user = UserId(c.p.actor_id().ok_or_else(ApiError::not_found)?);
        let new = NewComment { issue_id: issue.id, repo_id: c.repo.id, user_id: user, body: text, at: b.now() };
        let cm = service::create_comment(b.comments(), &new, false).await.map_err(|e| domain(RESOURCE, e))?;
        refresh_comment_count(&*b, issue.id).await?;
        let out = render(&*b, &c, &issue, &cm, CommentShape::Graphql).await?;
        Ok(json_response(StatusCode::CREATED, &out))
    })
    .await
}

/// `update_issue_comments_count` (issue_comment.rb:100, :916-922, after
/// create and destroy): the issue's counter of non-spammy comments
/// (`comments.not_spammy.count`, issue.rb:2884-2886).
pub async fn refresh_comment_count<B: TimelineBackend>(b: &B, issue: IssueId) -> Result<()> {
    let rows = b.comments().list_for_issue(issue).await.map_err(|e| domain(RESOURCE, e))?;
    let n = rows.iter().filter(|c| !c.user_id.is_some_and(|u| b.is_spammy(u))).count() as u64;
    b.issues().update_comment_count(issue, n).await.map_err(issues_error)?;
    Ok(())
}

/// `:update_issue_comment` / `:delete_issue_comment` allow the author and
/// issue writers (config/access_control/issues_access.rb:481-491, :648-663);
/// update also allows the owner and admins.
fn may_modify<B: TimelineBackend>(b: &B, c: &Ctx, cm: &IssueComment, pr: bool) -> bool {
    if !b.permits(&c.p, IssueAccess::Write, &c.repo, pr) {
        return false;
    }
    let Some(me) = c.p.actor_id().map(UserId) else { return false };
    cm.user_id == Some(me)
        || me.0 == c.settings.owner_id
        || b.role(me, c.repo.id).is_some_and(|r| r >= RepoRole::Write)
}

/// issues/update-comment (issue_comments.rb:269-335), PATCH and POST.
pub async fn update<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        let ok = may_modify(&*b, &c, &cm, issue.is_pull_request());
        let readable = allowed(b.api(), &c.p, Action::ReadRefs, c.repo.id);
        write_access(&c, ok, c.settings.public, readable)?;
        ensure_enabled(&c, &issue)?;
        let data = parse_object(&body)?;
        let text = required_string(&data, "body")?;
        let editor = UserId(c.p.actor_id().ok_or_else(ApiError::not_found)?);
        let updated = service::edit_comment(b.comments(), cm.id, &text, editor, b.now())
            .await
            .map_err(|e| domain(RESOURCE, e))?;
        let out = render(&*b, &c, &issue, &updated, CommentShape::Rest).await?;
        Ok(json_response(StatusCode::OK, &out))
    })
    .await
}

/// issues/delete-comment (issue_comments.rb:421-463).
pub async fn delete<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        let pr = issue.is_pull_request();
        let me = c.p.actor_id().map(UserId);
        let ok = b.permits(&c.p, IssueAccess::Write, &c.repo, pr)
            && me.is_some_and(|me| cm.user_id == Some(me) || b.role(me, c.repo.id).is_some_and(|r| r >= RepoRole::Write));
        let readable = allowed(b.api(), &c.p, Action::ReadRefs, c.repo.id);
        write_access(&c, ok, c.settings.public, readable)?;
        ensure_enabled(&c, &issue)?;
        b.comments().delete(cm.id).await.map_err(|e| domain(RESOURCE, e))?;
        refresh_comment_count(&*b, issue.id).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
