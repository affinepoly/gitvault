//! Response bodies in the legacy shapes.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_core::error::{ErrorKind, ServiceError};
use gitvault_core::ports::{RefEntry, RepoInfo};

use crate::encode::{legacy_encode, ref_node_id};
use crate::ApiConfig;

/// Legacy `X-Poll-Interval` for ref reads (`poll_interval` = 5 minutes).
pub const POLL_INTERVAL_SECONDS: &str = "300";

/// `deliver_error_data` in `app/api/app/error_dependency.rb`. Field order
/// matches the legacy hash: message, documentation_url, status (a string).
#[derive(Serialize)]
struct ErrorBody<'a> {
    message: &'a str,
    documentation_url: &'a str,
    status: String,
}

/// An error response, built before the config is known; `render` fills in the
/// documentation URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
    /// A path under the docs site, such as `/rest`. `None` uses the default.
    pub documentation_path: Option<&'static str>,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::from_u16(status).expect("valid status"),
            message: message.into(),
            documentation_path: None,
        }
    }

    /// Error with the legacy default message for its status.
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }

    pub fn not_found() -> Self {
        Self::status(404)
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(422, message)
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let doc = format!(
            "{}{}",
            cfg.docs_base,
            self.documentation_path.unwrap_or("/rest")
        );
        let body = ErrorBody {
            message: &self.message,
            documentation_url: &doc,
            status: self.status.as_u16().to_string(),
        };
        json_response(self.status, &body)
    }

    /// An authentication failure: a bad credential is 401 "Bad credentials";
    /// a token store outage is 503, never 401 (fundamental 07, decision 2).
    pub fn from_auth(e: &gitvault_core::auth::AuthError) -> Self {
        match e {
            gitvault_core::auth::AuthError::BadCredentials => Self::new(401, "Bad credentials"),
            gitvault_core::auth::AuthError::Unavailable => Self::status(503),
        }
    }

    /// Fallback mapping from the error model (fundamental 04) for cases an
    /// endpoint does not translate itself.
    pub fn from_service(e: &ServiceError) -> Self {
        match e.kind() {
            ErrorKind::Client => Self::status(422),
            ErrorKind::Conflict => Self::status(409),
            ErrorKind::NotFound => Self::not_found(),
            ErrorKind::Retryable => Self::status(503),
            ErrorKind::Internal => Self::status(500),
        }
    }
}

/// The legacy default messages per status.
pub fn default_message(status: u16) -> &'static str {
    match status {
        404 => "Not Found",
        400 => "Bad Request",
        401 => "Requires authentication",
        403 => "Rate Limit Exceeded",
        409 => "Conflict",
        415 => "Unsupported Media Type",
        422 => "Validation Failed",
        301 => "Moved Permanently",
        302 => "Found",
        _ => "Server Error",
    }
}

/// `ref_hash` in `app/api/serializer/git_data_dependency.rb`.
#[derive(Serialize)]
pub struct RefBody {
    #[serde(rename = "ref")]
    pub name: String,
    pub node_id: String,
    pub url: String,
    pub object: ObjectBody,
}

#[derive(Serialize)]
pub struct ObjectBody {
    pub sha: String,
    #[serde(rename = "type")]
    pub object_type: &'static str,
    pub url: String,
}

pub fn ref_body(cfg: &ApiConfig, repo: &RepoInfo, entry: &RefEntry) -> RefBody {
    let repo_path = legacy_encode(&format!("{}/{}", repo.owner_login, repo.name));
    let ty = entry.object_type.as_str();
    RefBody {
        name: entry.name.as_str().to_owned(),
        node_id: ref_node_id(repo.id, entry.name.as_str()),
        url: format!(
            "{}/repos/{}/git/{}",
            cfg.api_base,
            repo_path,
            legacy_encode(entry.name.as_str())
        ),
        object: ObjectBody {
            sha: entry.oid.as_str().to_owned(),
            object_type: ty,
            url: format!(
                "{}/repos/{}/git/{}s/{}",
                cfg.api_base,
                repo_path,
                ty,
                entry.oid.as_str()
            ),
        },
    }
}

pub fn json_response<T: Serialize>(status: StatusCode, body: &T) -> Response {
    let bytes = serde_json::to_vec(body).expect("response bodies serialize");
    let mut res = (status, bytes).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    res
}

/// `deliver_redirect!` (app/api/app/delivery_dependency.rb:302-315): the
/// body names the new URL, which is also the `Location`.
pub fn moved_permanently(cfg: &ApiConfig, url: &str, status: u16) -> Response {
    #[derive(Serialize)]
    struct Moved<'a> {
        message: &'a str,
        url: &'a str,
        documentation_url: String,
    }
    let body = Moved {
        message: "Moved Permanently",
        url,
        documentation_url: format!("{}/rest/guides/best-practices-for-using-the-rest-api#follow-redirects", cfg.docs_base),
    };
    let mut res = json_response(StatusCode::from_u16(status).unwrap_or(StatusCode::MOVED_PERMANENTLY), &body);
    if let Ok(v) = HeaderValue::from_str(url) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    res
}

pub fn with_poll_interval(mut res: Response) -> Response {
    res.headers_mut().insert(
        "x-poll-interval",
        HeaderValue::from_static(POLL_INTERVAL_SECONDS),
    );
    res
}
