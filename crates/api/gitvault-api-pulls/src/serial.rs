//! JSON bodies, in legacy key order.

use serde::Serialize;
use serde_json::value::RawValue;

use gitvault_api::encode::legacy_encode;
use gitvault_api::shared::node_id::{node_id, repo_scoped_node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::reviews::Review;

use crate::{AssociationSubject, People, Person, PersonKind, PullCounts, PullMeta, PullsBackend};

pub(crate) fn time(secs: u64) -> String {
    xmlschema(secs as i64)
}

/// `owner/name`, legacy-encoded.
pub(crate) fn repo_path(repo: &RepoInfo) -> String {
    legacy_encode(&format!("{}/{}", repo.owner_login, repo.name))
}

/// `simple_user_hash` (`app/api/serializer/user_dependency.rb:17`).
#[derive(Serialize)]
pub struct UserBody {
    login: String,
    id: u64,
    node_id: String,
    avatar_url: String,
    gravatar_id: &'static str,
    url: String,
    html_url: String,
    followers_url: String,
    following_url: String,
    gists_url: String,
    starred_url: String,
    subscriptions_url: String,
    organizations_url: String,
    repos_url: String,
    events_url: String,
    received_events_url: String,
    #[serde(rename = "type")]
    kind: &'static str,
    user_view_type: &'static str,
    site_admin: bool,
}

pub(crate) fn user<B: PullsBackend>(b: &B, p: &Person) -> UserBody {
    let base = format!("{}{}", b.config().api_base, legacy_encode(&format!("/users/{}", p.login)));
    UserBody {
        login: p.login.clone(),
        id: p.id,
        node_id: node_id(if p.kind == PersonKind::Organization { "O" } else { "U" }, p.id),
        avatar_url: format!("{}/u/{}?v=4", b.avatars_base(), p.id),
        gravatar_id: "",
        url: base.clone(),
        html_url: format!("{}/{}", b.web_base(), p.login),
        followers_url: format!("{base}/followers"),
        following_url: format!("{base}/following{{/other_user}}"),
        gists_url: format!("{base}/gists{{/gist_id}}"),
        starred_url: format!("{base}/starred{{/owner}}{{/repo}}"),
        subscriptions_url: format!("{base}/subscriptions"),
        organizations_url: format!("{base}/orgs"),
        repos_url: format!("{base}/repos"),
        events_url: format!("{base}/events{{/privacy}}"),
        received_events_url: format!("{base}/received_events"),
        kind: match p.kind {
            PersonKind::User => "User",
            PersonKind::Bot => "Bot",
            PersonKind::Organization => "Organization",
        },
        user_view_type: "public",
        site_admin: p.site_admin,
    }
}

pub(crate) fn user_by_id<B: PullsBackend>(b: &B, id: u64) -> Option<UserBody> {
    b.people().get(id).map(|p| user(b, &p))
}

pub(crate) fn user_by_login<B: PullsBackend>(b: &B, login: Option<&str>) -> Option<UserBody> {
    login.and_then(|l| b.people().by_login(l)).map(|p| user(b, &p))
}

/// The default `author_association`: OWNER for the repository owner,
/// COLLABORATOR for push access, otherwise NONE. MEMBER, CONTRIBUTOR and
/// FIRST_TIME* need organization membership and contribution history, which
/// only a backend knows ([`PullsBackend::author_association`]).
pub fn default_association<B: PullsBackend + ?Sized>(b: &B, repo: &RepoInfo, user: u64) -> &'static str {
    let owner = b.people().get(user).is_some_and(|p| p.login.eq_ignore_ascii_case(&repo.owner_login));
    if owner {
        "OWNER"
    } else if b.authz().decide(&Principal::actor(user), Action::WriteRef, repo.id) == Decision::Allow {
        "COLLABORATOR"
    } else {
        "NONE"
    }
}

#[derive(Serialize)]
pub struct Href {
    href: String,
}

fn href(s: &str) -> Href {
    Href { href: s.to_owned() }
}

#[derive(Serialize)]
pub struct Side {
    label: String,
    #[serde(rename = "ref")]
    ref_name: String,
    sha: String,
    user: Option<UserBody>,
    repo: Option<Box<RawValue>>,
}

#[derive(Serialize)]
pub struct PullLinks {
    #[serde(rename = "self")]
    self_: Href,
    html: Href,
    issue: Href,
    comments: Href,
    review_comments: Href,
    review_comment: Href,
    commits: Href,
    statuses: Href,
}

/// The `full: true` part of `pull_request_hash` and the diff stats.
#[derive(Serialize)]
pub struct Full {
    pub merged: bool,
    pub mergeable: Option<bool>,
    pub rebaseable: Option<bool>,
    pub mergeable_state: &'static str,
    pub merged_by: Option<UserBody>,
    pub comments: u64,
    pub review_comments: u64,
    pub maintainer_can_modify: bool,
    pub commits: u64,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
}

/// `pull_request_hash` (`app/api/serializer/pulls_dependency.rb:21`).
/// Assignees, labels, milestones, auto-merge and lock reasons are not
/// modelled by the pulls domain and serialize empty.
#[derive(Serialize)]
pub struct PullBody {
    url: String,
    id: u64,
    node_id: String,
    html_url: String,
    diff_url: String,
    patch_url: String,
    issue_url: String,
    number: u64,
    state: &'static str,
    locked: bool,
    title: String,
    user: Option<UserBody>,
    body: Option<String>,
    created_at: String,
    updated_at: String,
    closed_at: Option<String>,
    merged_at: Option<String>,
    merge_commit_sha: Option<String>,
    assignees: Vec<UserBody>,
    requested_reviewers: Vec<UserBody>,
    requested_teams: Vec<()>,
    labels: Vec<()>,
    milestone: Option<()>,
    draft: bool,
    commits_url: String,
    review_comments_url: String,
    review_comment_url: String,
    comments_url: String,
    statuses_url: String,
    head: Side,
    base: Side,
    _links: PullLinks,
    author_association: &'static str,
    auto_merge: Option<()>,
    assignee: Option<UserBody>,
    active_lock_reason: Option<String>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    full: Option<Full>,
}

/// The body's `updated_at`: the later of the pull request's and its
/// issue's (pulls_dependency.rb:55-59).
pub(crate) fn updated_at(meta: &PullMeta, counts: &PullCounts) -> u64 {
    counts.issue_updated_at.map_or(meta.updated_at, |i| i.max(meta.updated_at))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pull<B: PullsBackend>(
    b: &B,
    viewer: &Principal,
    repo: &RepoInfo,
    p: &PullRequest,
    meta: &PullMeta,
    counts: &PullCounts,
    requested: Vec<UserBody>,
    full: Option<Full>,
) -> PullBody {
    let api = &b.config().api_base;
    let path = repo_path(repo);
    let pull_url = format!("{api}/repos/{path}/pulls/{}", p.number.0);
    let issue_url = format!("{api}/repos/{path}/issues/{}", p.number.0);
    let status_url = format!("{api}/repos/{path}/statuses/{}", p.head.sha.as_str());
    let review_comment_url = format!("{api}/repos/{path}/pulls/comments{{/number}}");
    let html = format!("{}/{path}/pull/{}", b.web_base(), p.number.0);
    let side = |s: &gitvault_pulls::BranchSide| Side {
        label: format!("{}:{}", s.owner_login.as_deref().unwrap_or(""), s.ref_short()),
        ref_name: s.ref_short().to_owned(),
        sha: s.sha.as_str().to_owned(),
        user: user_by_login(b, s.owner_login.as_deref()),
        repo: s.repo.and_then(|r| b.repo_json(r)),
    };
    PullBody {
        url: pull_url.clone(),
        id: p.id.0,
        node_id: repo_scoped_node_id("PR", repo.id, p.id.0),
        html_url: html.clone(),
        diff_url: format!("{html}.diff"),
        patch_url: format!("{html}.patch"),
        issue_url: issue_url.clone(),
        number: p.number.0,
        state: if p.is_open() { "open" } else { "closed" },
        locked: meta.locked,
        title: p.title.clone(),
        user: user_by_id(b, p.author.0),
        body: p.body.clone(),
        created_at: time(meta.created_at),
        updated_at: time(updated_at(meta, counts)),
        closed_at: meta.closed_at.map(time),
        merged_at: meta.merged_at.map(time),
        merge_commit_sha: p
            .merged
            .as_ref()
            .map(|m| m.merge_commit_sha.as_str().to_owned())
            .or_else(|| p.merge_commit_sha.as_ref().map(|o| o.as_str().to_owned())),
        assignees: Vec::new(),
        requested_reviewers: requested,
        requested_teams: Vec::new(),
        labels: Vec::new(),
        milestone: None,
        draft: p.is_draft(),
        commits_url: format!("{pull_url}/commits"),
        review_comments_url: format!("{pull_url}/comments"),
        review_comment_url: review_comment_url.clone(),
        comments_url: format!("{issue_url}/comments"),
        statuses_url: status_url.clone(),
        head: side(&p.head),
        base: side(&p.base),
        _links: PullLinks {
            self_: href(&pull_url),
            html: href(&html),
            issue: href(&issue_url),
            comments: href(&format!("{issue_url}/comments")),
            review_comments: href(&format!("{pull_url}/comments")),
            review_comment: href(&review_comment_url),
            commits: href(&format!("{pull_url}/commits")),
            statuses: href(&status_url),
        },
        author_association: b.author_association(repo, p.author.0, AssociationSubject::PullRequest, viewer),
        auto_merge: None,
        assignee: None,
        active_lock_reason: None,
        full,
    }
}

/// `graphql_pull_request_review_hash`
/// (`app/api/serializer/pull_request_reviews_dependency.rb:118`).
#[derive(Serialize)]
pub struct ReviewBody {
    id: u64,
    node_id: String,
    user: Option<UserBody>,
    body: String,
    state: &'static str,
    html_url: String,
    pull_request_url: String,
    author_association: &'static str,
    _links: ReviewLinks,
    #[serde(skip_serializing_if = "Option::is_none")]
    submitted_at: Option<String>,
    commit_id: String,
}

#[derive(Serialize)]
pub struct ReviewLinks {
    html: Href,
    pull_request: Href,
}

pub(crate) fn review<B: PullsBackend>(
    b: &B,
    viewer: &Principal,
    repo: &RepoInfo,
    p: &PullRequest,
    r: &Review,
    submitted_at: Option<u64>,
) -> ReviewBody {
    let path = repo_path(repo);
    let pull_url = format!("{}/repos/{path}/pulls/{}", b.config().api_base, p.number.0);
    let html = format!("{}/{path}/pull/{}#pullrequestreview-{}", b.web_base(), p.number.0, r.id.0);
    ReviewBody {
        id: r.id.0,
        node_id: repo_scoped_node_id("PRR", repo.id, r.id.0),
        user: user_by_id(b, r.user.0),
        // GraphQL `body` is a non-null String.
        body: r.body.clone().unwrap_or_default(),
        state: r.state.api_name(),
        html_url: html.clone(),
        pull_request_url: pull_url.clone(),
        author_association: b.author_association(repo, r.user.0, AssociationSubject::Review, viewer),
        _links: ReviewLinks { html: href(&html), pull_request: href(&pull_url) },
        submitted_at: submitted_at.map(time),
        commit_id: r.head_sha.as_str().to_owned(),
    }
}

/// `requested_reviewers_hash` (pull_request_reviews_dependency.rb:83).
/// Team review requests are not modelled, so `teams` is empty.
#[derive(Serialize)]
pub struct RequestedBody {
    pub users: Vec<UserBody>,
    pub teams: Vec<()>,
}
