//! Gist REST endpoints, ported from `app/api/gists.rb` and
//! `app/api/gist_comments.rb`, over [`gitvault_gists::GistService`].
//!
//! Paths are the legacy ones (`/user/:user_id/gists` is the internal,
//! id-based path the edge rewrites `/users/:username/gists` to). Mount with
//! `.merge(gitvault_api_gists::routes::<B>().with_state(backend))`.

mod body;
mod handlers;
pub mod memory;

use std::sync::Arc;

use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use gitvault_core::auth::Authenticator;
use gitvault_gists::ports::{Clock, GistCredentials, GistGit, GistRefs, GistStore, GistUsers};
use gitvault_gists::validation::{FieldError, CONTENTS_EMPTY_MESSAGE, SUBDIRECTORY_MESSAGE};
use gitvault_gists::{GistError, GistService};

pub use body::J;
/// The gists domain whose ports [`GistsBackend`] names, for assemblies that
/// do not depend on it directly.
pub use gitvault_gists;

/// Deployment settings that appear in gist bodies.
#[derive(Clone, Debug)]
pub struct GistsConfig {
    /// `GitVault.api_url`.
    pub api_base: String,
    /// `GitVault.developer_help_url`.
    pub docs_base: String,
    /// `GitVault.url` (user `html_url`).
    pub web_base: String,
    pub avatars_base: String,
    /// `GitVault.gist_url`: `html_url` and clone URLs.
    pub gist_base: String,
    /// `GitVault.gist_raw_url`: file `raw_url`.
    pub gist_raw_base: String,
}

/// The service type a backend provides.
pub type Service<B> = GistService<
    <B as GistsBackend>::Store,
    <B as GistsBackend>::Git,
    <B as GistsBackend>::Refs,
    <B as GistsBackend>::Users,
    <B as GistsBackend>::Creds,
    <B as GistsBackend>::Clock,
>;

/// What the gist endpoints need.
pub trait GistsBackend: Send + Sync + 'static {
    type Store: GistStore;
    type Git: GistGit;
    type Refs: GistRefs;
    type Users: GistUsers;
    type Creds: GistCredentials;
    type Clock: Clock;
    type Authn: Authenticator;

    fn gists(&self) -> &Service<Self>;
    fn authn(&self) -> &Self::Authn;
    fn gists_config(&self) -> &GistsConfig;
    /// `GitVault.gist_enabled?(current_user)`; every endpoint answers 403
    /// when false (`before` filter, `gists.rb:7`).
    fn gists_enabled(&self) -> bool {
        true
    }
}

/// The gist routes. Legacy operation ids in comments.
pub fn routes<B: GistsBackend>() -> Router<Arc<B>> {
    use handlers as h;
    Router::new()
        // gists/list-for-user
        .route("/user/{user_id}/gists", get(h::list_for_user::<B>))
        // gists/list-public
        .route("/gists/public", get(h::list_public::<B>))
        // gists/list, gists/create
        .route("/gists", get(h::list::<B>).post(h::create::<B>))
        // gists/list-starred
        .route("/gists/starred", get(h::list_starred::<B>))
        // gists/get, gists/update (`verbs :patch, :post`), gists/delete
        .route(
            "/gists/{gist_id}",
            get(h::get::<B>).patch(h::update::<B>).post(h::update::<B>).delete(h::delete::<B>),
        )
        // gists/list-forks, gists/fork
        .route("/gists/{gist_id}/forks", get(h::list_forks::<B>).post(h::fork::<B>))
        // gists/check-is-starred, gists/star, gists/unstar
        .route("/gists/{gist_id}/star", get(h::check_star::<B>).put(h::star::<B>).delete(h::unstar::<B>))
        // gists/list-commits
        .route("/gists/{gist_id}/commits", get(h::commits::<B>))
        // gists/list-comments, gists/create-comment
        .route("/gists/{gist_id}/comments", get(h::list_comments::<B>).post(h::create_comment::<B>))
        // gists/get-comment, gists/update-comment (`verbs :patch, :post`), gists/delete-comment
        .route(
            "/gists/{gist_id}/comments/{comment_id}",
            get(h::get_comment::<B>)
                .patch(h::update_comment::<B>)
                .post(h::update_comment::<B>)
                .delete(h::delete_comment::<B>),
        )
        // gists/get-revision
        .route("/gists/{gist_id}/{version}", get(h::get_revision::<B>))
}

// ------------------------------------------------------------------ errors

/// `deliver_error_data` (`app/api/app/error_dependency.rb:62`): message,
/// errors (optional), documentation_url, status.
#[derive(Debug)]
pub struct GErr {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<ErrorEntry>>,
    /// A path under `docs_base`; `None` is `/rest`.
    pub doc: Option<&'static str>,
}

impl GErr {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, doc: None }
    }
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }
    pub fn not_found() -> Self {
        Self::new(404, "Not Found")
    }

    pub fn render(&self, cfg: &GistsConfig) -> Response {
        let mut b = J::obj();
        b.set("message", self.message.as_str());
        if let Some(errors) = &self.errors {
            let items = errors
                .iter()
                .map(|entry| {
                    let mut o = J::obj();
                    for (k, v) in entry {
                        o.set(*k, v.as_str());
                    }
                    o
                })
                .collect();
            b.set("errors", J::A(items));
        }
        b.set("documentation_url", format!("{}{}", cfg.docs_base, self.doc.unwrap_or("/rest")))
            .set("status", self.status.to_string());
        json(StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), &b)
    }

    /// 422 with `errors` from model validations.
    pub fn invalid(resource: &str, errors: &[FieldError]) -> Self {
        Self { errors: Some(validation_errors(resource, errors)), ..Self::new(422, "Validation Failed") }
    }

    /// The domain errors, as the legacy endpoints deliver them.
    pub fn from_gist(e: GistError) -> Self {
        match e {
            GistError::Invalid(errs) => Self::invalid("Gist", &map_gist_errors(&errs)),
            GistError::NotFound | GistError::Denied => Self::not_found(),
            GistError::AuthenticationRequired => Self::new(401, "Requires authentication"),
            GistError::Integration => Self::new(403, "Resource not accessible by integration"),
            GistError::Blocked => Self::new(403, "Blocked"),
            GistError::OwnFork => Self {
                errors: Some(vec![vec![
                    ("resource", "Gist".into()),
                    ("field", "forks".into()),
                    ("code", "unprocessable".into()),
                ]]),
                ..Self::new(422, "You cannot fork your own gist.").doc("/v3/gists/#fork-a-gist")
            },
            GistError::Conflict => Self::new(409, "Gist cannot be updated."),
            GistError::MissingFile(n) => {
                Self::new(422, format!("Cannot delete non-existent file: {n}")).doc("/v3/gists/#edit-a-gist")
            }
            GistError::NoCommit(rev) => Self::new(422, format!("No commit found for SHA: {rev}")),
            GistError::Unavailable(_) => Self::new(500, "Server error"),
        }
    }
}

/// `map_gist_errors` with `GIST_ERROR_MAP` (`gists.rb`): two `contents`
/// messages become `files` errors.
pub fn map_gist_errors(errors: &[FieldError]) -> Vec<FieldError> {
    errors
        .iter()
        .map(|e| match (e.attribute.as_str(), e.message.as_str()) {
            ("contents", CONTENTS_EMPTY_MESSAGE) => FieldError::new("files", "can't be blank"),
            ("contents", SUBDIRECTORY_MESSAGE) => FieldError::new("files", "is invalid"),
            _ => e.clone(),
        })
        .collect()
}

/// `Api::Serializer#validation_errors` (`app/api/serializer.rb:250`) with
/// `ERROR_MAP` (`app/api/app/error_dependency.rb:11`).
pub fn validation_errors(resource: &str, errors: &[FieldError]) -> Vec<ErrorEntry> {
    errors
        .iter()
        .map(|e| {
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            let mut m: ErrorEntry = vec![("resource", resource.to_string())];
            match code {
                Some(c) => {
                    m.push(("code", c.into()));
                    m.push(("field", e.attribute.clone()));
                }
                None if e.attribute == "base" => {
                    m.push(("code", "custom".into()));
                    m.push(("message", e.message.clone()));
                }
                None => {
                    m.push(("code", "custom".into()));
                    m.push(("field", e.attribute.clone()));
                    m.push(("message", format!("{} {}", e.attribute, e.message)));
                }
            }
            m
        })
        .collect()
}

/// One entry of `errors`, keys in order.
pub type ErrorEntry = Vec<(&'static str, String)>;

pub(crate) fn json<T: serde::Serialize>(status: StatusCode, body: &T) -> Response {
    let bytes = serde_json::to_vec(body).expect("bodies serialize");
    let mut res = (status, bytes).into_response();
    res.headers_mut()
        .insert(axum::http::header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}
