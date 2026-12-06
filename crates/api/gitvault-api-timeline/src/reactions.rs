//! Reactions on issues and issue comments (app/api/reactions.rb). Pull
//! requests react through their issue (`IssueReaction`). Reactions on
//! review comments, commit comments and releases have no subject in
//! `gitvault_timeline::reaction::ReactionSubject` yet.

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
use gitvault_core::auth::{Action, Principal};
use gitvault_issues::Issue;
use gitvault_timeline::ids::UserId;
use gitvault_timeline::ports::ReactionStore;
use gitvault_timeline::reaction::{ReactStatus, Reaction, ReactionSubject};
use gitvault_timeline::service;

use crate::comments::{comment_in_repo, hidden, viewer};
use crate::json::{emotion_by_label, reaction_hash, J};
use crate::request::{
    ctx, domain, ensure_enabled, int_id, invalid, issue_by_number, parse_object, read_access, required_string,
    respond, write_access, Ctx, Pager, Result,
};
use crate::{IssueAccess, TimelineBackend};

const RESOURCE: &str = "Reaction";

/// The `content` enum of `reaction.json`, in schema order.
const CONTENT_ENUM: [&str; 8] = ["+1", "-1", "laugh", "confused", "heart", "hooray", "rocket", "eyes"];

/// `receive_with_schema("reaction", "create-for-*-legacy")`: a required
/// `content` from the enum.
fn content(body: &[u8]) -> Result<&'static str> {
    let data = parse_object(body)?;
    let c = required_string(&data, "content")?;
    match CONTENT_ENUM.iter().find(|e| **e == c) {
        Some(e) => Ok(e),
        None => {
            let list: Vec<String> = CONTENT_ENUM.iter().map(|e| format!("\"{e}\"")).collect();
            Err(invalid(&format!("For 'properties/content', \"{c}\" is not a member of [{}].", list.join(", "))).into())
        }
    }
}

async fn list<B: TimelineBackend>(
    b: &B,
    c: &Ctx,
    subject: ReactionSubject,
    q: &HashMap<String, String>,
    uri: &Uri,
) -> Result<Response> {
    let filter = q.get("content").filter(|s| !s.is_empty()).and_then(|s| emotion_by_label(s));
    let v = viewer(c);
    let mut rows: Vec<Reaction> = b
        .reactions()
        .list(subject)
        .await
        .map_err(|e| domain(RESOURCE, e))?
        .into_iter()
        .filter(|r| !(r.user_hidden && v != Some(r.user_id)))
        .filter(|r| filter.is_none_or(|e| r.emotion == e))
        .collect();
    rows.sort_by_key(|r| r.id);
    let mut pager = Pager::new(q);
    let body: Vec<J> = pager.slice(rows).iter().map(|r| reaction_hash(b, &c.repo, r).into()).collect();
    Ok(pager.respond(b.api().config(), uri, &J::A(body)))
}

/// `Reaction.react` with `:reaction_writer` (reactions_access.rb:12-17);
/// 200 when the reaction already existed, 201 when created
/// (reactions.rb:119-127).
async fn create<B: TimelineBackend>(b: &B, c: &Ctx, issue: &Issue, subject: ReactionSubject, body: &[u8]) -> Result<Response> {
    let label = content(body)?;
    let emotion = emotion_by_label(label).ok_or_else(ApiError::not_found)?;
    let me = UserId(c.p.actor_id().ok_or_else(ApiError::not_found)?);
    let locked = issue.locked && !b.role(me, c.repo.id).is_some_and(|r| r >= RepoRole::TriagePlus);
    let (r, status) = service::react(b.reactions(), subject, me, emotion.content(), locked, b.now())
        .await
        .map_err(|e| domain(RESOURCE, e))?;
    let code = if status == ReactStatus::Exists { StatusCode::OK } else { StatusCode::CREATED };
    Ok(json_response(code, &reaction_hash(b, &c.repo, &r)))
}

/// `:delete_reaction` (reactions_access.rb:40-49): the reaction's own user,
/// or an installation; challenged and forbidden (reactions.rb:144-154).
async fn remove<B: TimelineBackend>(b: &B, c: &Ctx, subject: ReactionSubject, pr: bool, reaction_id: &str) -> Result<Response> {
    let id = int_id(reaction_id);
    let r = b
        .reactions()
        .list(subject)
        .await
        .map_err(|e| domain(RESOURCE, e))?
        .into_iter()
        .find(|r| r.id.0 == id)
        .ok_or_else(ApiError::not_found)?;
    let installation = matches!(c.p, Principal::Installation { .. });
    let ok = b.permits(&c.p, IssueAccess::Write, &c.repo, pr)
        && (installation || c.p.actor_id() == Some(r.user_id.0));
    write_access(c, ok, true, true)?;
    // `Reaction.unreact(user: current_user, content: reaction.content)`.
    let me = UserId(c.p.actor_id().ok_or_else(ApiError::not_found)?);
    service::unreact(b.reactions(), subject, me, r.emotion.content(), false)
        .await
        .map_err(|e| domain(RESOURCE, e))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn writable<B: TimelineBackend>(b: &B, c: &Ctx, pr: bool) -> Result<()> {
    let ok = b.permits(&c.p, IssueAccess::Write, &c.repo, pr);
    let readable = allowed(b.api(), &c.p, Action::ReadRefs, c.repo.id);
    write_access(c, ok, c.settings.public, readable)
}

/// reactions/list-for-issue (reactions.rb:40-90).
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
        list(&*b, &c, ReactionSubject::Issue(issue.id), &q, &uri).await
    })
    .await
}

/// reactions/create-for-issue (reactions.rb:93-129).
pub async fn create_for_issue<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let issue = issue_by_number(&*b, &c, &number).await?;
        writable(&*b, &c, issue.is_pull_request())?;
        // ensure_content_visible (reactions.rb:278-280).
        if hidden(&*b, Some(issue.author), viewer(&c)) {
            return Err(ApiError::not_found().into());
        }
        create(&*b, &c, &issue, ReactionSubject::Issue(issue.id), &body).await
    })
    .await
}

/// reactions/delete-for-issue (reactions.rb:131-164).
pub async fn delete_for_issue<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, reaction_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let issue = issue_by_number(&*b, &c, &number).await?;
        remove(&*b, &c, ReactionSubject::Issue(issue.id), issue.is_pull_request(), &reaction_id).await
    })
    .await
}

/// reactions/list-for-issue-comment (reactions.rb:167-192).
pub async fn list_for_comment<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        read_access(&*b, &c, issue.is_pull_request())?;
        if hidden(&*b, cm.user_id, viewer(&c)) {
            return Err(ApiError::not_found().into());
        }
        list(&*b, &c, ReactionSubject::IssueComment(cm.id), &q, &uri).await
    })
    .await
}

/// reactions/create-for-issue-comment (reactions.rb:195-230).
pub async fn create_for_comment<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        writable(&*b, &c, issue.is_pull_request())?;
        if hidden(&*b, cm.user_id, viewer(&c)) {
            return Err(ApiError::not_found().into());
        }
        create(&*b, &c, &issue, ReactionSubject::IssueComment(cm.id), &body).await
    })
    .await
}

/// reactions/delete-for-issue-comment (reactions.rb:232-264).
pub async fn delete_for_comment<B: TimelineBackend>(
    State(b): State<Arc<B>>,
    Path((id, comment_id, reaction_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &id).await?;
        let (cm, issue) = comment_in_repo(&*b, &c, &comment_id).await?;
        remove(&*b, &c, ReactionSubject::IssueComment(cm.id), issue.is_pull_request(), &reaction_id).await
    })
    .await
}
