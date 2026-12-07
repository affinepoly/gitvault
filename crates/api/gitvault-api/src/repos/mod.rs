//! Repository endpoints, ported from `app/api/repositories.rb`.
//!
//! Served under the internal paths: `/repositories/{id}`, `/user/repos`,
//! `/users/{user}/repos` and `/orgs/{org}/repos`. (The legacy routes are
//! `/user/:user_id/repos` and `/organizations/:organization_id/repos`; the edge
//! rewrites the public paths to those. This module uses the login-based paths
//! it was asked to serve.)
//!
//! This module has its own backend trait, [`ReposBackend`], so the shared
//! `Backend` in `lib.rs` is unchanged. Mount with [`routes`].

pub mod body;
mod handlers;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde::Serialize;
use serde_json::Value;

use gitvault_authz::{AbilityStore, CustomRole, OrgRole, RepoFacts, RepoRole, RoleRef, StoreError};
use gitvault_core::auth::{Action, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::RepoId;
use gitvault_repos::store::{AccountLookup, RepoStore};
use gitvault_repos::{FieldError, RepoSettings};

pub use crate::shared::node_id::node_id;

/// Deployment settings for repository bodies.
#[derive(Clone, Debug)]
pub struct ReposConfig {
    /// `https://api.gitvault.com`
    pub api_base: String,
    /// `https://docs.gitvault.com` (`GitVault.developer_help_url`).
    pub docs_base: String,
    /// `https://gitvault.com` (`GitVault.url`): `html_url`, clone URLs.
    pub web_base: String,
    /// Avatar host, such as `https://avatars.gitvault.com`.
    pub avatars_base: String,
    /// What `ssh_url` starts with, before `owner/name.git`: `git@host:` or
    /// `ssh://git@host:port/`. `None` renders `git@{web host}:`.
    pub ssh_base: Option<String>,
}

/// What the repository endpoints need. Separate from the shared `Backend`.
pub trait ReposBackend: Send + Sync + 'static {
    type Store: RepoStore;
    type Authn: Authenticator;
    /// The user's abilities intersected with the credential's grant
    /// (`gitvault_core::auth::CredentialAuthorizer`). Every repository
    /// action is decided here, so tokens narrow (fundamental 07, decision 5).
    type Authz: Authorizer;
    type Abilities: AbilityStore;
    type Accounts: AccountLookup;

    /// Open issues and pull requests (`open_issues_count`), when the
    /// deployment has an issue store.
    ///
    /// # Parameters:
    /// - `_repo`: the repository.
    ///
    /// # Returns
    /// The count; `None` (the default) leaves the body's 0.
    fn open_issues_count(&self, _repo: RepoId) -> impl Future<Output = Option<u64>> + Send + '_ {
        async { None }
    }

    fn repos(&self) -> &Self::Store;
    fn authn(&self) -> &Self::Authn;
    fn authz(&self) -> &Self::Authz;
    /// Grants, teams and org roles. Its `repo()` answer is ignored: repository
    /// facts come from the `RepoStore` row.
    fn abilities(&self) -> &Self::Abilities;
    fn accounts(&self) -> &Self::Accounts;
    fn repos_config(&self) -> &ReposConfig;
    /// Unix seconds.
    fn now(&self) -> i64;
    /// `repo.empty?`: no refs.
    fn repo_is_empty(&self, repo: RepoId) -> impl Future<Output = bool> + Send + '_;
    /// Creates the new repository's bare git directory through the git
    /// layer (legacy `setup_git_repository`). A failure makes creation fail:
    /// a repository row without a git directory is never left active.
    fn init_repository<'a>(
        &'a self,
        repo: RepoId,
        default_branch: &'a str,
    ) -> impl Future<Output = std::result::Result<(), String>> + Send + 'a;
    /// `refs/heads/<name>` exists.
    fn branch_exists<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = bool> + Send + 'a;
    /// The repository's configuration-entry settings (discussions, merge
    /// settings; see `gitvault_repos::settings`). Defaults to legacy's
    /// values for a repository with no entries.
    fn repo_settings(&self, _repo: RepoId) -> impl Future<Output = RepoSettings> + Send + '_ {
        std::future::ready(RepoSettings::defaults())
    }
    /// Stores the settings `repos/update` computed from `before`
    /// (`turn_on_discussions`, `update_merge_settings`). The default keeps
    /// nothing, so a backend that does not store settings shows the
    /// defaults.
    fn save_repo_settings<'a>(
        &'a self,
        _repo: RepoId,
        _before: &'a RepoSettings,
        _after: &'a RepoSettings,
    ) -> impl Future<Output = std::result::Result<(), String>> + Send + 'a {
        std::future::ready(Ok(()))
    }
    /// A protected branch of the repository requires linear history
    /// (`protected_branches.where.not(linear_history_requirement_enforcement_level: :off)`).
    fn linear_history_required(&self, _repo: RepoId) -> impl Future<Output = bool> + Send + '_ {
        std::future::ready(false)
    }
}

/// The repository routes. Merge into the main router with
/// `.merge(repos::routes::<B>().with_state(backend))`.
pub fn routes<B: ReposBackend>() -> Router<Arc<B>> {
    Router::new()
        // repos/get, repos/update (PATCH and POST: `verbs :patch, :post`), repos/delete
        .route(
            "/repositories/{id}",
            get(handlers::get::<B>)
                .patch(handlers::update::<B>)
                .post(handlers::update::<B>)
                .delete(handlers::delete::<B>),
        )
        // repos/create-for-authenticated-user
        // repos/list-for-authenticated-user, repos/create-for-authenticated-user
        .route("/user/repos", get(handlers::list_for_authenticated_user::<B>).post(handlers::create_for_user::<B>))
        // repos/list-for-user
        .route("/user/{user_id}/repos", get(handlers::list_for_user::<B>))
        // repos/list-for-org, repos/create-in-org
        .route(
            "/organizations/{organization_id}/repos",
            get(handlers::list_for_org::<B>).post(handlers::create_in_org::<B>),
        )
}

// ------------------------------------------------------------------ errors

/// `deliver_error_data` (app/api/app/error_dependency.rb:62-112): keys
/// message, errors (optional), documentation_url, status.
#[derive(Debug, Clone, PartialEq)]
pub struct RError {
    pub status: u16,
    pub message: Option<String>,
    pub errors: Option<Vec<Value>>,
    /// Absolute URL, or a path under `docs_base`. `None` is `/rest`.
    pub doc: Option<String>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<&'a Vec<Value>>,
    documentation_url: String,
    status: String,
}

impl RError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: Some(message.into()), errors: None, doc: None }
    }
    pub fn status(status: u16) -> Self {
        Self { status, message: None, errors: None, doc: None }
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    pub fn with_errors(mut self, errors: Vec<Value>) -> Self {
        self.errors = Some(errors);
        self
    }
    pub fn with_doc(mut self, doc: &str) -> Self {
        self.doc = Some(doc.to_owned());
        self
    }

    pub fn render(&self, cfg: &ReposConfig) -> Response {
        let doc = match &self.doc {
            Some(d) if d.starts_with("http") => d.clone(),
            Some(d) => format!("{}{}", cfg.docs_base, d),
            None => format!("{}/rest", cfg.docs_base),
        };
        let message = self
            .message
            .clone()
            .unwrap_or_else(|| crate::response::default_message(self.status).to_owned());
        let body = ErrorBody {
            message: &message,
            errors: self.errors.as_ref(),
            documentation_url: doc,
            status: self.status.to_string(),
        };
        crate::response::json_response(
            StatusCode::from_u16(self.status).expect("valid status"),
            &body,
        )
    }
}

impl From<crate::response::ApiError> for RError {
    fn from(e: crate::response::ApiError) -> Self {
        Self {
            status: e.status.as_u16(),
            message: Some(e.message),
            errors: None,
            doc: e.documentation_path.map(str::to_owned),
        }
    }
}

type Result<T> = std::result::Result<T, RError>;

/// `Api::Serializer.validation_errors` (app/api/serializer.rb:250-286) for
/// a `Repository` model's errors.
pub fn validation_errors(errs: &[FieldError]) -> Vec<Value> {
    errs.iter()
        .map(|e| {
            let mut m = serde_json::Map::new();
            m.insert("resource".into(), "Repository".into());
            // ERROR_MAP (error_dependency.rb:11-16)
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            match code {
                Some(c) => {
                    m.insert("code".into(), c.into());
                    m.insert("field".into(), e.field.into());
                }
                None if e.field == "base" => {
                    m.insert("code".into(), "custom".into());
                    m.insert("message".into(), e.message.clone().into());
                }
                None => {
                    m.insert("code".into(), "custom".into());
                    m.insert("field".into(), e.field.into());
                    m.insert("message".into(), format!("{} {}", e.field, e.message).into());
                }
            }
            Value::Object(m)
        })
        .collect()
}

async fn respond(cfg: &ReposConfig, work: impl Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

// ------------------------------------------------------------- helpers

pub(crate) use crate::shared::request::Authed;

/// The caller; bad credentials are a 401 before any handler code (same as the
/// ref endpoints).
fn authenticate<B: ReposBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal> {
    Ok(crate::shared::request::principal(auth, b.authn(), headers)?)
}

/// An `AbilityStore` that answers `repo()` for one repository from its row and
/// delegates everything else.
struct Overlay<'a, S: ?Sized> {
    inner: &'a S,
    id: RepoId,
    facts: RepoFacts,
}

impl<S: AbilityStore + ?Sized> AbilityStore for Overlay<'_, S> {
    fn repo(&self, repo: RepoId) -> std::result::Result<Option<RepoFacts>, StoreError> {
        if repo == self.id {
            Ok(Some(self.facts))
        } else {
            Ok(None)
        }
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> std::result::Result<Option<RoleRef>, StoreError> {
        self.inner.user_grant(user, repo)
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> std::result::Result<Option<RoleRef>, StoreError> {
        self.inner.team_grant(team, repo)
    }
    fn teams_of(&self, user: u64) -> std::result::Result<Vec<u64>, StoreError> {
        self.inner.teams_of(user)
    }
    fn parent_team(&self, team: u64) -> std::result::Result<Option<u64>, StoreError> {
        self.inner.parent_team(team)
    }
    fn org_role(&self, user: u64, org: u64) -> std::result::Result<Option<OrgRole>, StoreError> {
        self.inner.org_role(user, org)
    }
    fn org_base_permission(&self, org: u64) -> std::result::Result<Option<RepoRole>, StoreError> {
        self.inner.org_base_permission(org)
    }
    fn custom_role(&self, id: u64) -> std::result::Result<Option<CustomRole>, StoreError> {
        self.inner.custom_role(id)
    }
    fn user_grant_repos(&self, user: u64) -> std::result::Result<Vec<RepoId>, StoreError> {
        self.inner.user_grant_repos(user)
    }
    fn orgs_of(&self, user: u64) -> std::result::Result<Vec<u64>, StoreError> {
        self.inner.orgs_of(user)
    }
    fn repo_grant_users(&self, repo: RepoId) -> std::result::Result<Vec<u64>, StoreError> {
        self.inner.repo_grant_users(repo)
    }
}

/// The caller's access to one repository.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Access {
    /// Highest role of the user behind the credential
    /// (`role_based_access_level`); public repositories give everyone at
    /// least read (ability_dependency.rb:616-657). Shown in `permissions`.
    pub role: Option<RepoRole>,
    pub logged_in: bool,
    /// `control_access :get_repo` for this principal, credential included.
    pub read: bool,
}

impl Access {
    pub fn can_read(&self) -> bool {
        self.read
    }
    /// `view_merge_settings`: administration or contents writer
    /// (config/access_control/repos_access.rb:343-347).
    pub fn view_merge_settings(&self) -> bool {
        self.role.is_some_and(|r| r >= RepoRole::Write)
    }
}

pub(crate) fn access<B: ReposBackend>(
    b: &B,
    principal: &Principal,
    repo: &gitvault_repos::Repository,
) -> Access {
    let overlay = Overlay { inner: b.abilities(), id: repo.id, facts: repo.authz_facts() };
    let public_read = repo.visibility.is_public().then_some(RepoRole::Read);
    // Reading is decided with the credential (`allowed`); the role only
    // feeds the `permissions` hash. An installation's bot has no grants of
    // its own.
    let read = allowed(b, principal, Action::ReadMetadata, repo.id);
    match principal.actor_id() {
        None => Access { role: public_read, logged_in: false, read },
        Some(id) => {
            let eff = gitvault_authz::effective_permission(&overlay, id, repo.id)
                .map(|e| e.role)
                .unwrap_or(None);
            Access { role: eff.max(public_read), logged_in: true, read }
        }
    }
}

/// The authorizer's answer, credential included.
pub(crate) fn allowed<B: ReposBackend>(b: &B, principal: &Principal, action: Action, repo: RepoId) -> bool {
    b.authz().decide(principal, action, repo) == Decision::Allow
}

/// `control_access` without `forbid:`: allowed; else a 403 with the
/// credential's message when legacy's granular or server-to-server
/// authorizer sets one; else 404.
pub(crate) fn control_access<B: ReposBackend>(b: &B, principal: &Principal, action: Action, repo: RepoId) -> Result<()> {
    if allowed(b, principal, action, repo) {
        return Ok(());
    }
    match b.authz().credential_denial(principal, repo) {
        Some(message) => Err(RError::new(403, message)),
        None => Err(RError::not_found()),
    }
}

pub(crate) fn org_role<B: ReposBackend>(b: &B, principal: &Principal, org: u64) -> Option<OrgRole> {
    let id = principal.actor_id()?;
    b.abilities().org_role(id, org).ok().flatten()
}

/// `receive_json` (app/api/app/input_dependency.rb:161-179). With
/// `require_object` (an expected type of `Hash`), a blank body or a non-object
/// is a 400; without it a blank body is treated as an empty object.
fn parse_json(body: &[u8], require_object: bool) -> Result<Value> {
    let not_object = || RError::new(400, "Body should be a JSON object");
    if body.iter().all(u8::is_ascii_whitespace) {
        if require_object {
            return Err(not_object());
        }
        return Ok(Value::Object(Default::default()));
    }
    let value: Value =
        serde_json::from_slice(body).map_err(|_| RError::new(400, "Problems parsing JSON"))?;
    if !value.is_object() {
        return Err(not_object());
    }
    Ok(value)
}

/// `parse_bool`: `ActiveRecord::Type::Boolean#deserialize`. `None` is nil.
fn parse_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(*b),
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(!matches!(
            s.as_str(),
            "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF"
        )),
        Value::Number(n) => Some(n.as_f64() != Some(0.0)),
        _ => Some(true),
    }
}

/// Ruby truthiness (`nil` and `false` are falsy).
fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

/// `coerce_string`: nil stays nil, anything else is `to_s`.
fn coerce_string(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

const DEFAULT_PER_PAGE: usize = 30;
const MAX_PER_PAGE: usize = 100;

struct Page {
    page: usize,
    per_page: usize,
}

fn page_params(q: &HashMap<String, String>) -> Page {
    let per_page = q
        .get("per_page")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .map_or(DEFAULT_PER_PAGE, |n| n.min(MAX_PER_PAGE));
    let page = q
        .get("page")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(1);
    Page { page, per_page }
}

/// RFC 5988 `Link` header in the legacy order: prev, next, last, first.
fn link_header(base: &str, extra: &str, p: &Page, last: usize) -> Option<HeaderValue> {
    let url = |n: usize| format!("<{base}?{extra}page={n}&per_page={}>", p.per_page);
    let mut parts = Vec::new();
    if p.page > 1 {
        parts.push(format!("{}; rel=\"prev\"", url(p.page - 1)));
    }
    if p.page < last {
        parts.push(format!("{}; rel=\"next\"", url(p.page + 1)));
        parts.push(format!("{}; rel=\"last\"", url(last)));
    }
    if p.page > 1 {
        parts.push(format!("{}; rel=\"first\"", url(1)));
    }
    if parts.is_empty() {
        return None;
    }
    HeaderValue::from_str(&parts.join(", ")).ok()
}
