//! Projects (v2) REST endpoints, ported from `app/api/projects_v2.rb` with
//! `app/api/projects_v2/helpers.rb` and the serializers in
//! `app/api/serializer/projects_v2_dependency.rb`.
//!
//! Routes use the legacy internal paths `/user/{user_id}/projectsV2...` and
//! `/organizations/{org_id}/projectsV2...` (the edge rewrites
//! `/users/{login}` and `/orgs/{org}` to them, `lib/github/routers/api.rb:1071,1687`).
//!
//! | Legacy operation | Route |
//! |---|---|
//! | projects/list-for-user, list-for-org | `GET .../projectsV2` |
//! | projects/get-for-user, get-for-org | `GET .../projectsV2/{number}` |
//! | projects/list-fields-for-*, add-field-for-* | `GET`, `POST .../fields` |
//! | projects/get-field-for-* | `GET .../fields/{field_id}` |
//! | projects/list-items-for-*, add-item-for-* | `GET`, `POST .../items` |
//! | projects/get-*-item, update-item-for-*, delete-item-for-* | `GET`, `PATCH`, `DELETE .../items/{item_id}` |
//! | projects/create-draft-item-for-* | `POST .../drafts` |
//! | projects/create-view-for-* | `POST .../views` |
//! | projects/list-view-items-for-* | `GET .../views/{view_number}/items` |
//!
//! Issue and pull request bodies (`issue_hash`, `pull_request_hash`) and the
//! content-derived field values (assignees, labels, ...) come from the
//! [`ContentDirectory`] port, which the issues and pulls API implements.

mod body;
mod handlers;
pub mod memory;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_projects;

use std::future::Future;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use serde::Serialize;
use serde_json::value::RawValue;

use gitvault_api::response::{default_message, json_response};
use gitvault_core::auth::{Authenticator, Principal};
use gitvault_projects::{ContentType, DataType, Membership, OwnerKind, ProjectCredentialPolicy, ProjectStore};

pub use memory::{MemContent, MemProjectsBackend};

/// Deployment settings that appear in responses.
#[derive(Clone, Debug)]
pub struct ProjectsConfig {
    /// `https://api.gitvault.com`
    pub api_base: String,
    /// `https://docs.gitvault.com`
    pub docs_base: String,
    /// `https://gitvault.com`
    pub web_base: String,
    /// `https://avatars.gitvault.com`
    pub avatars_base: String,
}

/// A user or organization, as the serializers need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
    pub kind: OwnerKind,
}

/// Accounts by id (`find_user!`, `find_org!`).
pub trait AccountDirectory: Send + Sync {
    fn by_id(&self, id: u64) -> Option<Account>;
}

/// An issue or pull request that can be a project item.
#[derive(Clone, Debug)]
pub struct ContentInfo {
    pub content_type: ContentType,
    pub id: u64,
    pub repository_id: u64,
    /// Raw title (the Title field value).
    pub title: String,
    /// `issue_hash` / `pull_request_hash`, rendered by the owning API
    /// (raw JSON, so its key order is kept).
    pub body: Box<RawValue>,
}

/// Issues and pull requests, owned by the issues and pulls domains.
pub trait ContentDirectory: Send + Sync {
    /// `find_content!` (helpers.rb:63): by database id.
    fn find(&self, ty: ContentType, id: u64) -> impl Future<Output = Option<ContentInfo>> + Send + '_;
    /// `find_content_by_nwo!` (helpers.rb:80): by repository and number. A
    /// pull request number asked for as an `Issue` is not found, and the
    /// other way round.
    fn find_by_number<'a>(
        &'a self,
        ty: ContentType,
        owner: &'a str,
        repo: &'a str,
        number: u64,
    ) -> impl Future<Output = Option<ContentInfo>> + Send + 'a;
    /// `viewer_can_access_content?` (`:show_issue` / `:get_pull_request`).
    fn readable<'a>(&'a self, principal: &'a Principal, content: &'a ContentInfo) -> impl Future<Output = bool> + Send + 'a;
    /// `to_rest_api_hash` of a content-derived field (assignees, labels,
    /// milestone, repository, reviewers, linked pull requests, issue type,
    /// parent issue, sub-issues progress), as raw JSON. `None` is `null`.
    fn special_value<'a>(
        &'a self,
        content: &'a ContentInfo,
        data_type: DataType,
    ) -> impl Future<Output = Option<Box<RawValue>>> + Send + 'a;
}

/// What the projects endpoints need.
pub trait ProjectsBackend: Send + Sync + 'static {
    type Store: ProjectStore;
    type Members: Membership;
    type Policy: ProjectCredentialPolicy;
    type Accounts: AccountDirectory;
    type Content: ContentDirectory;
    type Authn: Authenticator;

    fn store(&self) -> &Self::Store;
    fn membership(&self) -> &Self::Members;
    fn policy(&self) -> &Self::Policy;
    fn accounts(&self) -> &Self::Accounts;
    fn content(&self) -> &Self::Content;
    fn authn(&self) -> &Self::Authn;
    fn config(&self) -> &ProjectsConfig;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The projects routes. Merge with
/// `.merge(gitvault_api_projects::routes::<B>().with_state(backend))`.
pub fn routes<B: ProjectsBackend>() -> Router<Arc<B>> {
    let r = mount::<B, false>(Router::new(), "/user/{owner_id}/projectsV2");
    mount::<B, true>(r, "/organizations/{owner_id}/projectsV2")
}

fn mount<B: ProjectsBackend, const ORG: bool>(r: Router<Arc<B>>, base: &str) -> Router<Arc<B>> {
    use handlers as h;
    r.route(base, get(h::list_projects::<B, ORG>))
        .route(&format!("{base}/{{number}}"), get(h::get_project::<B, ORG>))
        .route(&format!("{base}/{{number}}/fields"), get(h::list_fields::<B, ORG>).post(h::add_field::<B, ORG>))
        .route(&format!("{base}/{{number}}/fields/{{field_id}}"), get(h::get_field::<B, ORG>))
        .route(&format!("{base}/{{number}}/items"), get(h::list_items::<B, ORG>).post(h::add_item::<B, ORG>))
        .route(
            &format!("{base}/{{number}}/items/{{item_id}}"),
            get(h::get_item::<B, ORG>).patch(h::update_item::<B, ORG>).delete(h::delete_item::<B, ORG>),
        )
        .route(&format!("{base}/{{number}}/drafts"), post(h::add_draft::<B, ORG>))
        .route(&format!("{base}/{{number}}/views"), post(h::create_view::<B, ORG>))
        .route(&format!("{base}/{{number}}/views/{{view_number}}/items"), get(h::list_view_items::<B, ORG>))
}

/// An error response: `deliver_error_data` (app/api/app/error_dependency.rb:62)
/// with message, optional errors, documentation_url and status.
#[derive(Clone, Debug)]
pub struct PError {
    pub status: u16,
    pub message: String,
    pub errors: Option<Box<RawValue>>,
}

impl PError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None }
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    pub fn with_errors<T: Serialize>(mut self, errors: T) -> Self {
        self.errors = Some(serde_json::value::to_raw_value(&errors).expect("serializes"));
        self
    }

    pub fn render(&self, cfg: &ProjectsConfig) -> Response {
        #[derive(Serialize)]
        struct Body<'a> {
            message: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            errors: Option<&'a RawValue>,
            documentation_url: String,
            status: String,
        }
        json_response(
            StatusCode::from_u16(self.status).expect("valid status"),
            &Body {
                message: &self.message,
                errors: self.errors.as_deref(),
                documentation_url: format!("{}/rest", cfg.docs_base),
                status: self.status.to_string(),
            },
        )
    }
}

impl From<gitvault_api::response::ApiError> for PError {
    fn from(e: gitvault_api::response::ApiError) -> Self {
        Self::new(e.status.as_u16(), e.message)
    }
}
