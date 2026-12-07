//! Pull request handlers (`app/api/pulls.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_api::encode::legacy_encode;
use gitvault_api::platform::clock::Clock;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::commit::{commit_body, ActorBody, CommitParts, Verification};
use gitvault_api::shared::node_id::object_node_id;
use gitvault_api::shared::request::{allowed, find_repo, Authed};
use gitvault_core::auth::{Action, Principal};
use gitvault_core::error::{GitError, Rejection, ServiceError};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::FailClosedStatusChecks;
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::service::UpdateRefService;
use gitvault_git::compare::{CommitSummary, CompareReader, FileChange, FileStatus};
use gitvault_issues::ids::UserId;
use gitvault_pulls::merge_method::{merge_method_statuses, CommitInfo, MergeMethod, MessageContext};
use gitvault_pulls::mergeability::{derive_with_draft, CombinedStatus, MergeabilityInputs};
use gitvault_pulls::model::{
    change_base_duplicate_message, validate_body, validate_title, BranchSide, CreateFacts, NewPullRequest, PullRequest,
};
use gitvault_pulls::ports::{DuplicateKey, MergeCommits, MergeOutcome, MergeSpec, PullStore, Signature};
use gitvault_pulls::review_requests::Reviewer;
use gitvault_pulls::reviews::{self, ReviewDecision, ReviewStatus};
use gitvault_pulls::service::{self as pulls_service, MergeRequest};
use gitvault_pulls::{MergeFailCode, PullError};

use crate::common::{
    authenticate, check, ensure_repo_writable, errors_response, find_pull, internal, invalid_request, opt_string,
    parse_object, respond, storage, tip, truthy, ErrorEntry, Need, Result,
};
use crate::serial::{self, Full, UserBody};
use crate::{People, PullMeta, PullQueries, PullsBackend, ReviewPolicyLookup};

/// `GitRPC::Diff::DiffTreeParser::MAX_FILES`.
const MAX_FILES: usize = 3000;
const PROTECTED_BRANCH_DOC: &str = "/articles/about-protected-branches";
const ZERO: &str = "0000000000000000000000000000000000000000";

#[allow(clippy::type_complexity)]
pub(crate) fn service<B: PullsBackend>(
    b: &B,
) -> UpdateRefService<'_, B::Refs, B::Tx, B::Reconcile, B::Authz, B::Protections, B::Hooks, B::Rulesets> {
    UpdateRefService {
        refs: b.refs(),
        tx: b.tx(),
        reconcile: b.reconcile(),
        authz: b.authz(),
        protections: b.protections(),
        hooks: b.hooks(),
        rulesets: b.rulesets(),
        status_checks: &FailClosedStatusChecks,
    }
}

/// Pending user review requests (`requested_user_and_team_reviewers`).
pub(crate) async fn requested_users<B: PullsBackend>(b: &B, pull: &PullRequest) -> Result<Vec<UserBody>> {
    let reqs = b.pulls().review_requests(pull.id).await.map_err(storage)?;
    Ok(reqs
        .iter()
        .filter(|r| r.is_pending() && !r.dismissed)
        .filter_map(|r| match r.reviewer {
            Reviewer::User(u) => serial::user_by_id(b, u.0),
            _ => None,
        })
        .collect())
}

struct Stats {
    commits: u64,
    additions: u64,
    deletions: u64,
    files: Vec<FileChange>,
}

pub(crate) fn repo_of(side: &BranchSide, pull: &PullRequest) -> RepoId {
    side.repo.unwrap_or(pull.repo)
}

/// The historical comparison: commits in head not in base, and the files
/// changed since the merge base.
async fn stats<B: PullsBackend>(b: &B, pull: &PullRequest) -> Result<Stats> {
    let repo = repo_of(&pull.base, pull);
    let c = b.compare();
    let commits = c.rev_list(repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?.len() as u64;
    let from = c.merge_base(repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?.unwrap_or(pull.base.sha.clone());
    let files = c.diff_files(repo, &from, &pull.head.sha, MAX_FILES).await.map_err(internal)?;
    Ok(Stats {
        commits,
        additions: files.iter().map(|f| f.additions).sum(),
        deletions: files.iter().map(|f| f.deletions).sum(),
        files,
    })
}

fn now_sig<B: PullsBackend>(b: &B, name: &str, email: &str) -> Signature {
    Signature { name: name.into(), email: email.into(), time: b.clock().now_unix() as i64, tz: "+0000".into() }
}

/// Git mergeability, computed on read when unknown (legacy enqueues
/// `enqueue_mergeable_update` and reads it later; here the test merge is
/// built synchronously, objects only).
async fn ensure_mergeable<B: PullsBackend>(b: &B, pull: &mut PullRequest) -> Result<()> {
    if !pull.is_open() || pull.mergeable.is_some() {
        return Ok(());
    }
    let (n, e) = b.web_committer();
    let sig = now_sig(b, &n, &e);
    let spec = MergeSpec {
        repo: repo_of(&pull.base, pull),
        method: MergeMethod::Merge,
        base: pull.base.sha.clone(),
        head: pull.head.sha.clone(),
        message: format!("Merge {} into {}", pull.head.sha.as_str(), pull.base.sha.as_str()),
        author: sig.clone(),
        committer: sig,
    };
    match b.merger().create(&spec).await {
        Ok(MergeOutcome::Created(oid)) => {
            pull.mergeable = Some(true);
            pull.merge_commit_sha = Some(oid);
        }
        Ok(MergeOutcome::Conflict { .. }) => pull.mergeable = Some(false),
        Err(_) => return Ok(()),
    }
    // Written over a fresh read: a close or merge since `pull` was read
    // keeps its state, and a moved branch keeps its new shas.
    let Some(mut cur) = b.pulls().get(pull.repo, pull.number).await.map_err(storage)? else { return Ok(()) };
    if cur.is_open() && cur.head.sha == pull.head.sha && cur.base.sha == pull.base.sha {
        cur.mergeable = pull.mergeable;
        cur.merge_commit_sha = pull.merge_commit_sha.clone();
        b.pulls().update(&cur).await.map_err(storage)?;
    }
    *pull = cur;
    Ok(())
}

async fn full<B: PullsBackend>(b: &B, p: &Principal, pull: &mut PullRequest) -> Result<Full> {
    ensure_mergeable(b, pull).await?;
    let s = stats(b, pull).await?;
    let base_repo = repo_of(&pull.base, pull);
    let base_exists = tip(b, base_repo, pull.base.ref_short()).await?.is_some();
    let behind = if pull.is_open() {
        b.compare().ahead_behind(base_repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?.1
    } else {
        0
    };
    let state = derive_with_draft(
        &MergeabilityInputs {
            base_ref_exists: base_exists,
            mergeable: pull.mergeable,
            viewer_present: *p != Principal::Anonymous,
            viewer_unverified_email: false,
            protection: None,
            rules_to_consider: Vec::new(),
            strict_status_checks: false,
            up_to_date: behind == 0,
            base_locked_for_merge_queue: false,
            invalid_merge_queue_config: false,
            action_required_check_suites: false,
            combined_status: CombinedStatus::None,
            has_pre_receive_hooks: false,
            merge_method: None,
        },
        pull.is_draft(),
    );
    let mergeable = if pull.is_merged() { None } else { pull.mergeable };
    Ok(Full {
        merged: pull.is_merged(),
        mergeable,
        rebaseable: mergeable,
        mergeable_state: state.as_str(),
        merged_by: pull.merged.as_ref().and_then(|m| serial::user_by_id(b, m.by.0)),
        comments: 0,
        review_comments: 0,
        maintainer_can_modify: pull.maintainer_can_modify(),
        commits: s.commits,
        additions: s.additions,
        deletions: s.deletions,
        changed_files: s.files.len() as u64,
    })
}

async fn pull_response<B: PullsBackend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    mut pull: PullRequest,
    with_full: bool,
    status: StatusCode,
) -> Result<Response> {
    let full = if with_full { Some(full(b, p, &mut pull).await?) } else { None };
    let meta = b.pulls().meta(pull.id).await.map_err(storage)?;
    let counts = b.pull_counts(&pull, p);
    let full = full.map(|f| serial::Full { comments: counts.comments, review_comments: counts.review_comments, ..f });
    let requested = requested_users(b, &pull).await?;
    Ok(json_response(status, &serial::pull(b, p, repo, &pull, &meta, &counts, requested, full)))
}

/// Pull request bodies for other crates (`pull_request_hash`).
pub struct PullJson;

impl PullJson {
    /// `pull_request_hash(pull, full: true)`, the body of pulls/get, as
    /// activity events carry it (`attributes/pull_request.rb`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `p`: who reads it (the activity consumer reads anonymously).
    /// - `repo`: the pull request's repository.
    /// - `pull`: the pull request.
    ///
    /// # Note
    /// Visibility is the caller's to check.
    ///
    /// # Returns
    /// The body as JSON text in legacy field order, or `None` when a store
    /// or git read fails.
    pub async fn full<B: PullsBackend>(
        b: &B,
        p: &Principal,
        repo: &RepoInfo,
        mut pull: PullRequest,
    ) -> Option<String> {
        let f = full(b, p, &mut pull).await.ok()?;
        let meta = b.pulls().meta(pull.id).await.ok()?;
        let counts = b.pull_counts(&pull, p);
        let f = serial::Full { comments: counts.comments, review_comments: counts.review_comments, ..f };
        let requested = requested_users(b, &pull).await.ok()?;
        serde_json::to_string(&serial::pull(b, p, repo, &pull, &meta, &counts, requested, Some(f))).ok()
    }
}

pub(crate) async fn simple_pull_response<B: PullsBackend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    pull: PullRequest,
    status: StatusCode,
) -> Result<Response> {
    pull_response(b, p, repo, pull, false, status).await
}

fn add_links(res: &mut Response, url: String, raw: Option<&str>, pager: &Paginator) {
    let mut links = LinkCollection::new(url, raw);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
}

fn pager(q: &HashMap<String, String>) -> Paginator {
    Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str))
}

// ------------------------------------------------------------- list

/// pulls/list (pulls.rb:17). `state` open (default), closed or all;
/// `head` filters only when qualified as `owner:ref`; `base` filters base
/// branches of this repository; `sort` created (default), updated,
/// popularity, long-running; `direction` desc by default when `sort` is
/// absent, asc otherwise (`filtered_and_ordered`, finders_dependency.rb:225).
pub async fn list<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        check(&*b, &p, &repo, Need::Read)?;
        let mut pulls = b.pulls().list(repo.id).await.map_err(storage)?;
        let state = q.get("state").map(String::as_str).unwrap_or("");
        pulls.retain(|pr| {
            if state.contains("close") {
                !pr.is_open()
            } else if state == "all" {
                true
            } else {
                pr.is_open()
            }
        });
        if let Some(head) = q.get("head") {
            let mut parts = head.rsplitn(2, ':');
            let head_ref = parts.next().unwrap_or("");
            if let Some(owner) = parts.next() {
                pulls.retain(|pr| {
                    pr.head.owner_login.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(owner))
                        && pr.head.ref_short() == head_ref
                });
            }
        }
        if let Some(base) = q.get("base") {
            pulls.retain(|pr| pr.base.ref_short() == base && repo_of(&pr.base, pr) == pr.repo);
        }
        let mut metas = HashMap::new();
        let mut counts = HashMap::new();
        for pr in &pulls {
            metas.insert(pr.id, b.pulls().meta(pr.id).await.map_err(storage)?);
            counts.insert(pr.id, b.pull_counts(pr, &p));
        }
        let sort = q.get("sort").map(String::as_str).filter(|s| !s.is_empty());
        let direction = match (sort, q.get("direction")) {
            (_, Some(d)) => d.to_ascii_lowercase(),
            (None, None) => "desc".into(),
            (Some(_), None) => "asc".into(),
        };
        let key = |pr: &PullRequest| -> (i64, u64) {
            let m = &metas[&pr.id];
            let c = &counts[&pr.id];
            let updated = serial::updated_at(m, c) as i64;
            let k = match sort.unwrap_or("created") {
                "updated" => updated,
                // `popularity` is the issue comment count.
                "popularity" => c.comments as i64,
                "long-running" | "longevity" => updated - m.created_at as i64,
                _ => m.created_at as i64,
            };
            (k, pr.id.0)
        };
        pulls.sort_by_key(key);
        if direction != "asc" {
            pulls.reverse();
        }
        let mut pg = pager(&q);
        pg.collection_size = Some(pulls.len() as u64);
        let mut body = Vec::new();
        for pr in pulls.into_iter().skip(pg.offset() as usize).take(pg.per_page as usize) {
            let requested = requested_users(&*b, &pr).await?;
            body.push(serial::pull(&*b, &p, &repo, &pr, &metas[&pr.id], &counts[&pr.id], requested, None));
        }
        let mut res = json_response(StatusCode::OK, &body);
        add_links(&mut res, format!("{}/repositories/{id}/pulls", cfg.api_base), raw.as_deref(), &pg);
        Ok(res)
    })
    .await
}

// ------------------------------------------------------------- create

/// pulls/create (pulls.rb:221). Same-repository pull requests only: a head
/// qualified with another owner (a fork) or `head_repo` naming another
/// repository is a `head` validation error, since the repository network
/// is not available here. Converting an issue (`issue`) is not supported.
pub async fn create<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        check(&*b, &p, &repo, Need::SignedIn)?;
        let actor = p.actor_id().ok_or_else(|| ApiError::status(401))?;
        let data = parse_object(&body)?;
        let title = opt_string(&data, "title")?;
        let pr_body = opt_string(&data, "body")?;
        let base = opt_string(&data, "base")?.unwrap_or_default();
        let head = opt_string(&data, "head")?.unwrap_or_default();
        let head_repo = opt_string(&data, "head_repo")?;
        let draft = truthy(data.get("draft"));

        // pulls.rb:276
        if data.contains_key("issue") && data.contains_key("title") {
            return Err(ApiError::validation("You may only provide an issue number or a title string, but not both."));
        }
        if data.contains_key("issue") {
            return Ok(errors_response(
                &cfg,
                "The specified issue does not exist.",
                &[ErrorEntry::Api { message: None, resource: "PullRequest", field: "issue", code: "invalid" }],
            ));
        }
        // pulls.rb:334-342
        if base.is_empty() {
            return Ok(errors_response(&cfg, "Validation Failed", &[ErrorEntry::api("base", "missing_field")]));
        }
        if base.contains(':') {
            return Ok(errors_response(&cfg, "Validation Failed", &[ErrorEntry::api("base", "invalid")]));
        }
        let head = head.replacen("refs/heads/", "", 1);
        let base = base.replacen("refs/heads/", "", 1);
        let (head_owner, head_ref) = match head.rsplit_once(':') {
            Some((o, r)) => (Some(o.to_owned()), r.to_owned()),
            None => (None, head.clone()),
        };
        let foreign_head = head_owner.as_deref().is_some_and(|o| !o.eq_ignore_ascii_case(&repo.owner_login))
            || head_repo.as_deref().is_some_and(|r| !r.eq_ignore_ascii_case(&format!("{}/{}", repo.owner_login, repo.name)));

        let base_tip = tip(&*b, repo.id, &base).await?;
        let head_tip = if foreign_head || head_ref.is_empty() { None } else { tip(&*b, repo.id, &head_ref).await? };
        let zero = Oid::new(ZERO).expect("zero oid");
        let (commits_pending, common_ancestor) = match (&base_tip, &head_tip) {
            (Some(bt), Some(ht)) => {
                let c = b.compare();
                let ahead = c.ahead_behind(repo.id, bt, ht).await.map_err(internal)?.0;
                let mb = c.merge_base(repo.id, bt, ht).await.map_err(internal)?;
                (ahead > 0, mb.is_some())
            }
            _ => (true, true),
        };
        let new = NewPullRequest {
            repo: repo.id,
            author: UserId(actor),
            title: title.unwrap_or_default(),
            body: pr_body,
            base: BranchSide {
                repo: Some(repo.id),
                owner_login: Some(repo.owner_login.clone()),
                ref_name: base.clone(),
                sha: base_tip.clone().unwrap_or(zero.clone()),
            },
            head: BranchSide {
                repo: Some(repo.id),
                owner_login: Some(repo.owner_login.clone()),
                ref_name: head_ref.clone(),
                sha: head_tip.clone().unwrap_or(zero),
            },
            draft,
            // Fork collaboration only applies to cross-repository pull requests.
            maintainer_can_modify: false,
        };
        let facts = CreateFacts {
            commits_pending,
            common_ancestor,
            base_ref_exists: base_tip.is_some(),
            head_ref_exists: head_tip.is_some(),
            ..CreateFacts::default()
        };
        match pulls_service::open_pull_request(b.pulls(), b.issues(), new, facts).await {
            Ok(pull) => {
                let now = b.clock().now_unix();
                b.pulls()
                    .set_meta(pull.id, PullMeta { created_at: now, updated_at: now, ..PullMeta::default() })
                    .await
                    .map_err(storage)?;
                pull_response(&*b, &p, &repo, pull, true, StatusCode::CREATED).await
            }
            Err(PullError::Validation(errs)) => {
                // pulls.rb:403-413
                let mut branch = Vec::new();
                if errs.iter().any(|e| e.attribute == "base_ref") {
                    branch.push(ErrorEntry::api("base", "invalid"));
                }
                if errs.iter().any(|e| e.attribute == "head_ref") {
                    branch.push(ErrorEntry::api("head", "invalid"));
                }
                if branch.is_empty() {
                    branch = errs.iter().map(|e| ErrorEntry::model("PullRequest", e)).collect();
                }
                Ok(errors_response(&cfg, "Validation Failed", &branch))
            }
            Err(e) => Err(pull_error(e)),
        }
    })
    .await
}

fn pull_error(e: PullError) -> ApiError {
    match e {
        PullError::NotFound => ApiError::not_found(),
        PullError::Halted(m) => ApiError::validation(m),
        PullError::Merge(f) => ApiError::new(405, f.message),
        PullError::Validation(_) => ApiError::status(422),
        PullError::Storage(s) => internal(s),
        PullError::Git(g) => internal(g),
        PullError::Service(s) => ApiError::from_service(&s),
    }
}

// ------------------------------------------------------------- get

/// pulls/get (pulls.rb:419), `full: true`. The diff and patch media types
/// are not served.
pub async fn get_one<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        pull_response(&*b, &p, &repo, pull, true, StatusCode::OK).await
    })
    .await
}

// ------------------------------------------------------------- update

/// pulls/update (pulls.rb:497): title, body, state, base and
/// maintainer_can_modify.
pub async fn update<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, mut pull) = find_pull(&*b, &p, &id, &number, Need::AuthorOrWrite(0)).await?;
        let data = parse_object(&body)?;
        let actor = p.actor_id().unwrap_or(0);

        // pulls.rb:520
        if data.contains_key("maintainer_can_modify") && actor != pull.author.0 {
            return Ok(errors_response(
                &cfg,
                "Validation Failed",
                &[ErrorEntry::Api {
                    message: Some("Only the pull request author may change the maintainer_can_modify value".into()),
                    resource: "PullRequest",
                    field: "maintainer_can_modify",
                    code: "invalid",
                }],
            ));
        }
        let mut meta = b.pulls().meta(pull.id).await.map_err(storage)?;
        let now = b.clock().now_unix();
        let mut errors = Vec::new();
        if let Some(t) = opt_string(&data, "title")? {
            errors.extend(validate_title(&t));
            pull.title = t;
        }
        let state = opt_string(&data, "state")?.unwrap_or_default().to_ascii_lowercase();
        if state.starts_with("close") && pull.is_open() {
            pull.issue_open = false;
            meta.closed_at = Some(now);
        } else if state.starts_with("open") && !pull.is_open() && !pull.is_merged() {
            pull.issue_open = true;
            meta.closed_at = None;
        }
        if data.contains_key("body") {
            let body = opt_string(&data, "body")?;
            errors.extend(validate_body(body.as_deref(), false));
            pull.body = body;
        }
        if data.contains_key("maintainer_can_modify") {
            // Same-repository pull requests cannot grant fork collaboration.
            pull.fork_collab_allowed = truthy(data.get("maintainer_can_modify")) && pull.is_cross_repo();
        }
        if let Some(new_base) = opt_string(&data, "base")? {
            let new_base = new_base.replacen("refs/heads/", "", 1);
            let base_repo = repo_of(&pull.base, &pull);
            let invalid = |m: String| {
                errors_response(
                    &cfg,
                    "Validation Failed",
                    &[ErrorEntry::Api { message: Some(m), resource: "PullRequest", field: "base", code: "invalid" }],
                )
            };
            let Some(new_tip) = tip(&*b, base_repo, &new_base).await? else {
                return Ok(invalid(format!("Proposed base branch '{new_base}' was not found")));
            };
            if new_base != pull.base.ref_short() {
                let dup = b
                    .pulls()
                    .open_duplicate_exists(&DuplicateKey {
                        repo: pull.repo,
                        base_repo: pull.base.repo,
                        base_ref: new_base.clone(),
                        head_repo: pull.head.repo,
                        head_ref: pull.head.ref_name.clone(),
                    })
                    .await
                    .map_err(storage)?;
                if dup && pull.is_open() {
                    return Ok(invalid(change_base_duplicate_message(&new_base, pull.head.ref_short())));
                }
                pull.base.ref_name = new_base;
                pull.base.sha = new_tip;
                pull.mergeable = None;
                pull.merge_commit_sha = None;
            }
        }
        if !errors.is_empty() {
            let errs: Vec<_> = errors.iter().map(|e| ErrorEntry::model("PullRequest", e)).collect();
            return Ok(errors_response(&cfg, "Validation Failed", &errs));
        }
        meta.updated_at = now;
        b.pulls().update(&pull).await.map_err(storage)?;
        b.pulls().set_meta(pull.id, meta).await.map_err(storage)?;
        pull_response(&*b, &p, &repo, pull, true, StatusCode::OK).await
    })
    .await
}

// ------------------------------------------------------------- merge

/// pulls/check-if-merged (pulls.rb:636): 204 when merged, else 404.
pub async fn check_merged<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (_, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        if pull.is_merged() {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Err(ApiError::not_found())
        }
    })
    .await
}

#[derive(Serialize)]
struct MergedBody<'a> {
    sha: &'a str,
    merged: bool,
    message: &'static str,
}

fn merged_ok(sha: &str) -> Response {
    json_response(StatusCode::OK, &MergedBody { sha, merged: true, message: "Pull Request successfully merged" })
}

fn sha_param(v: &str) -> Result<Oid> {
    let ok = v.len() == 40 && v.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
    match Oid::new(v) {
        Some(o) if ok => Ok(o),
        _ => Err(ApiError::validation("The sha parameter must be exactly 40 characters and contain only [0-9a-f].")),
    }
}

/// The decision when the base branch's review policy cannot be read: not
/// fulfilled (fail closed). Not a legacy state; the message says why.
fn unknown_policy_decision() -> ReviewDecision {
    ReviewDecision {
        fulfilled: false,
        code: reviews::DecisionCode::ReviewPolicyNotSatisfied,
        summary: None,
        message: Some(REVIEW_POLICY_UNKNOWN.into()),
    }
}

/// The merge refusal message when the review policy cannot be read.
pub const REVIEW_POLICY_UNKNOWN: &str =
    "The review policy of the base branch could not be determined, so required reviews count as missing.";

/// The review decision the write path's `pull_request` rule reads: the base
/// branch policy over the latest enforced reviews of writers, or
/// `decision_without_policy`.
pub(crate) async fn review_decision<B: PullsBackend>(b: &B, pull: &PullRequest) -> Result<ReviewDecision> {
    let all = b.pulls().reviews(pull.id).await.map_err(storage)?;
    let base_repo = repo_of(&pull.base, pull);
    let latest = reviews::latest_enforced_reviews(&all, |u| {
        allowed(b, &Principal::actor(u.0), Action::WriteRef, base_repo)
    });
    let policy = match b.review_policy(base_repo, pull.base.ref_short()) {
        ReviewPolicyLookup::Required(p) => p,
        ReviewPolicyLookup::NotRequired => return Ok(reviews::decision_without_policy(&latest)),
        ReviewPolicyLookup::Unknown => return Ok(unknown_policy_decision()),
    };
    // Approval staleness: compare trees of the review heads, the pull
    // request head and the merge base.
    let c = b.compare();
    let best = c.merge_base(base_repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?;
    let mut oids: Vec<Oid> = latest.iter().map(|r| r.head_sha.clone()).collect();
    oids.extend(latest.iter().filter_map(|r| r.merge_base_sha.clone()));
    oids.push(pull.head.sha.clone());
    oids.extend(best.clone());
    let summaries = c.commit_summaries(base_repo, &oids).await.map_err(internal)?;
    let trees: HashMap<Oid, Oid> = summaries.into_iter().map(|s| (s.oid, s.tree)).collect();
    let lookup = |o: &Oid| trees.get(o).cloned();
    let statuses = reviews::review_statuses(&latest, true, &pull.head.sha, best.as_ref(), &lookup);
    let current: Vec<&reviews::Review> = latest
        .iter()
        .copied()
        .filter(|r| statuses.iter().any(|(id, s)| *id == r.id && *s == ReviewStatus::Current))
        .collect();
    let no_teams = |_: gitvault_issues::ids::TeamId, _: UserId| false;
    Ok(reviews::evaluate_review_policy(
        &policy,
        &reviews::PolicyInputs {
            reviews: &current,
            statuses: &statuses,
            pull_author: Some(pull.author),
            code_owners_by_rule: None,
            team_has_member: &no_teams,
            threads_resolved: true,
            last_pusher: None,
        },
    ))
}

fn merge_failure(cfg: &gitvault_api::ApiConfig, e: PullError) -> Response {
    // pulls.rb:712-742
    let mut err = match e {
        PullError::Merge(f) => {
            let status = if f.code == MergeFailCode::HeadMismatch { 409 } else { 405 };
            let mut err = ApiError::new(status, f.message);
            if f.code == MergeFailCode::ProtectedBranch {
                err.documentation_path = Some(PROTECTED_BRANCH_DOC);
            }
            err
        }
        PullError::Service(ServiceError::Rejected(Rejection::HookFailed { output })) => {
            let mut err = ApiError::new(422, format!("Could not merge because a Git pre-receive hook failed.\n\n{output}"));
            err.documentation_path = Some(PROTECTED_BRANCH_DOC);
            err
        }
        PullError::Service(ServiceError::Rejected(Rejection::RulesetViolation { message })) => ApiError::new(405, message),
        PullError::Service(ServiceError::Rejected(Rejection::WorkflowUpdate { path, kind })) => {
            ApiError::new(403, kind.workflow_prohibited_message(&path))
        }
        PullError::Service(ServiceError::Unauthorized | ServiceError::NotFound) => ApiError::not_found(),
        other => pull_error(other),
    };
    if err.documentation_path.is_none() && err.status.as_u16() == 405 {
        err.documentation_path = Some("/rest/pulls/pulls#merge-a-pull-request");
    }
    err.render(cfg)
}

/// pulls/merge (pulls.rb:652). The base branch moves through
/// `gitvault_pulls::service::merge`, which uses `UpdateRefService`.
/// Failures are 405, a head mismatch 409, a workflow-policy refusal 403
/// (pulls.rb:713-716); the body is `deliver_error`'s message,
/// documentation_url and status (the `sha`/`merged` keys of the failure
/// hash are not part of `deliver_error_data`).
pub async fn merge<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, mut pull) = find_pull(&*b, &p, &id, &number, Need::Write).await?;
        ensure_repo_writable(&repo)?;
        if let Some(m) = &pull.merged {
            return Ok(merged_ok(m.merge_commit_sha.as_str()));
        }
        let data = parse_object(&body)?;
        let method = match opt_string(&data, "merge_method")? {
            None => MergeMethod::Merge,
            Some(m) => MergeMethod::parse(&m).ok_or_else(|| {
                invalid_request(&format!("{m:?} is not a member of [\"merge\", \"squash\", \"rebase\"]."))
            })?,
        };
        let expected_head = match opt_string(&data, "sha")? {
            Some(s) => Some(sha_param(&s)?),
            None if data.contains_key("sha") => Some(sha_param("")?),
            None => None,
        };
        let title = opt_string(&data, "commit_title")?;
        let message = opt_string(&data, "commit_message")?;
        ensure_mergeable(&*b, &mut pull).await?;

        let actor = p.actor_id().unwrap_or(0);
        let base_repo = repo_of(&pull.base, &pull);
        let settings = b.merge_settings(base_repo);
        let statuses = merge_method_statuses(&settings, None);
        let c = b.compare();
        let oids = c.rev_list(base_repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?;
        let summaries = c.commit_summaries(base_repo, &oids).await.map_err(internal)?;
        let commits: Vec<CommitInfo> = summaries
            .iter()
            .map(|s| {
                let mut ci = CommitInfo::new(s.message.clone());
                ci.is_merge = s.parents.len() > 1;
                ci.authors = vec![(s.author.name.clone(), s.author.email.clone())];
                ci
            })
            .collect();
        let people = b.people();
        let actor_person = people.get(actor);
        let author_person = people.get(pull.author.0);
        let author_emails: Vec<String> =
            author_person.iter().map(|a| a.email.to_ascii_lowercase()).collect();
        let head_owner = pull.head.owner_login.clone().unwrap_or_default();
        let head_ref = pull.head.ref_short().to_owned();
        let ctx = MessageContext {
            settings: &settings,
            number: pull.number.0,
            title: &pull.title,
            body: pull.body.as_deref(),
            head_owner_login: &head_owner,
            head_ref: &head_ref,
            commits: &commits,
            author_emails: &author_emails,
            corrupt: false,
        };
        let ident = |p: &Option<crate::Person>| match p {
            Some(p) => now_sig(&*b, &p.name, &p.email),
            None => now_sig(&*b, "", ""),
        };
        let author = if method == MergeMethod::Squash { ident(&author_person) } else { ident(&actor_person) };
        let committer = if method == MergeMethod::Rebase {
            ident(&actor_person)
        } else {
            let (n, e) = b.web_committer();
            now_sig(&*b, &n, &e)
        };
        let review = review_decision(&*b, &pull).await?;
        let svc = service(&*b);
        let result = pulls_service::merge(
            &svc,
            b.pulls(),
            b.issues(),
            b.merger(),
            &p,
            MergeRequest {
                pull: &pull,
                actor: UserId(actor),
                method,
                title,
                message,
                expected_head,
                statuses,
                messages: ctx,
                author,
                committer,
                review,
                threads_resolved: true,
            },
        )
        .await;
        match result {
            Ok(r) => {
                let now = b.clock().now_unix();
                let mut meta = b.pulls().meta(pull.id).await.map_err(storage)?;
                meta.merged_at = Some(now);
                meta.closed_at = Some(now);
                meta.updated_at = now;
                b.pulls().set_meta(pull.id, meta).await.map_err(storage)?;
                Ok(merged_ok(r.sha.as_str()))
            }
            Err(e) => Ok(merge_failure(&cfg, e)),
        }
    })
    .await
}

// ------------------------------------------------------------- update-branch

#[derive(Serialize)]
struct Accepted {
    message: &'static str,
    url: String,
}

/// pulls/update-branch (pulls.rb:910): merges the base into the head (or
/// rebases the head with `update_method: "rebase"`) and moves the head
/// branch through `UpdateRefService`. Answers 202.
pub async fn update_branch<B: PullsBackend>(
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
        ensure_repo_writable(&repo)?;
        let data = parse_object(&body)?;
        let expected = opt_string(&data, "expected_head_sha")?;
        let rebase = opt_string(&data, "update_method")?.as_deref() == Some("rebase");
        let head_repo = repo_of(&pull.head, &pull);
        let base_repo = repo_of(&pull.base, &pull);
        // pulls.rb:940-947
        if !allowed(&*b, &p, Action::WriteRef, head_repo) {
            return Err(ApiError::new(403, "user doesn't have permission to update head repository"));
        }
        let mismatch = || ApiError::validation("expected head sha didn\u{2019}t match current head ref.");
        if expected.as_deref().is_some_and(|e| e != pull.head.sha.as_str()) {
            return Err(mismatch());
        }
        let Some(head_tip) = tip(&*b, head_repo, pull.head.ref_short()).await? else {
            return Err(ApiError::validation("Head ref does not exist."));
        };
        let behind = b.compare().ahead_behind(base_repo, &pull.base.sha, &head_tip).await.map_err(internal)?.1;
        if behind == 0 {
            return Err(ApiError::validation("There are no new commits on the base branch."));
        }
        let actor = p.actor_id().and_then(|a| b.people().get(a));
        let sig = match &actor {
            Some(a) => now_sig(&*b, &a.name, &a.email),
            None => now_sig(&*b, "", ""),
        };
        let spec = if rebase {
            MergeSpec {
                repo: head_repo,
                method: MergeMethod::Rebase,
                base: pull.base.sha.clone(),
                head: head_tip.clone(),
                message: String::new(),
                author: sig.clone(),
                committer: sig,
            }
        } else {
            MergeSpec {
                repo: head_repo,
                method: MergeMethod::Merge,
                base: head_tip.clone(),
                head: pull.base.sha.clone(),
                message: format!("Merge branch '{}' into {}", pull.base.ref_short(), pull.head.ref_short()),
                author: sig.clone(),
                committer: sig,
            }
        };
        let new = match b.merger().create(&spec).await.map_err(internal)? {
            MergeOutcome::Created(o) => o,
            MergeOutcome::Conflict { .. } if rebase => {
                return Err(ApiError::validation("Rebase conflict between head and base."))
            }
            MergeOutcome::Conflict { .. } => return Err(ApiError::validation("Merge conflict between head and base.")),
        };
        let name = RefName::new(&pull.head.qualified_ref()).map_err(|_| ApiError::validation("Head ref does not exist."))?;
        let cmd = UpdateRef::new(head_repo, name, head_tip, new)
            .map_err(|_| ApiError::validation("Update is not a fast forward."))?;
        match service(&*b).update_ref(&p, cmd).await {
            Ok(_) => {}
            Err(ServiceError::Rejected(Rejection::ProtectedBranch { message }))
            | Err(ServiceError::Rejected(Rejection::RulesetViolation { message })) => {
                return Err(ApiError::validation(message))
            }
            Err(ServiceError::Rejected(Rejection::HookFailed { output })) => {
                return Err(ApiError::validation(format!(
                    "Could not update because a Git pre-receive hook failed.\n\n{output}"
                )))
            }
            Err(ServiceError::Rejected(Rejection::WorkflowUpdate { path, kind })) => {
                return Err(ApiError::new(403, kind.workflow_prohibited_message(&path)))
            }
            Err(ServiceError::Git(GitError::RefMoved { .. })) => return Err(mismatch()),
            Err(ServiceError::Unauthorized) => {
                return Err(ApiError::new(403, "user doesn't have permission to update head repository"))
            }
            Err(e) => return Err(ApiError::from_service(&e)),
        }
        let url = format!(
            "{}/repos/{}/pulls/{}",
            cfg.api_base,
            legacy_encode(&format!("{}/{}", repo.owner_login, repo.name)),
            pull.number.0
        );
        let mut res = json_response(StatusCode::ACCEPTED, &Accepted { message: "Updating pull request branch.", url: url.clone() });
        if let Ok(v) = HeaderValue::from_str(&url) {
            res.headers_mut().insert(header::LOCATION, v);
        }
        Ok(res)
    })
    .await
}

// ------------------------------------------------------------- commits, files

fn actor_body(s: &gitvault_git::compare::Signature) -> ActorBody {
    ActorBody { name: s.name.clone(), email: s.email.clone(), date: serial::time(s.time.max(0) as u64) }
}

pub(crate) fn commit_json(api_repo: &str, html_repo: &str, repo: RepoId, c: &CommitSummary) -> gitvault_api::shared::commit::CommitBody {
    commit_body(
        api_repo,
        html_repo,
        CommitParts {
            node_id: object_node_id("C", repo, c.oid.as_str()),
            sha: c.oid.as_str(),
            tree: c.tree.as_str(),
            parents: c.parents.iter().map(|p| p.as_str()),
            author: actor_body(&c.author),
            committer: actor_body(&c.committer),
            message: c.message.clone(),
            verification: Verification {
                verified: false,
                reason: if c.signed { "unknown_key" } else { "unsigned" },
                signature: None,
                payload: None,
                verified_at: None,
            },
        },
    )
}

/// pulls/list-commits (pulls.rb:997): `commits_array` of the changed
/// commits, oldest first, sliced by `page`/`per_page`. Legacy sets no
/// collection size here, so there is no Link header.
pub async fn commits<B: PullsBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = authenticate(&*b, &auth, &headers)?;
        let (repo, pull) = find_pull(&*b, &p, &id, &number, Need::Read).await?;
        let base_repo = repo_of(&pull.base, &pull);
        let c = b.compare();
        let oids = c.rev_list(base_repo, &pull.base.sha, &pull.head.sha).await.map_err(internal)?;
        let pg = pager(&q);
        let page: Vec<Oid> = oids.into_iter().skip(pg.offset() as usize).take(pg.per_page as usize).collect();
        let summaries = c.commit_summaries(base_repo, &page).await.map_err(internal)?;
        let path = serial::repo_path(&repo);
        let api_repo = format!("{}/repos/{path}", cfg.api_base);
        let html_repo = format!("{}/{path}", b.web_base());
        let mut body: Vec<_> = summaries.iter().map(|s| commit_json(&api_repo, &html_repo, repo.id, s)).collect();
        for c in &mut body {
            gitvault_api::shared::commit::link_users(&*b, c);
        }
        Ok(json_response(StatusCode::OK, &body))
    })
    .await
}

/// `condensed_diff_entry_hash` (repositories_dependency.rb:784).
#[derive(Serialize)]
struct FileBody {
    sha: Option<String>,
    filename: String,
    status: &'static str,
    additions: u64,
    deletions: u64,
    changes: u64,
    blob_url: String,
    raw_url: String,
    contents_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    patch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_filename: Option<String>,
}

/// pulls/list-files (pulls.rb:1017), paginated with the collection capped
/// at 3000 files.
pub async fn files<B: PullsBackend>(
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
        let s = stats(&*b, &pull).await?;
        let mut pg = pager(&q);
        pg.collection_size = Some(s.files.len().min(MAX_FILES) as u64);
        let path = serial::repo_path(&repo);
        let api_repo = format!("{}/repos/{path}", cfg.api_base);
        let html_repo = format!("{}/{path}", b.web_base());
        let head = pull.head.sha.as_str();
        let base = pull.base.sha.as_str();
        let body: Vec<FileBody> = s
            .files
            .iter()
            .skip(pg.offset() as usize)
            .take(pg.per_page as usize)
            .map(|f| {
                let at = if f.status == FileStatus::Removed { base } else { head };
                let fp = legacy_encode(&f.path);
                FileBody {
                    sha: f.blob.as_ref().map(|o| o.as_str().to_owned()),
                    filename: f.path.clone(),
                    status: f.status.label(),
                    additions: f.additions,
                    deletions: f.deletions,
                    changes: f.additions + f.deletions,
                    blob_url: format!("{html_repo}/blob/{at}/{fp}"),
                    raw_url: format!("{html_repo}/raw/{at}/{fp}"),
                    contents_url: format!("{api_repo}/contents/{fp}?ref={at}"),
                    patch: f.patch.clone().filter(|p| !p.is_empty()),
                    previous_filename: f.old_path.clone(),
                }
            })
            .collect();
        let mut res = json_response(StatusCode::OK, &body);
        add_links(&mut res, format!("{}/repositories/{id}/pulls/{number}/files", cfg.api_base), raw.as_deref(), &pg);
        Ok(res)
    })
    .await
}
