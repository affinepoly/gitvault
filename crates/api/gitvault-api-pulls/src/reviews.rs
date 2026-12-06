//! Reviews (`app/api/pull_request_reviews.rb`,
//! `pull_request_review_events.rb`) and review requests
//! (`app/api/pull_request_review_requests.rb`).
//!
//! Legacy runs most of these through GraphQL mutations; their errors come
//! back through `deliver_graphql_error!` (message "Unprocessable Entity",
//! `app/api/app/graphql_dependency.rb:172`) or `deliver_error! 422, errors:`
//! (message "Validation Failed"), with the domain messages as plain strings.
//! A pending review is visible only to its author (GraphQL hides it).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;

use gitvault_api::platform::clock::Clock;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, Authed};
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::Oid;
use gitvault_git::compare::CompareReader;
use gitvault_issues::ids::UserId;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::PullStore;
use gitvault_pulls::review_requests::{fulfil, ReviewRequest, Reviewer};
use gitvault_pulls::reviews::{self, DismissError, Review, ReviewId, ReviewState, SubmitEvent, SubmitFacts};
use gitvault_pulls::PullError;

use crate::common::{
    authenticate, errors_response, find_pull, internal, invalid_request, opt_string, opt_strings, parse_object,
    respond, storage, ErrorEntry, Need, Result,
};
use crate::handlers::{requested_users, simple_pull_response};
use crate::serial::{self, RequestedBody};
use crate::{People, PullQueries, PullsBackend};

fn visible(r: &Review, p: &Principal) -> bool {
    r.state != ReviewState::Pending || p.actor_id() == Some(r.user.0)
}

async fn find_review<B: PullsBackend>(b: &B, p: &Principal, pull: &PullRequest, id: &str) -> Result<Review> {
    let id: u64 = id
        .bytes()
        .all(|c| c.is_ascii_digit())
        .then(|| id.parse().ok())
        .flatten()
        .ok_or_else(ApiError::not_found)?;
    let all = b.pulls().reviews(pull.id).await.map_err(storage)?;
    all.into_iter()
        .find(|r| r.id == ReviewId(id) && visible(r, p))
        .ok_or_else(ApiError::not_found)
}

async fn review_response<B: PullsBackend>(b: &B, p: &Principal, repo: &RepoInfo, pull: &PullRequest, r: &Review) -> Result<Response> {
    let at = b.pulls().review_submitted_at(r.id).await.map_err(storage)?;
    Ok(json_response(StatusCode::OK, &serial::review(b, p, repo, pull, r, at)))
}

fn graphql_error(cfg: &gitvault_api::ApiConfig, messages: Vec<String>) -> Response {
    let errs: Vec<_> = messages.into_iter().map(ErrorEntry::Text).collect();
    errors_response(cfg, "Unprocessable Entity", &errs)
}

fn mutation_error(cfg: &gitvault_api::ApiConfig, messages: Vec<String>) -> Response {
    let errs: Vec<_> = messages.into_iter().map(ErrorEntry::Text).collect();
    errors_response(cfg, "Validation Failed", &errs)
}

fn messages(e: &PullError) -> Vec<String> {
    match e {
        PullError::Validation(errs) => errs.iter().map(|e| e.full_message()).collect(),
        other => vec![other.to_string()],
    }
}

fn parse_event(v: &str) -> Option<SubmitEvent> {
    match v {
        "APPROVE" => Some(SubmitEvent::Approve),
        "REQUEST_CHANGES" => Some(SubmitEvent::RequestChanges),
        "COMMENT" => Some(SubmitEvent::Comment),
        _ => None,
    }
}

fn invalid_event(v: &str) -> ApiError {
    invalid_request(&format!(
        "{v:?} is not a member of [\"APPROVE\", \"REQUEST_CHANGES\", \"COMMENT\", \"PENDING\"]."
    ))
}

async fn submit_facts<B: PullsBackend>(b: &B, repo: &RepoInfo, pull: &PullRequest, user: u64) -> SubmitFacts {
    let explicit = b.can_review(repo.id, user) || allowed(b, &Principal::actor(user), Action::WriteRef, repo.id);
    SubmitFacts {
        pull_author: Some(pull.author),
        reviewer_can_approve: explicit,
        reviewer_can_request_changes: explicit,
        ..SubmitFacts::default()
    }
}

/// Marks the review requests a submitted review fulfils.
async fn fulfil_requests<B: PullsBackend>(b: &B, pull: &PullRequest, r: &Review) -> Result<()> {
    let mut reqs = b.pulls().review_requests(pull.id).await.map_err(storage)?;
    let before = reqs.clone();
    fulfil(&mut reqs, r.id, r.user, |_, _| false);
    for (new, old) in reqs.iter().zip(before.iter()) {
        if new != old {
            b.pulls().save_review_request(new).await.map_err(storage)?;
        }
    }
    Ok(())
}

/// pulls/list-reviews (pull_request_reviews.rb:244), paginated by
/// `totalCount`.
pub async fn list<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        let all: Vec<Review> =
            b.pulls().reviews(pull.id).await.map_err(storage)?.into_iter().filter(|r| visible(r, &p)).collect();
        let mut pg = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
        pg.collection_size = Some(all.len() as u64);
        let mut body = Vec::new();
        for r in all.iter().skip(pg.offset() as usize).take(pg.per_page as usize) {
            let at = b.pulls().review_submitted_at(r.id).await.map_err(storage)?;
            body.push(serial::review(&*b, &p, &repo, &pull, r, at));
        }
        let mut res = json_response(StatusCode::OK, &body);
        let mut links =
            LinkCollection::new(format!("{}/repositories/{id}/pulls/{number}/reviews", cfg.api_base), raw.as_deref());
        pg.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        Ok(res)
    })
    .await
}

/// pulls/get-review (pull_request_reviews.rb:279).
pub async fn get_one<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, review_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        let r = find_review(&*b, &p, &pull, &review_id).await?;
        review_response(&*b, &p, &repo, &pull, &r).await
    })
    .await
}

/// pulls/create-review (pull_request_reviews.rb:29). Without `event` the
/// review stays pending. Inline `comments` become threads of the review
/// ([`PullsBackend::add_review_comments`]), pending until it is submitted;
/// when the submission or a comment is invalid nothing is saved (legacy
/// builds them in one transaction). `threads` (the GraphQL-shaped
/// alternative) is refused.
pub async fn create<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::SignedIn).await?;
        let actor = p.actor_id().ok_or_else(|| ApiError::status(401))?;
        let data = parse_object(&body)?;
        let event = match opt_string(&data, "event")? {
            None => None,
            Some(e) if e == "PENDING" => None,
            Some(e) => Some(parse_event(&e).ok_or_else(|| invalid_event(&e))?),
        };
        if data.get("threads").and_then(|v| v.as_array()).is_some_and(|a| !a.is_empty()) {
            return Ok(graphql_error(&cfg, vec!["threads are not supported".to_owned()]));
        }
        let comments: Vec<serde_json::Value> =
            data.get("comments").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let head_sha = match opt_string(&data, "commit_id")? {
            Some(s) => Oid::new(&s).ok_or_else(|| {
                ApiError::validation(format!("Invalid request.\n\n{s:?} is not a valid commit oid."))
            })?,
            None => pull.head.sha.clone(),
        };
        let existing = b.pulls().reviews(pull.id).await.map_err(storage)?;
        if let Err(e) = reviews::validate_new_pending(&existing, UserId(actor)) {
            return Ok(graphql_error(&cfg, messages(&e)));
        }
        let base_repo = pull.base.repo.unwrap_or(pull.repo);
        let merge_base =
            b.compare().merge_base(base_repo, &pull.base.sha, &head_sha).await.map_err(internal)?;
        let mut review = Review {
            id: b.pulls().next_review_id().await.map_err(storage)?,
            pull: pull.id,
            user: UserId(actor),
            state: ReviewState::Pending,
            body: opt_string(&data, "body")?,
            head_sha,
            merge_base_sha: merge_base,
            comment_count: 0,
        };
        if let Some(ev) = event {
            let facts = submit_facts(&*b, &repo, &pull, actor).await;
            if let Err(e) = reviews::submit(&mut review, ev, &facts) {
                return Ok(graphql_error(&cfg, messages(&e)));
            }
        }
        b.pulls().save_review(&review).await.map_err(storage)?;
        if !comments.is_empty() {
            match b.add_review_comments(&p, &pull, &review, &comments).await {
                Ok(n) => {
                    review.comment_count = n;
                    b.pulls().save_review(&review).await.map_err(storage)?;
                }
                Err(errors) => {
                    b.pulls().delete_review(review.id).await.map_err(storage)?;
                    return Ok(graphql_error(&cfg, errors));
                }
            }
        }
        if review.state != ReviewState::Pending {
            b.pulls().set_review_submitted_at(review.id, b.clock().now_unix()).await.map_err(storage)?;
            fulfil_requests(&*b, &pull, &review).await?;
            b.submit_review_comments(&pull, &review).await;
        }
        review_response(&*b, &p, &repo, &pull, &review).await
    })
    .await
}

/// pulls/update-review (pull_request_reviews.rb:193): the review's author
/// changes its body.
pub async fn update<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, review_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::SignedIn).await?;
        let mut r = find_review(&*b, &p, &pull, &review_id).await?;
        if p.actor_id() != Some(r.user.0) {
            return Err(ApiError::not_found());
        }
        let data = parse_object(&body)?;
        let Some(text) = opt_string(&data, "body")? else {
            return Err(invalid_request("\"body\" wasn't supplied."));
        };
        r.body = Some(text);
        b.pulls().save_review(&r).await.map_err(storage)?;
        review_response(&*b, &p, &repo, &pull, &r).await
    })
    .await
}

/// pulls/delete-pending-review (pull_request_reviews.rb:115): only the
/// author's pending review.
pub async fn delete<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, review_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::SignedIn).await?;
        let r = find_review(&*b, &p, &pull, &review_id).await?;
        if p.actor_id() != Some(r.user.0) {
            return Err(ApiError::not_found());
        }
        // pull_request_reviews.rb:150
        if r.state != ReviewState::Pending {
            return Err(ApiError::validation("Can not delete a non-pending pull request review"));
        }
        let res = review_response(&*b, &p, &repo, &pull, &r).await?;
        if !b.pulls().delete_review(r.id).await.map_err(storage)? {
            return Err(ApiError::validation("Could not destroy pull request review."));
        }
        Ok(res)
    })
    .await
}

/// pulls/submit-review (pull_request_review_events.rb:24).
pub async fn submit<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, review_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::SignedIn).await?;
        let mut r = find_review(&*b, &p, &pull, &review_id).await?;
        if p.actor_id() != Some(r.user.0) {
            return Err(ApiError::not_found());
        }
        let data = parse_object(&body)?;
        let event = match opt_string(&data, "event")? {
            Some(e) => parse_event(&e).ok_or_else(|| invalid_event(&e))?,
            None => return Err(invalid_request("\"event\" wasn't supplied.")),
        };
        if let Some(text) = opt_string(&data, "body")? {
            r.body = Some(text);
        }
        let facts = submit_facts(&*b, &repo, &pull, r.user.0).await;
        if let Err(e) = reviews::submit(&mut r, event, &facts) {
            return Ok(mutation_error(&cfg, messages(&e)));
        }
        b.pulls().save_review(&r).await.map_err(storage)?;
        b.pulls().set_review_submitted_at(r.id, b.clock().now_unix()).await.map_err(storage)?;
        fulfil_requests(&*b, &pull, &r).await?;
        b.submit_review_comments(&pull, &r).await;
        review_response(&*b, &p, &repo, &pull, &r).await
    })
    .await
}

/// pulls/dismiss-review (pull_request_review_events.rb:65): push access;
/// `PullRequests::DismissReview` rules and messages. Restricted dismissals
/// (the 403 at line 73) are not modelled.
pub async fn dismiss<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, review_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::Write).await?;
        let mut r = find_review(&*b, &p, &pull, &review_id).await?;
        let data = parse_object(&body)?;
        let message = opt_string(&data, "message")?;
        let actor = UserId(p.actor_id().unwrap_or(0));
        match reviews::dismiss_by_user(&mut r, actor, true, message.as_deref(), pull.is_open()) {
            Ok(event) => {
                b.pulls().save_review(&r).await.map_err(storage)?;
                b.pulls().record_dismissal(&event).await.map_err(storage)?;
                review_response(&*b, &p, &repo, &pull, &r).await
            }
            Err(DismissError::NotPermitted(_)) => Err(ApiError::not_found()),
            Err(DismissError::Validation(m)) => Ok(mutation_error(&cfg, vec![m])),
        }
    })
    .await
}

// ------------------------------------------------------------- review requests

/// pulls/list-requested-reviewers (pull_request_review_requests.rb:141).
pub async fn list_requested<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (_, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        let users = requested_users(&*b, &pull).await?;
        Ok(json_response(StatusCode::OK, &RequestedBody { users, teams: Vec::new() }))
    })
    .await
}

fn not_collaborator(repo: &RepoInfo, what: &str) -> ApiError {
    ApiError::validation(format!(
        "Reviews may only be requested from collaborators. One or more of the {what} you specified is not a collaborator of the {}/{} repository.",
        repo.owner_login, repo.name
    ))
}

/// pulls/request-reviewers (pull_request_review_requests.rb:19). Unknown
/// logins are ignored, as `User.where(login:)` does. Team review requests
/// are not modelled: any `team_reviewers` entry fails the team lookup.
pub async fn request<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::AuthorOrWrite(0)).await?;
        let data = parse_object(&body)?;
        let logins = opt_strings(&data, "reviewers")?.unwrap_or_default();
        let teams = opt_strings(&data, "team_reviewers")?.unwrap_or_default();
        let people: Vec<crate::Person> = logins.iter().filter_map(|l| b.people().by_login(l)).collect();
        let (bots, users): (Vec<_>, Vec<_>) = people.into_iter().partition(|u| u.kind == crate::PersonKind::Bot);
        // pull_request_review_requests.rb:56-63
        if !teams.is_empty() {
            return Err(not_collaborator(&repo, "teams"));
        }
        if users.iter().any(|u| u.id == pull.author.0) {
            return Err(ApiError::validation("Review cannot be requested from pull request author."));
        }
        if users.iter().any(|u| !b.can_review(repo.id, u.id)) {
            return Err(not_collaborator(&repo, "users or teams"));
        }
        let existing = b.pulls().review_requests(pull.id).await.map_err(storage)?;
        for u in users.iter().chain(bots.iter()) {
            let reviewer = Reviewer::User(UserId(u.id));
            if existing.iter().any(|r| r.reviewer == reviewer && r.is_pending() && !r.dismissed) {
                continue;
            }
            let req = ReviewRequest {
                id: b.pulls().next_review_request_id().await.map_err(storage)?,
                pull: pull.id,
                reviewer,
                fulfilled_by: Vec::new(),
                dismissed: false,
                dismissed_via_assignment: false,
            };
            b.pulls().save_review_request(&req).await.map_err(storage)?;
        }
        simple_pull_response(&*b, &p, &repo, pull, StatusCode::CREATED).await
    })
    .await
}

/// pulls/remove-requested-reviewers (pull_request_review_requests.rb:100):
/// `reviewers` is required; logins match case-insensitively.
pub async fn remove_requested<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::AuthorOrWrite(0)).await?;
        let data = parse_object(&body)?;
        let Some(logins) = opt_strings(&data, "reviewers")? else {
            return Err(invalid_request("\"reviewers\" wasn't supplied."));
        };
        let remove: Vec<String> = logins.iter().map(|l| l.to_ascii_lowercase()).collect();
        let reqs = b.pulls().review_requests(pull.id).await.map_err(storage)?;
        for mut r in reqs.into_iter().filter(|r| r.is_pending() && !r.dismissed) {
            let Reviewer::User(u) = r.reviewer else { continue };
            let hit = b.people().get(u.0).is_some_and(|person| remove.contains(&person.login.to_ascii_lowercase()));
            if hit {
                r.dismiss(false);
                b.pulls().save_review_request(&r).await.map_err(storage)?;
            }
        }
        simple_pull_response(&*b, &p, &repo, pull, StatusCode::OK).await
    })
    .await
}
