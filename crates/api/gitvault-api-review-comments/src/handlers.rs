//! Handlers. Citations: `app/api/pull_comments.rb` (P),
//! `app/api/pull_comment_reactions.rb` (R), `config/access_control/pulls_access.rb`
//! and `reactions_access.rb` (access), `config/access_control/roles.rb` (roles).
//!
//! Access maps legacy roles onto `Action` (fundamental 07):
//! - reading (`list_pull_requests`, `get_pull_request_comment`): `ReadRefs`;
//! - commenting (`create_pull_request_comment`: `repo_resources_reader` for
//!   users and classic tokens, `pull_request_writer` for granular actors):
//!   `ReadRefs`, plus `WriteRef` for fine-grained tokens and installations,
//!   standing in for `pull_requests: write` until `Action` has it;
//! - editing and deleting (`pull_request_comment_author` or
//!   `pull_request_writer`): the author, or `WriteRef`;
//! - reacting (`reaction_writer`): a signed-in reader.
//!
//! A caller who cannot read the repository always gets 404, also where
//! legacy's `forbid: true` would answer 403 for a private repository
//! (fundamental 07, decision 9).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_api_notify::time::{http_date, parse_time, TimeError};
use gitvault_core::auth::{Action, Credential, CredentialKind, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{IssueNumber, UserId};
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::PullStore;
use gitvault_review_comments::model::{Comment, ReactionId, ReviewCommentId, Side, Thread};
use gitvault_review_comments::placement::Request;
use gitvault_review_comments::ports::CommentStore;
use gitvault_review_comments::service::{self, Actor, NewComment, Target};
use gitvault_review_comments::ReviewCommentError;

use crate::body::{self, int_id};
use crate::serial::{self, api_error, comment_hash, reaction_hash, CommentView, Fail, Json, Obj, Urls};
use crate::{ReviewCommentLookups, ReviewCommentsBackend};

type R<T = Response> = Result<T, Fail>;

async fn run<B: ReviewCommentsBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn storage<E>(_: E) -> Fail {
    Fail::status(500)
}

fn domain(e: ReviewCommentError) -> Fail {
    match e {
        ReviewCommentError::Invalid(errs) => Fail::validation(serial::validation_errors(&errs)),
        // P:91-100.
        ReviewCommentError::CommitNotInPull => Fail::validation(vec![api_error(
            Some("commit_id is not part of the pull request"),
            "PullRequestReviewComment",
            "commit_id",
            "invalid",
        )]),
        ReviewCommentError::NotFound => Fail::not_found(),
        ReviewCommentError::Git(gitvault_core::error::GitError::Unreachable) => Fail::status(503),
        ReviewCommentError::Storage(_) | ReviewCommentError::Git(_) => Fail::status(500),
    }
}

// ------------------------------------------------------------------ access

/// Fine-grained tokens and installations (`can_have_granular_permissions?`).
fn granular(p: &Principal) -> bool {
    match p {
        Principal::Installation { .. } => true,
        Principal::Actor { credential: Credential::Grant(g), .. } => {
            matches!(g.0.kind(), CredentialKind::FineGrainedToken | CredentialKind::App)
        }
        _ => false,
    }
}

/// A denied caller: a narrowing credential whose bare user would be
/// allowed, or an installation that can read the repository, gets 403 with
/// the credential's message; otherwise the 404 that hides the resource
/// (`deliver_authorization_error!`, app/platform/authorization.rb:423).
fn denied<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo, check: impl Fn(&Principal) -> bool) -> Fail {
    match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if check(&Principal::actor(*id)) => {
            Fail::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } if can_read(api, p, repo) => {
            Fail::new(403, grant.0.kind().forbidden_message())
        }
        _ => Fail::not_found(),
    }
}

fn can_read<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo) -> bool {
    allowed(api, p, Action::ReadRefs, repo.id)
}

/// `create_pull_request_comment` (access pulls_access.rb:95-107).
fn can_comment<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo) -> bool {
    if matches!(p, Principal::Anonymous) || !can_read(api, p, repo) {
        return false;
    }
    !granular(p) || allowed(api, p, Action::WriteRef, repo.id)
}

/// `update_pull_request_comment` / `delete_pull_request_comment`
/// (pulls_access.rb:109-119; `pull_request_comment_author`, roles.rb:2942).
fn can_edit<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo, comment: &Comment) -> bool {
    if !can_read(api, p, repo) {
        return false;
    }
    let author = p.actor_id() == Some(comment.user.0);
    let writer = allowed(api, p, Action::WriteRef, repo.id);
    match p {
        Principal::Anonymous => false,
        // A bot author also needs pull requests write.
        Principal::Installation { .. } => writer,
        _ => author || writer,
    }
}

fn viewer(p: &Principal) -> Option<UserId> {
    p.actor_id().map(UserId)
}

/// `find_repo!` then the pull request by number (P:280-288). A hidden or
/// missing pull request is a 404 (a nil resource fails
/// `resource_must_belong_to_repo`).
async fn find_pull<B: ReviewCommentsBackend>(b: &B, repo: &RepoInfo, number: &str) -> R<PullRequest> {
    let n = int_id(number).ok_or_else(Fail::not_found)?;
    b.pulls().get(repo.id, IssueNumber(n)).await.map_err(storage)?.ok_or_else(Fail::not_found)
}

/// `find_repo_and_pull_request_comment` (P:290-298): missing, hidden or
/// pending comments are 404s.
async fn find_comment<B: ReviewCommentsBackend>(b: &B, repo: &RepoInfo, id: &str, p: &Principal) -> R<Comment> {
    let c = find_any_comment(b, repo, id).await?.ok_or_else(Fail::not_found)?;
    if c.hidden_from(viewer(p)) || c.is_pending() {
        return Err(Fail::not_found());
    }
    Ok(c)
}

async fn find_any_comment<B: ReviewCommentsBackend>(b: &B, repo: &RepoInfo, id: &str) -> R<Option<Comment>> {
    let Some(id) = int_id(id) else { return Ok(None) };
    b.comments().comment(repo.id, ReviewCommentId(id)).await.map_err(storage)
}

// --------------------------------------------------------------- rendering

async fn render<B: ReviewCommentsBackend>(b: &B, repo: &RepoInfo, p: &Principal, comments: &[Comment]) -> R<Vec<Json>> {
    let urls = Urls::new(b.api().config(), &b.web_base(), repo);
    let mut threads: HashMap<u64, Option<Thread>> = HashMap::new();
    let mut out = Vec::with_capacity(comments.len());
    for c in comments {
        if let std::collections::hash_map::Entry::Vacant(e) = threads.entry(c.thread.0) {
            e.insert(b.comments().thread(c.thread).await.map_err(storage)?);
        }
        let reactions = b.comments().reactions(c.id).await.map_err(storage)?;
        let l = b.lookups();
        let view = CommentView {
            comment: c,
            thread: threads[&c.thread.0].as_ref(),
            user: l.user(c.user).unwrap_or(Value::Null),
            author_association: l.author_association(repo.id, c.user, viewer(p)),
            reactions: &reactions,
        };
        out.push(Json::O(comment_hash(&urls, &view)));
    }
    Ok(out)
}

async fn render_one<B: ReviewCommentsBackend>(b: &B, repo: &RepoInfo, p: &Principal, c: &Comment) -> R<Json> {
    Ok(render(b, repo, p, std::slice::from_ref(c)).await?.remove(0))
}

fn respond(status: StatusCode, body: &impl serde::Serialize) -> Response {
    json_response(status, body)
}

// ---------------------------------------------------------------- listing

/// `filter_and_sort` (app/api/app/pull_request_review_comment_positioning_dependency.rb:9-24)
/// and `sorted_by` (pull_request_review_comment.rb:216-235).
fn filter_and_sort(mut comments: Vec<Comment>, q: &HashMap<String, String>) -> R<Vec<Comment>> {
    if let Some(since) = q.get("since").filter(|s| !s.trim().is_empty()) {
        let t = parse_time(since.trim()).map_err(|e| {
            let mut f = Fail::new(
                422,
                match e {
                    TimeError::OutOfRange => "Time values must be in the range 1000-01-01T00:00:00Z to 9999-12-31T23:59:59Z",
                    TimeError::Unparseable => "Time values must be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ",
                },
            );
            f.doc_path = Some("/v3/#schema");
            f
        })?;
        comments.retain(|c| c.updated_at >= t);
    }
    match q.get("sort").filter(|s| !s.is_empty()) {
        None => comments.sort_by_key(|c| c.id),
        Some(sort) => {
            let desc = q.get("direction").map_or("asc", String::as_str) != "asc";
            let by_updated = sort.contains("updated") && !sort.contains("created");
            comments.sort_by_key(|c| (if by_updated { c.updated_at } else { c.created_at }, c.id));
            if desc {
                comments.reverse();
            }
        }
    }
    Ok(comments)
}

fn paginate<T: Clone>(items: &[T], q: &HashMap<String, String>, url: String, raw: Option<&str>) -> (Vec<T>, Option<HeaderValue>) {
    let mut pager = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
    pager.collection_size = Some(items.len() as u64);
    let page = items.iter().skip(pager.offset() as usize).take(pager.per_page as usize).cloned().collect();
    let mut links = LinkCollection::new(url, raw);
    pager.add_links(&mut links, false);
    (page, links.to_header())
}

fn with_link(mut res: Response, link: Option<HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// pulls/list-comments-for-review (pull_request_reviews.rb:303-325): the
/// review's comments, pending ones included (a pending review is its
/// author's only), as `pull_request_review_comment_without_positioning_hash`
/// (no `line`/`side` fields; `position` defaults to 1).
pub async fn list_for_review<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, number, review_id)): Path<(String, String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    const KEYS: [&str; 20] = [
        "id",
        "node_id",
        "url",
        "pull_request_review_id",
        "diff_hunk",
        "path",
        "position",
        "original_position",
        "commit_id",
        "user",
        "body",
        "created_at",
        "updated_at",
        "html_url",
        "pull_request_url",
        "author_association",
        "_links",
        "original_commit_id",
        "reactions",
        "in_reply_to_id",
    ];
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let pull = find_pull(&*b, &repo, &number).await?;
        if !can_read(api, &p, &repo) {
            return Err(denied(api, &p, &repo, |u| can_read(api, u, &repo)));
        }
        let review_id: u64 = int_id(&review_id).ok_or_else(Fail::not_found)?;
        let reviews = b.pulls().reviews(pull.id).await.map_err(storage)?;
        let review = reviews
            .iter()
            .find(|r| r.id.0 == review_id)
            .ok_or_else(Fail::not_found)?;
        if review.state == gitvault_pulls::reviews::ReviewState::Pending
            && viewer(&p) != Some(review.user)
        {
            return Err(Fail::not_found());
        }
        let all = b.comments().pull_comments(pull.id).await.map_err(storage)?;
        let mine: Vec<Comment> = all
            .into_iter()
            .filter(|c| c.review == review.id && !c.hidden_from(viewer(&p)))
            .collect();
        let sorted = filter_and_sort(mine, &q)?;
        let url = format!(
            "{}/repositories/{}/pulls/{}/reviews/{review_id}/comments",
            api.config().api_base,
            repo.id.get(),
            pull.number.0
        );
        let (page, link) = paginate(&sorted, &q, url, raw.as_deref());
        let rendered = render(&*b, &repo, &p, &page).await?;
        let body: Vec<Value> = rendered
            .into_iter()
            .map(|j| {
                let Ok(Value::Object(m)) = serde_json::to_value(j) else {
                    return Value::Null;
                };
                let mut out = serde_json::Map::new();
                for k in KEYS {
                    if let Some(v) = m.get(k) {
                        let v = match (k, v) {
                            ("position" | "original_position", Value::Null) => Value::from(1),
                            ("diff_hunk", Value::Null) => Value::from(""),
                            _ => v.clone(),
                        };
                        out.insert(k.to_owned(), v);
                    }
                }
                Value::Object(out)
            })
            .collect();
        Ok(with_link(respond(StatusCode::OK, &body), link))
    })
    .await
}

/// P:13-27: `control_access :list_pull_requests` (everyone on a public
/// repository, else a reader), submitted comments only.
pub async fn list_for_repo<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        if !can_read(api, &p, &repo) {
            return Err(denied(api, &p, &repo, |u| can_read(api, u, &repo)));
        }
        let all = b.comments().repo_comments(repo.id).await.map_err(storage)?;
        let visible: Vec<Comment> = all.into_iter().filter(|c| !c.hidden_from(viewer(&p)) && !c.is_pending()).collect();
        let sorted = filter_and_sort(visible, &q)?;
        let url = format!("{}/repositories/{}/pulls/comments", api.config().api_base, repo.id.get());
        let (page, link) = paginate(&sorted, &q, url, raw.as_deref());
        let body = render(&*b, &repo, &p, &page).await?;
        Ok(with_link(respond(StatusCode::OK, &body), link))
    })
    .await
}

/// P:34-72.
pub async fn list_for_pull<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let pull = find_pull(&*b, &repo, &number).await?;
        if !can_read(api, &p, &repo) {
            return Err(denied(api, &p, &repo, |u| can_read(api, u, &repo)));
        }
        let all = b.comments().pull_comments(pull.id).await.map_err(storage)?;
        let visible: Vec<Comment> = all.into_iter().filter(|c| !c.hidden_from(viewer(&p))).collect();
        let sorted: Vec<Comment> = filter_and_sort(visible, &q)?.into_iter().filter(|c| !c.is_pending()).collect();
        let url = format!("{}/repositories/{}/pulls/{}/comments", api.config().api_base, repo.id.get(), pull.number.0);
        let (page, link) = paginate(&sorted, &q, url, raw.as_deref());
        let body = render(&*b, &repo, &p, &page).await?;
        Ok(with_link(respond(StatusCode::OK, &body), link))
    })
    .await
}

/// P:188-208, with `Last-Modified` from `updated_at`.
pub async fn get_comment<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_comment(&*b, &repo, &comment_id, &p).await?;
        if !can_read(api, &p, &repo) {
            return Err(denied(api, &p, &repo, |u| can_read(api, u, &repo)));
        }
        let body = render_one(&*b, &repo, &p, &c).await?;
        let mut res = respond(StatusCode::OK, &body);
        if let Ok(v) = HeaderValue::from_str(&http_date(c.updated_at)) {
            res.headers_mut().insert(header::LAST_MODIFIED, v);
        }
        Ok(res)
    })
    .await
}

// --------------------------------------------------------------- creating

/// What a create needs once access passed: the repository, pull request
/// and caller.
struct Ctx {
    repo: RepoInfo,
    pull: PullRequest,
    p: Principal,
    user: UserId,
}

/// `find_repo_and_pull_request` then `control_access :create_pull_request_comment`
/// (P:131-138, P:161-168).
async fn create_ctx<B: ReviewCommentsBackend>(
    b: &B,
    authed: &Authed,
    headers: &HeaderMap,
    id: &str,
    number: &str,
) -> R<Ctx> {
    let api = b.api();
    let p = principal(authed, api.authn(), headers)?;
    let repo = find_repo(api, id).await?;
    let pull = find_pull(b, &repo, number).await?;
    if !can_comment(api, &p, &repo) {
        return Err(denied(api, &p, &repo, |u| can_comment(api, u, &repo)));
    }
    let user = viewer(&p).ok_or_else(Fail::not_found)?;
    Ok(Ctx { repo, pull, p, user })
}

fn new_comment<B: ReviewCommentsBackend>(b: &B, ctx: &Ctx, body: String, commit_id: Option<Oid>, target: Target) -> NewComment {
    let l = b.lookups();
    NewComment {
        actor: Actor {
            user: ctx.user,
            can_push: allowed(b.api(), &ctx.p, Action::WriteRef, ctx.repo.id),
            blocked: l.blocked(&ctx.pull, ctx.user),
        },
        body,
        commit_id,
        target,
        conversation_locked: l.conversation_locked(&ctx.pull),
        now: b.now(),
    }
}

/// `data["commit_id"]`: a value that is not an object id can never be part
/// of the pull request (P:82-100).
fn commit_id(data: &Value) -> R<Option<Oid>> {
    match data.get("commit_id").and_then(Value::as_str) {
        None => Ok(None),
        Some(s) => Oid::new(s).map(Some).ok_or_else(|| domain(ReviewCommentError::CommitNotInPull)),
    }
}

fn side(v: Option<&Value>) -> Side {
    match v.and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
        Some("left") => Side::Left,
        _ => Side::Right,
    }
}

/// `original_create_pull_request_review_comment` (P:344-413): a line or
/// range when `line` is given or `subject_type` is `file`, else the
/// deprecated diff position.
pub fn request(data: &Value) -> Request {
    let path = data.get("path").and_then(Value::as_str).map(str::to_owned);
    let subject_type = data.get("subject_type").and_then(Value::as_str).unwrap_or("line");
    let has_line = data.get("line").is_some();
    if subject_type == "file" {
        return Request::File { path, side: side(data.get("side")) };
    }
    if has_line {
        let start = data
            .get("start_line")
            .map(|s| (s.as_i64().unwrap_or(0), side(data.get("start_side"))));
        return Request::Line { path, line: data["line"].as_i64().unwrap_or(0), side: side(data.get("side")), start };
    }
    // `data["position"].to_i`.
    let position = data.get("position").and_then(Value::as_i64).unwrap_or(0);
    Request::Position { path, position }
}

/// P:130-157.
pub async fn create<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, number)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let ctx = create_ctx(&*b, &authed, &headers, &id, &number).await?;
        let data = body::parse(&raw)?;
        body::check_create(&data)?;
        let body_text = data.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        let commit = commit_id(&data)?;
        let target = match data.get("in_reply_to").filter(|v| !v.is_null()) {
            Some(v) => {
                // P:144-155: an unknown parent is a 422 on `in_reply_to`.
                let parent = match v.as_f64().filter(|f| *f >= 1.0 && f.fract() == 0.0) {
                    Some(f) => b.comments().comment(ctx.repo.id, ReviewCommentId(f as u64)).await.map_err(storage)?,
                    None => None,
                }
                .filter(|c| c.pull == ctx.pull.id);
                match parent {
                    Some(parent) => Target::Reply(parent),
                    None => {
                        return Err(Fail::validation(vec![api_error(
                            None,
                            "PullRequestReviewComment",
                            "in_reply_to",
                            "invalid",
                        )]))
                    }
                }
            }
            None => Target::New(request(&data)),
        };
        finish_create(&*b, &ctx, body_text, commit, target).await
    })
    .await
}

/// P:160-185.
pub async fn reply<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, number, in_reply_to)): Path<(String, String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let ctx = create_ctx(&*b, &authed, &headers, &id, &number).await?;
        let data = body::parse(&raw)?;
        body::check_reply(&data)?;
        let body_text = data.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        let parent_id = int_id(&in_reply_to).ok_or_else(Fail::not_found)?;
        let parent = b
            .comments()
            .comment(ctx.repo.id, ReviewCommentId(parent_id))
            .await
            .map_err(storage)?
            .filter(|c| c.pull == ctx.pull.id)
            .ok_or_else(|| Fail::new(404, "Parent comment not found"))?;
        finish_create(&*b, &ctx, body_text, None, Target::Reply(parent)).await
    })
    .await
}

async fn finish_create<B: ReviewCommentsBackend>(
    b: &B,
    ctx: &Ctx,
    body_text: String,
    commit: Option<Oid>,
    target: Target,
) -> R {
    let n = new_comment(b, ctx, body_text, commit, target);
    let (_, comment) = service::create(b.pulls(), b.comments(), b.diffs(), &ctx.pull, n).await.map_err(domain)?;
    let body = render_one(b, &ctx.repo, &ctx.p, &comment).await?;
    Ok(respond(StatusCode::CREATED, &body))
}

// ------------------------------------------------------ updating, deleting

/// P:211-243. `ensure_comment_edit_allowed!` is behind the
/// `restrict_pr_comment_editing_to_authors` flag (off by default) and the
/// database update rate limit is not ported.
pub async fn update<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_comment(&*b, &repo, &comment_id, &p).await?;
        if !can_edit(api, &p, &repo, &c) {
            return Err(denied(api, &p, &repo, |u| can_edit(api, u, &repo, &c)));
        }
        let data = body::parse(&raw)?;
        body::check_update(&data)?;
        let text = data.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        let updated = service::update_body(b.comments(), c, text, b.now()).await.map_err(domain)?;
        let body = render_one(&*b, &repo, &p, &updated).await?;
        Ok(respond(StatusCode::OK, &body))
    })
    .await
}

/// P:245-276. The body is parsed (400 when malformed) but not validated.
pub async fn delete_comment<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        body::parse(&raw)?;
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_any_comment(&*b, &repo, &comment_id).await?.ok_or_else(Fail::not_found)?;
        if c.hidden_from(viewer(&p)) {
            return Err(Fail::not_found());
        }
        if !can_edit(api, &p, &repo, &c) {
            return Err(denied(api, &p, &repo, |u| can_edit(api, u, &repo, &c)));
        }
        // ensure_repo_writable! (app/api/app/repositories_dependency.rb:28-37).
        if repo.archived {
            return Err(Fail::new(403, "Repository was archived so is read-only."));
        }
        if repo.locked {
            return Err(Fail::new(403, "Repository has been locked."));
        }
        service::delete(b.comments(), &c).await.map_err(domain)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

// --------------------------------------------------------------- reactions

/// R:7-29. A missing comment fails `control_access` (404).
pub async fn list_reactions<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_any_comment(&*b, &repo, &comment_id).await?;
        if !can_read(api, &p, &repo) {
            return Err(denied(api, &p, &repo, |u| can_read(api, u, &repo)));
        }
        let c = c.filter(|c| !c.hidden_from(viewer(&p))).ok_or_else(Fail::not_found)?;
        let mut reactions = b.comments().reactions(c.id).await.map_err(storage)?;
        reactions.retain(|r| !r.user_hidden);
        // An unknown `content` filter is ignored (R:21).
        if let Some(e) = q.get("content").filter(|s| !s.is_empty()).and_then(|s| serial::emotion(&s.to_ascii_lowercase())) {
            reactions.retain(|r| r.emotion == e);
        }
        let url = format!("{}/repositories/{}/pulls/comments/{}/reactions", api.config().api_base, repo.id.get(), c.id.0);
        let (page, link) = paginate(&reactions, &q, url, raw.as_deref());
        let l = b.lookups();
        let body: Vec<Obj> =
            page.iter().map(|r| reaction_hash(repo.id, r, l.user(r.user).unwrap_or(Value::Null))).collect();
        Ok(with_link(respond(StatusCode::OK, &body), link))
    })
    .await
}

/// `reaction_writer` (roles.rb:3214): a signed-in reader of an existing comment.
fn can_react<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo, comment: Option<&Comment>) -> bool {
    !matches!(p, Principal::Anonymous) && comment.is_some() && can_read(api, p, repo)
}

/// R:32-62. On a public repository legacy challenges anonymous callers
/// (401) and answers 403 with its own message.
pub async fn create_reaction<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_any_comment(&*b, &repo, &comment_id).await?;
        if !can_react(api, &p, &repo, c.as_ref()) {
            let public = can_read(api, &Principal::Anonymous, &repo);
            return Err(match (&p, public) {
                (Principal::Anonymous, true) => Fail::status(401),
                (_, true) if can_read(api, &p, &repo) => {
                    Fail::new(403, "Insufficient scopes for reacting to this Pull Request Review Comment.")
                }
                _ => denied(api, &p, &repo, |u| can_react(api, u, &repo, c.as_ref())),
            });
        }
        let c = c.filter(|c| !c.hidden_from(viewer(&p))).ok_or_else(Fail::not_found)?;
        let data = body::parse(&raw)?;
        body::check_reaction(&data)?;
        let label = data.get("content").and_then(Value::as_str).unwrap_or_default();
        let emotion = serial::emotion(label).ok_or_else(|| Fail::status(422))?;
        let user = viewer(&p).ok_or_else(|| Fail::status(401))?;
        let (r, created) = service::react(b.comments(), c.id, user, emotion, b.now()).await.map_err(domain)?;
        let body = reaction_hash(repo.id, &r, b.lookups().user(r.user).unwrap_or(Value::Null));
        Ok(respond(if created { StatusCode::CREATED } else { StatusCode::OK }, &body))
    })
    .await
}

/// R:64-92. `challenge: true, forbid: true`: anonymous is 401, a denied
/// reader 403 "Must have admin rights to Repository.".
pub async fn delete_reaction<B: ReviewCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id, reaction_id)): Path<(String, String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        let c = find_any_comment(&*b, &repo, &comment_id).await?.ok_or_else(Fail::not_found)?;
        let data = body::parse(&raw)?;
        body::check_reaction_delete(&data)?;
        let rid = int_id(&reaction_id).ok_or_else(Fail::not_found)?;
        let r = b.comments().reaction(c.id, ReactionId(rid)).await.map_err(storage)?.ok_or_else(Fail::not_found)?;
        if matches!(p, Principal::Anonymous) {
            return Err(Fail::status(401));
        }
        if !can_read(api, &p, &repo) {
            return Err(Fail::not_found());
        }
        let own = p.actor_id() == Some(r.user.0);
        if !(granular(&p) || own) {
            return Err(Fail::new(403, "Must have admin rights to Repository."));
        }
        // Reaction.unreact with the caller as user (R:85-89).
        let user = viewer(&p).ok_or_else(|| Fail::status(401))?;
        b.comments().unreact(c.id, user, r.emotion).await.map_err(storage)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

// ---------------------------------------------------------------- timeline

/// A pull request's review threads as the issue timeline shows them
/// (`pull_request_review_thread_hash` + `event: "line-commented"`,
/// issues_dependency.rb:144-149, :261).
pub struct ThreadTimeline;

impl ThreadTimeline {
    /// The review threads of a pull request, as timeline items.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the pull request's repository.
    /// - `p`: who reads the timeline.
    /// - `pull`: the pull request.
    ///
    /// # Returns
    /// One `(created_at, thread id, body)` per thread with submitted comments
    /// visible to `p`, at its first comment.
    pub async fn for_pull<B: ReviewCommentsBackend>(
        b: &B,
        repo: &RepoInfo,
        p: &Principal,
        pull: &PullRequest,
    ) -> Vec<(i64, u64, Value)> {
        let Ok(all) = b.comments().pull_comments(pull.id).await else {
            return Vec::new();
        };
        let mut by_thread: std::collections::BTreeMap<u64, Vec<Comment>> =
            std::collections::BTreeMap::new();
        for c in all
            .into_iter()
            .filter(|c| !c.hidden_from(viewer(p)) && !c.is_pending())
        {
            by_thread.entry(c.thread.0).or_default().push(c);
        }
        let mut out = Vec::new();
        for (thread, mut comments) in by_thread {
            comments.sort_by_key(|c| (c.created_at, c.id.0));
            let at = comments[0].created_at;
            let Ok(rendered) = render(b, repo, p, &comments).await else {
                continue;
            };
            let o = Obj::default()
                .put(
                    "node_id",
                    gitvault_api::shared::node_id::repo_scoped_node_id("PRRT", repo.id, thread),
                )
                .put("comments", Json::A(rendered))
                .put("event", "line-commented");
            let json = serde_json::to_value(Json::O(o)).unwrap_or(Value::Null);
            out.push((at, thread, json));
        }
        out
    }
}
