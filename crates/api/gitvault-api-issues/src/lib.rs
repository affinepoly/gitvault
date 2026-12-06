//! Issue, label, milestone, assignee and sub-issue REST endpoints over
//! `gitvault-issues`.
//!
//! Legacy sources: `app/api/issues.rb`, `labels.rb`, `milestones.rb`,
//! `issue_assignees.rb`, `sub_issues.rb` and the serializers in
//! `app/api/serializer/issues_dependency.rb`. Each handler cites its route.
//!
//! [`IssuesBackend`] extends `gitvault_api::Backend` with the issue store and
//! the few facts this crate cannot know (users, repository bodies). Mount with
//! `.merge(gitvault_api_issues::routes::<B>().with_state(backend))`.
//! [`WithIssues`] wraps any `Backend` with an issue store and [`MemUsers`].

mod access;
mod assignees;
mod body;
mod error;
mod issues;
mod labels;
mod milestones;
mod sub_issues;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::routing::{get, put};
use axum::Router;
use serde_json::{json, Value};

use gitvault_api::shared::node_id::node_id;
use gitvault_api::shared::web_base_from_api;
use gitvault_api::{ApiConfig, Backend};
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::UserId;
use gitvault_issues::{Issue, IssueStore, ASSIGNEE_LIMIT};

/// What the issue endpoints need beyond the shared `Backend`.
pub trait IssuesBackend: Backend {
    type Issues: IssueStore + 'static;

    fn issues(&self) -> &Self::Issues;

    /// `GitVault.url`, the base of `html_url`.
    fn web_base(&self) -> String {
        web_base_from_api(&self.config().api_base)
    }

    /// The caller's role on the repository, narrowed by its credential.
    ///
    /// The default reads the three levels `Authorizer` exposes (admin, write,
    /// read), so triage and maintain roles collapse to read and write. A
    /// backend with role resolution (gitvault-authz `effective_permission`
    /// intersected with the credential grant) should override this.
    fn repo_role(&self, p: &Principal, repo: RepoId) -> Option<RepoRole> {
        let allow = |a| self.authz().decide(p, a, repo) == Decision::Allow;
        if allow(Action::AdminRepo) {
            Some(RepoRole::Admin)
        } else if allow(Action::WriteRef) {
            Some(RepoRole::Write)
        } else if allow(Action::ReadRefs) {
            Some(RepoRole::Read)
        } else {
            None
        }
    }

    /// `issue.author_association_symbol(current_user)` (issues_dependency.rb:991,
    /// `CommentAuthorAssociation`). The default only knows roles: COLLABORATOR
    /// for an author with write access, otherwise NONE. A backend that knows
    /// owners, organization members and contributions should override it.
    fn author_association(&self, repo: &RepoInfo, issue: &Issue, _viewer: &Principal) -> &'static str {
        match self.repo_role(&Principal::actor(issue.author.0), repo.id) {
            Some(r) if r >= RepoRole::Write => "COLLABORATOR",
            _ => "NONE",
        }
    }

    /// `pull_request.merged_at` (unix seconds) for a pull request's backing
    /// issue (`pull_request.merged_at` in `issue_hash`); `None` when unmerged
    /// or unknown.
    fn merged_at(&self, _issue: &Issue) -> Option<i64> {
        None
    }

    /// `simple_user_hash(user)` (`app/api/serializer/user_dependency.rb:17`);
    /// `null` for an unknown user.
    fn user_json(&self, _user: UserId) -> Value {
        Value::Null
    }

    /// Case-insensitive login lookup (`lookup_assignees_by_login`).
    fn user_by_login(&self, _login: &str) -> Option<UserId> {
        None
    }

    /// `repository.available_assignees` (users with push access), in display order.
    fn assignable_users(&self, _repo: RepoId) -> Vec<UserId> {
        Vec::new()
    }

    /// `repository_hash` for `repositories: true` bodies (sub-issue endpoints).
    fn repository_json(&self, _repo: &RepoInfo) -> Value {
        Value::Null
    }

    /// `repository.plan_limit(:issue_pr_assignees)` (assignment_dependency.rb:123).
    fn assignee_limit(&self, _repo: RepoId) -> usize {
        ASSIGNEE_LIMIT
    }
}

/// `issue_hash(issue)` as `issue_search_result_hash` renders a search hit
/// (`app/api/serializer/search_dependency.rb`): the body the issue
/// endpoints render (default media type, no `repository`, no
/// `closed_by`), as JSON text in legacy field order. `None` when the
/// issue's repository is unknown or a store fails. Visibility is the
/// caller's to check.
pub async fn issue_search_json<B: IssuesBackend>(b: &B, principal: &Principal, issue: &gitvault_issues::Issue) -> Option<String> {
    use gitvault_core::ports::RepoDirectory as _;
    let repo = b.directory().get(issue.repo).await?;
    let renderer = body::Renderer::load(b, &repo, principal).await.ok()?;
    let rendered = renderer.issue(b, &repo, issue, body::IssueOpts::default()).await.ok()?;
    serde_json::to_string(&rendered).ok()
}

/// Issue bodies for other crates (`issue_hash`).
pub struct IssueJson;

impl IssueJson {
    /// `issue_hash(issue, repositories: true)`: the body the issue
    /// endpoints render, with its `repository`, as cross references show
    /// their source (issues_dependency.rb:204).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `principal`: who reads it.
    /// - `issue`: the issue.
    ///
    /// # Note
    /// Visibility is the caller's to check.
    ///
    /// # Returns
    /// The body, or `None` when the issue's repository is unknown or a
    /// store fails.
    pub async fn with_repository<B: IssuesBackend>(
        b: &B,
        principal: &Principal,
        issue: &gitvault_issues::Issue,
    ) -> Option<serde_json::Value> {
        use gitvault_core::ports::RepoDirectory as _;
        let repo = b.directory().get(issue.repo).await?;
        let renderer = body::Renderer::load(b, &repo, principal).await.ok()?;
        let opts = body::IssueOpts { repositories: true, ..body::IssueOpts::default() };
        let rendered = renderer.issue(b, &repo, issue, opts).await.ok()?;
        serde_json::to_value(&rendered).ok()
    }
}

/// Every endpoint of this crate.
pub fn routes<B: IssuesBackend>() -> Router<Arc<B>> {
    let issue = "/repositories/{id}/issues/{number}";
    Router::new()
        .route("/repositories/{id}/issues", get(issues::list::<B>).post(issues::create::<B>))
        .route(issue, get(issues::get_one::<B>).patch(issues::update::<B>).post(issues::update::<B>))
        .route(&format!("{issue}/lock"), put(issues::lock::<B>).delete(issues::unlock::<B>))
        .route("/repositories/{id}/assignees", get(assignees::list::<B>))
        .route("/repositories/{id}/assignees/{username}", get(assignees::check::<B>))
        .route(&format!("{issue}/assignees"), axum::routing::post(assignees::add::<B>).delete(assignees::remove::<B>))
        .route(&format!("{issue}/assignees/{{username}}"), get(assignees::check_for_issue::<B>))
        .route("/repositories/{id}/labels", get(labels::list::<B>).post(labels::create::<B>))
        .route(
            "/repositories/{id}/labels/{*name}",
            get(labels::get_one::<B>).patch(labels::update::<B>).post(labels::update::<B>).delete(labels::delete::<B>),
        )
        .route(
            &format!("{issue}/labels"),
            get(labels::list_for_issue::<B>)
                .post(labels::add_to_issue::<B>)
                .put(labels::set_for_issue::<B>)
                .delete(labels::clear_issue::<B>),
        )
        .route(&format!("{issue}/labels/{{*name}}"), axum::routing::delete(labels::remove_from_issue::<B>))
        .route("/repositories/{id}/milestones/{number}/labels", get(labels::list_for_milestone::<B>))
        .route("/repositories/{id}/milestones", get(milestones::list::<B>).post(milestones::create::<B>))
        .route(
            "/repositories/{id}/milestones/{number}",
            get(milestones::get_one::<B>)
                .patch(milestones::update::<B>)
                .post(milestones::update::<B>)
                .delete(milestones::delete::<B>),
        )
        .route(&format!("{issue}/parent"), get(sub_issues::parent::<B>))
        .route(&format!("{issue}/sub_issues"), get(sub_issues::list::<B>).post(sub_issues::add::<B>))
        .route(&format!("{issue}/sub_issue"), axum::routing::delete(sub_issues::remove::<B>))
}

// ------------------------------------------------------------- in-memory

/// Users for tests and local runs: logins and per-repository assignability.
#[derive(Default)]
pub struct MemUsers {
    logins: Mutex<BTreeMap<u64, String>>,
    assignable: Mutex<HashSet<(RepoId, u64)>>,
}

impl MemUsers {
    pub fn insert(&self, id: u64, login: &str) {
        self.logins.lock().unwrap().insert(id, login.to_owned());
    }

    pub fn make_assignable(&self, repo: RepoId, id: u64) {
        self.assignable.lock().unwrap().insert((repo, id));
    }

    fn login(&self, id: u64) -> Option<String> {
        self.logins.lock().unwrap().get(&id).cloned()
    }
}

/// Any `Backend` plus an issue store and [`MemUsers`].
pub struct WithIssues<B, S> {
    pub base: B,
    pub issues: S,
    pub users: MemUsers,
}

impl<B, S> WithIssues<B, S> {
    pub fn new(base: B, issues: S) -> Self {
        Self { base, issues, users: MemUsers::default() }
    }
}

impl<B: Backend, S: Send + Sync + 'static> Backend for WithIssues<B, S> {
    type Refs = B::Refs;
    type Tx = B::Tx;
    type Reconcile = B::Reconcile;
    type Authz = B::Authz;
    type Authn = B::Authn;
    type Dir = B::Dir;
    type Protections = B::Protections;
    type Hooks = B::Hooks;
    type Rulesets = B::Rulesets;

    fn refs(&self) -> &Self::Refs {
        self.base.refs()
    }
    fn tx(&self) -> &Self::Tx {
        self.base.tx()
    }
    fn reconcile(&self) -> &Self::Reconcile {
        self.base.reconcile()
    }
    fn authz(&self) -> &Self::Authz {
        self.base.authz()
    }
    fn authn(&self) -> &Self::Authn {
        self.base.authn()
    }
    fn directory(&self) -> &Self::Dir {
        self.base.directory()
    }
    fn protections(&self) -> &Self::Protections {
        self.base.protections()
    }
    fn hooks(&self) -> &Self::Hooks {
        self.base.hooks()
    }
    fn rulesets(&self) -> &Self::Rulesets {
        self.base.rulesets()
    }
    fn config(&self) -> &ApiConfig {
        self.base.config()
    }
}

impl<B: Backend, S: IssueStore + 'static> IssuesBackend for WithIssues<B, S> {
    type Issues = S;

    fn issues(&self) -> &S {
        &self.issues
    }

    /// A trimmed `simple_user_hash`: identity and URL fields only.
    fn user_json(&self, user: UserId) -> Value {
        let Some(login) = self.users.login(user.0) else { return Value::Null };
        let api = &self.config().api_base;
        json!({
            "login": login,
            "id": user.0,
            "node_id": node_id("U", user.0),
            "url": format!("{api}/users/{login}"),
            "html_url": format!("{}/{login}", self.web_base()),
            "type": "User",
            "site_admin": false,
        })
    }

    fn user_by_login(&self, login: &str) -> Option<UserId> {
        let lower = login.to_lowercase();
        self.users.logins.lock().unwrap().iter().find(|(_, l)| l.to_lowercase() == lower).map(|(id, _)| UserId(*id))
    }

    fn assignable_users(&self, repo: RepoId) -> Vec<UserId> {
        let set = self.users.assignable.lock().unwrap();
        let logins = self.users.logins.lock().unwrap();
        let mut v: Vec<(String, u64)> =
            set.iter().filter(|(r, _)| *r == repo).map(|(_, u)| (logins.get(u).cloned().unwrap_or_default(), *u)).collect();
        v.sort();
        v.into_iter().map(|(_, u)| UserId(u)).collect()
    }
}
