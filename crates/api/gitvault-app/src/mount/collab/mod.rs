//! Issues, pull requests, discussions and what hangs off them: issues,
//! pulls, discussions, timeline, review-comments, commit-comments, notify,
//! activity, search, projects. One submodule per crate implements its
//! backend for [`Full`] (lookup ports too, so they can render users with
//! `people::simple_user_json`); [`access`] is the credential layer every
//! repository route of the group passes first.
//!
//! Shared state: one issue store ([`Stores::issues`]) holds the
//! per-repository number sequence that issues, pull requests (through
//! `pulls::IssueBacked`) and discussions (through `IssueSequence`) take
//! their numbers from, as legacy does; pull requests' backing issues live
//! in it too. The pull request store is shared by pulls and review
//! comments; issue comments, events and reactions read the issue store.
//!
//! Writes and the outbox: every issue, pull request, comment, reaction and
//! repository write of the application records its outbox event in the
//! call that writes the row ([`issue_writes::OutboxIssues`] is the issue
//! endpoints' store, [`pulls::Pulls`] / [`pulls::IssueBacked`] the pull
//! requests', [`timeline`] wraps comments and reactions, and
//! [`repos::OutboxRepos`] is the repository endpoints' store). The relay
//! runs in process after each request ([`outbox`]) and feeds the search
//! index (`search`). Writing to [`Stores::issues`] directly records no
//! event: use it for reads.
//!
//! Routing: core's `Action` set has no issue, pull request or discussion
//! permission, so several crates read a credential through `ReadRefs` /
//! `WriteRef` (contents) where legacy reads `issues`, `pull_requests` or
//! `discussions`, and some do not check classic scopes. The routes under
//! [`REPO_SEGMENTS`] and the notification routes are therefore dispatched
//! ([`dispatch`]): the credential is checked against the legacy permission
//! first, then the request goes to the crates' routers. That needs the
//! state, which `routes()` does not receive, so the crates' routers are
//! nested behind catch-all routes for their path segments rather than
//! wrapped in a route layer.
//!
//! Not mounted: `gitvault_api_commit_comments`' own
//! `/repositories/{id}/commits/{*commit_ref}` catch-all (the commits splat
//! dispatcher owns that pattern and calls [`commit_comments_list`] and
//! [`commit_comments_create`]).

pub mod access;
mod activity;
pub mod association;
mod commit_comments;
mod discussions;
mod issues;
pub mod issue_writes;
mod notify;
pub mod outbox;
mod projects;
pub mod pulls;
pub mod recorder;
pub mod repos;
mod review_comments;
mod search;
pub mod timeline;

use std::future::Future;
use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{header, Extensions, HeaderMap, Method};
use axum::response::Response;
use axum::routing::any;
use axum::Router;
use tower::ServiceExt;

use gitvault_api::app::RepoAbilities;
use gitvault_api::auth::AuthOutcome;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_activity::memory::MemEventStore;
use gitvault_api_commit_comments::CommitCommentSettings;
use gitvault_discussions::{DiscussionService, IssueSequence, MemDiscussionStore};
use gitvault_api_discussions::DiscussionsConfig;
use crate::stores::{AnyComments, AnyEvents, AnyIssues, AnyReactions};
use gitvault_projects::MemProjects;
use gitvault_api_projects::ProjectsConfig;
use gitvault_search::MemorySearchBackend;
use gitvault_authz::RepoRole;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Repository;
use gitvault_repos::store::RepoStore;

use crate::state::{Core, Full};
use access::Perm;


pub struct Stores {
    /// Issues, and the per-repository number sequence issues, pull requests
    /// and discussions share. Reads; writes go through `issue_writes`.
    pub issues: Arc<AnyIssues>,
    /// The issue store as the issue endpoints write it (outbox events).
    pub issue_writes: issue_writes::OutboxIssues,
    /// The outbox of every write of the application, relayed in process.
    pub outbox: Arc<outbox::Outbox>,
    /// The repository store as the repository endpoints write it.
    pub repo_writes: repos::OutboxRepos,
    /// The issue store as pull requests' number source and backing rows.
    pub issue_backing: pulls::IssueBacked,
    /// Pull requests and reviews (shared with review comments).
    pub pulls: pulls::Pulls,
    pub merger: pulls::Merger,
    pub accounts: pulls::Accounts,
    /// Discussions, numbered from the issue store's sequence.
    pub discussions: DiscussionService<MemDiscussionStore, IssueSequence<AnyIssues>>,
    pub discussions_config: DiscussionsConfig,
    /// Issue comments, reactions and events.
    pub timeline: timeline::Stores,
    /// Pull request review comments (pull requests are `pulls`).
    pub review_comments: crate::stores::AnyReviewComments,
    pub commit_comments: crate::stores::AnyCommitComments,
    pub commit_comment_settings: CommitCommentSettings,
    /// Notification entries and subscriptions.
    pub notify: notify::Stores,
    /// Activity events.
    pub events: MemEventStore,
    /// Issue events and cross references recorded with each write.
    pub recorder: recorder::Recorder,
    /// The search index.
    pub search: MemorySearchBackend,
    pub projects: MemProjects,
    pub projects_config: ProjectsConfig,
}

impl Stores {
    pub fn new(core: &Arc<Core>, people: &crate::mount::people::Stores) -> Self {
        Self::with_mysql(core, people, None)
    }

    /// The stores, with issues and the timeline on MySQL when a pool is
    /// given.
    ///
    /// # Parameters:
    /// - `core`: the core state.
    /// - `people`: the accounts stores (pull request identities).
    /// - `mysql`: the MySQL pool, or `None` for every store in memory.
    ///
    /// # Note
    /// The other stores stay in memory (`crate::persistence::Domain::ALL`).
    ///
    /// # Returns
    /// The stores.
    pub fn with_mysql(
        core: &Arc<Core>,
        people: &crate::mount::people::Stores,
        mysql: Option<&crate::persistence::MysqlCollab>,
    ) -> Self {
        let issues = Arc::new(match mysql {
            Some(m) => AnyIssues::Mysql(gitvault_store_mysql::issues::MysqlIssueStore::new(m.pool.clone())),
            None => AnyIssues::default(),
        });
        let outbox = Arc::new(outbox::Outbox::default());
        let merger = pulls::Merger::default();
        merger.set_locator(core.git.locator().clone());
        let (comments, reactions, events) = match mysql {
            Some(m) => {
                let t = Arc::new(gitvault_store_mysql::issues::MysqlTimelineStore::new(m.pool.clone()));
                (AnyComments::Mysql(t.clone()), AnyReactions::Mysql(t.clone()), AnyEvents::Mysql(t))
            }
            None => (
                AnyComments::Memory(Default::default()),
                AnyReactions::Memory(Default::default()),
                AnyEvents::Memory(Default::default()),
            ),
        };
        let recorder = recorder::Recorder {
            core: core.clone(),
            issues: issues.clone(),
            outbox: outbox.clone(),
            events: Arc::new(events),
            xrefs: Arc::default(),
        };
        Stores {
            issue_writes: issue_writes::OutboxIssues::new(issues.clone(), outbox.clone(), recorder.clone()),
            repo_writes: repos::OutboxRepos { inner: core.repos.clone(), outbox: outbox.clone() },
            issue_backing: pulls::IssueBacked { issues: issues.clone(), outbox: outbox.clone(), recorder: recorder.clone() },
            pulls: {
                let mut p = pulls::Pulls::new(issues.clone(), outbox.clone(), recorder.clone());
                if let Some(m) = mysql {
                    p.inner = crate::stores::AnyPulls::Mysql(gitvault_store_mysql::pulls::MysqlPullStore::new(m.pool.clone()));
                }
                p
            },
            merger,
            accounts: pulls::Accounts(crate::identity::Identities::new(
                core.clone(),
                people.accounts.users.store.clone(),
                people.accounts.details.clone(),
            )),
            discussions: DiscussionService::new(MemDiscussionStore::new(), IssueSequence(issues.clone())),
            discussions_config: discussions::config(core),
            timeline: timeline::Stores::new(&issues, &outbox, &recorder, comments, reactions),
            review_comments: match mysql {
                Some(m) => crate::stores::AnyReviewComments::Mysql(
                    gitvault_store_mysql::review_comments::MysqlCommentStore::new(m.pool.clone()),
                ),
                None => review_comments::store(),
            },
            commit_comments: match mysql {
                Some(m) => crate::stores::AnyCommitComments::Mysql(
                    gitvault_store_mysql::commit_comments::MysqlCommitCommentStore::new(m.pool.clone()),
                ),
                None => crate::stores::AnyCommitComments::Memory(Default::default()),
            },
            commit_comment_settings: commit_comments::settings(core),
            notify: match mysql {
                Some(m) => notify::Stores::mysql(&m.pool),
                None => notify::Stores::default(),
            },
            events: MemEventStore::default(),
            search: MemorySearchBackend::new(),
            projects: MemProjects::new(),
            projects_config: projects::config(core),
            recorder,
            issues,
            outbox,
        }
    }
}

/// The first path segment after `/repositories/{id}/` of every route this
/// group serves there, with the permission its credential layer checks.
const REPO_SEGMENTS: &[(&str, Perm)] = &[
    ("issues", Perm::Issues),
    ("labels", Perm::Issues),
    ("milestones", Perm::Issues),
    ("assignees", Perm::Issues),
    ("pulls", Perm::PullRequests),
    ("discussions", Perm::Discussions),
    ("comments", Perm::Contents),
];

/// The notification routes (`gitvault_api_notify::routes`), dispatched
/// for the roles' classic scopes.
const NOTIFY_PATHS: &[&str] = &[
    "/notifications",
    "/notifications/threads",
    "/notifications/threads/{thread_id}",
    "/notifications/threads/{thread_id}/subscription",
    "/repositories/{id}/notifications",
    "/repositories/{id}/subscription",
    "/repositories/{id}/subscribers",
];

/// The routes. Those that need a credential check go through
/// [`dispatch`] (which needs the state, which `routes()` does not get) and
/// then into [`inner_router`]: every repository route under
/// [`REPO_SEGMENTS`], and the notification routes. Activity, search and
/// projects authorize on their own and are merged as they are.
pub fn routes() -> Router<Arc<Full>> {
    // Built here so a route conflict among the crates panics when the
    // application is built, not on the first request.
    let _ = inner_router();
    let mut r = Router::new();
    for (seg, _) in REPO_SEGMENTS {
        r = r
            .route(&format!("/repositories/{{id}}/{seg}"), any(dispatch))
            .route(&format!("/repositories/{{id}}/{seg}/{{*rest}}"), any(dispatch));
    }
    for path in NOTIFY_PATHS {
        r = r.route(path, any(dispatch));
    }
    r.merge(gitvault_api_activity::routes::<Full>())
        .merge(gitvault_api_search::routes::<Full>())
        .merge(gitvault_api_projects::routes::<Full>())
}

/// The dispatched routes, without state. Built once.
fn inner_router() -> Router<Arc<Full>> {
    static ROUTER: OnceLock<Router<Arc<Full>>> = OnceLock::new();
    ROUTER
        .get_or_init(|| {
            Router::new()
                .merge(gitvault_api_issues::routes::<Full>())
                .merge(gitvault_api_pulls::routes::<Full>())
                .merge(gitvault_api_discussions::routes::<Full>())
                .merge(gitvault_api_timeline::routes::<Full>())
                .merge(gitvault_api_review_comments::routes::<Full>())
                .merge(gitvault_api_commit_comments::common::<Full>())
                .merge(gitvault_api_notify::routes::<Full>())
                .fallback(|State(full): State<Arc<Full>>| async move { ApiError::not_found().render(full.api_config()) })
        })
        .clone()
}

/// The credential layer for the path ([`access`]), then the inner router.
async fn dispatch(State(full): State<Arc<Full>>, req: Request) -> Response {
    let path = req.uri().path();
    let perm = path
        .strip_prefix("/repositories/")
        .and_then(|rest| rest.split('/').nth(1))
        .and_then(|seg| REPO_SEGMENTS.iter().find(|(s, _)| *s == seg))
        .map(|(_, p)| *p);
    if let (Some(perm), Some(repo)) = (perm, access::path_repo(path)) {
        let outcome = req.extensions().get::<AuthOutcome>();
        let has_header = req.headers().contains_key(header::AUTHORIZATION);
        if let Err(res) = access::credential_check(&full, outcome, has_header, repo, perm, access::is_write(req.method())) {
            return res;
        }
    }
    if notify::scoped(path) && !access::classic_scopes_allow(req.extensions().get::<AuthOutcome>(), notify::SCOPES) {
        return ApiError::not_found().render(full.api_config());
    }
    // The outer route's path parameters live in the extensions and the
    // inner router would append its own to them: start from fresh
    // extensions with the authentication outcome (the only one the crates
    // read, through `Authed`).
    let (mut parts, body) = req.into_parts();
    let outcome = parts.extensions.remove::<AuthOutcome>();
    parts.extensions = Extensions::new();
    if let Some(o) = outcome {
        parts.extensions.insert(o);
    }
    let req = Request::from_parts(parts, body);
    match inner_router().with_state(full).oneshot(req).await {
        Ok(res) => res,
        Err(never) => match never {},
    }
}

/// Paths whose handlers authenticate on their own (the auth middleware
/// lets them through).
pub fn skip_auth(_path: &str) -> bool {
    false
}

/// Mutating-verb paths that change no state (allowed when ephemeral writes
/// are off).
pub fn write_exempt(_method: &Method, _path: &str) -> bool {
    false
}

/// The credential layer for a commit comment route reached from the
/// commits splat.
fn commit_comment_check(full: &Full, authed: &Authed, headers: &HeaderMap, id: &str, write: bool) -> Result<(), Response> {
    let Some(repo) = id.parse::<u64>().ok().and_then(RepoId::new) else { return Ok(()) };
    let has_header = headers.contains_key(header::AUTHORIZATION);
    access::credential_check(full, authed.0.as_ref(), has_header, repo, Perm::Contents, write)
}

/// `GET /repositories/{id}/commits/{rev}/comments`; `rev` is the splat
/// without the `/comments` suffix.
pub async fn commit_comments_list(
    full: Arc<Full>,
    authed: Authed,
    headers: HeaderMap,
    id: String,
    rev: String,
    raw_query: Option<String>,
) -> Response {
    if let Err(res) = commit_comment_check(&full, &authed, &headers, &id, false) {
        return res;
    }
    gitvault_api_commit_comments::list_for_commit(full, authed, headers, id, rev, raw_query).await
}

/// `POST /repositories/{id}/commits/{*rest}`; `rest` is the whole splat.
/// Only `<ref>/comments` is a route (`repository_commit_comments.rb:96`).
pub async fn commit_comments_create(
    full: Arc<Full>,
    authed: Authed,
    headers: HeaderMap,
    id: String,
    rest: String,
    body: Bytes,
) -> Response {
    let Some(rev) = rest.strip_suffix("/comments").filter(|r| !r.is_empty()).map(str::to_owned) else {
        return ApiError::not_found().render(full.api_config());
    };
    if let Err(res) = commit_comment_check(&full, &authed, &headers, &id, true) {
        return res;
    }
    gitvault_api_commit_comments::create_for_commit(full, authed, headers, id, rev, body).await
}

// ------------------------------------------------------------- helpers

/// A store call from the synchronous backend hooks
/// (`gitvault_api::stores::wait_now`): in-memory stores answer at once,
/// MySQL stores are waited for. `None` when it cannot be waited for.
fn now_or_never<F: Future>(f: F) -> Option<F::Output> {
    gitvault_api::stores::wait_now(f)
}

/// The repository row, `None` when unknown or unreadable.
fn repo_row(full: &Full, repo: RepoId) -> Option<Repository> {
    now_or_never(full.core.repos.get(repo)).and_then(Result::ok).flatten()
}

/// The user's own role on the repository (`effective_permission`), before
/// any credential narrowing.
fn user_role(full: &Full, user: u64, repo: RepoId) -> Option<RepoRole> {
    let store = RepoAbilities { repos: full.core.repos.clone(), abilities: full.core.abilities.clone() };
    gitvault_authz::effective_permission(&store, user, repo).ok().and_then(|e| e.role)
}

/// `user.spammy?` (the users domain's flag).
fn is_spammy(full: &Full, user: u64) -> bool {
    full.people.accounts.users.store.user_now(user).is_some_and(|u| u.spammy)
}
