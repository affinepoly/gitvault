//! Calendar API versions: `X-GitVault-Api-Version` selection.
//!
//! Ports `app/api/app/api_version_dependency.rb`, `app/api/selected_version.rb`,
//! `app/api/versioning.rb` and `lib/github/config/api_versioning.rb`. The
//! default definitions are `config/environments/default.rb:469-472`.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;

use super::clock::iso_date;
use super::{headers, Platform};
use crate::response::{json_response, ApiError};

/// `Api::SelectedVersion::NEXT_VERSION`.
pub const NEXT_VERSION: &str = "next";

/// `ApiVersionDependency::IGNORED_PATHS`. Matched with `starts_with`.
pub const IGNORED_PATHS: &[&str] = &[
    "/chunks",
    "/code",
    "/copilot_internal",
    "/embeddings",
    "/graphql",
    "/internal",
    "/lsp",
];

/// One entry of `GitVault.api_version_definitions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionDefinition {
    pub name: String,
    /// ISO date; on or after it the version answers 410.
    pub retirement_date: Option<String>,
}

/// The configured versions, evaluated on a given day.
#[derive(Clone, Debug)]
pub struct ApiVersions {
    definitions: Vec<VersionDefinition>,
    /// Lets `next` through (legacy feature flag `api_versioning_allowed_next`).
    pub allow_next: bool,
}

impl Default for ApiVersions {
    /// The legacy definitions.
    fn default() -> Self {
        Self::new(vec![
            VersionDefinition {
                name: "2022-11-28".into(),
                retirement_date: Some("2027-02-01".into()),
            },
            VersionDefinition {
                name: "2026-03-10".into(),
                retirement_date: None,
            },
        ])
    }
}

impl ApiVersions {
    pub fn new(definitions: Vec<VersionDefinition>) -> Self {
        Self {
            definitions,
            allow_next: false,
        }
    }

    /// `GitVault.api_versions`: every defined name, newest first. Legacy
    /// keeps retired versions in this list too.
    pub fn versions(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.definitions.iter().map(|d| d.name.as_str()).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v
    }

    /// `GitVault.unsupported_api_versions` on `today` (`YYYY-MM-DD`).
    pub fn unsupported(&self, today: &str) -> Vec<&str> {
        self.definitions
            .iter()
            .filter(|d| d.retirement_date.as_deref().is_some_and(|r| r <= today))
            .map(|d| d.name.as_str())
            .collect()
    }

    /// `Versioning.default_version`: the earliest version.
    pub fn default_version(&self) -> Option<&str> {
        self.versions().last().copied()
    }

    /// `Versioning.latest_version`.
    pub fn latest_version(&self) -> Option<&str> {
        self.versions().first().copied()
    }

    /// `set_selected_api_version_for_request`, minus the HTTP side.
    pub fn select(&self, path: &str, requested: Option<&str>, today: &str) -> SelectedVersion {
        if IGNORED_PATHS.iter().any(|p| path.starts_with(p)) {
            return SelectedVersion::new(None, None, Reason::Skipped);
        }
        let raw = requested.map(str::to_owned);
        let req: String = requested
            .unwrap_or("")
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let (version, reason) = if req.is_empty() {
            match self.default_version() {
                Some(v) => (Some(v.to_owned()), Reason::Default),
                None => (None, Reason::Unavailable),
            }
        } else if self.unsupported(today).contains(&req.as_str()) {
            (None, Reason::Unsupported)
        } else if req == NEXT_VERSION || self.versions().contains(&req.as_str()) {
            if req == NEXT_VERSION && !self.allow_next {
                (None, Reason::Invalid)
            } else {
                (Some(req), Reason::RequestHeader)
            }
        } else {
            (None, Reason::Invalid)
        };
        SelectedVersion::new(raw, version, reason)
    }
}

/// `Api::SelectedVersion::REASON_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Default,
    RequestHeader,
    Pinned,
    Skipped,
    Invalid,
    Unsupported,
    Unavailable,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Default => "default",
            Reason::RequestHeader => "request_header",
            Reason::Pinned => "pinned",
            Reason::Skipped => "skipped",
            Reason::Invalid => "invalid",
            Reason::Unsupported => "unsupported",
            Reason::Unavailable => "unavailable",
        }
    }
}

/// `Api::SelectedVersion`, inserted as a request extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedVersion {
    pub requested_version: Option<String>,
    pub version: Option<String>,
    pub reason: Reason,
}

impl SelectedVersion {
    pub fn new(requested: Option<String>, version: Option<String>, reason: Reason) -> Self {
        Self {
            requested_version: requested,
            version,
            reason,
        }
    }
}

/// Ruby `inspect` for a plain string.
fn inspect(s: &str) -> String {
    format!("{s:?}")
}

/// `"#{x}"` interpolation inside literal quotes.
fn quoted(s: &str) -> String {
    format!("\"{s}\"")
}

/// ActiveSupport `Array#to_sentence`.
fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// `deliver_error! 400, errors: message`: `message` defaults to "Bad Request"
/// and keeps its first slot.
#[derive(Serialize)]
struct InvalidVersionBody<'a> {
    message: &'a str,
    errors: &'a str,
    documentation_url: &'a str,
    status: &'a str,
}

/// The 400 / 410 checks and the `X-GitVault-Api-Version-Selected` header.
pub async fn select_version(
    State(p): State<Arc<Platform>>,
    mut req: Request,
    next: Next,
) -> Response {
    let today = iso_date(p.clock.now_unix());
    let requested = req
        .headers()
        .get(headers::API_VERSION)
        .and_then(|v| v.to_str().ok());
    let selected = p.versions.select(req.uri().path(), requested, &today);
    let requested_s = selected.requested_version.clone().unwrap_or_default();
    let header = format!("\"{}\"", "X-GitVault-API-Version");

    match selected.reason {
        Reason::Invalid => {
            let versions = p.versions.versions();
            let message = match versions.split_first() {
                None => format!("There are no published API versions. Please omit {header}"),
                Some((latest, others)) => {
                    let mut list = vec![format!("{} (most recent)", inspect(latest))];
                    list.extend(others.iter().map(|v| inspect(v)));
                    format!(
                        "The version you specified in the {header} request header, {}, is not a supported version. The following versions are currently supported: {}.",
                        quoted(&requested_s),
                        to_sentence(&list)
                    )
                }
            };
            let doc = format!("{}/rest", p.config.docs_base);
            return json_response(
                StatusCode::BAD_REQUEST,
                &InvalidVersionBody {
                    message: "Bad Request",
                    errors: &message,
                    documentation_url: &doc,
                    status: "400",
                },
            );
        }
        Reason::Unsupported => {
            let message = match p.versions.latest_version() {
                None => format!(
                    "The version you specified in the {header} request header, {}, is no longer supported. See the API Versions documentation for migration guidance.",
                    quoted(&requested_s)
                ),
                Some(latest) => format!(
                    "The version you specified in the {header} request header, {}, is no longer supported. Please upgrade to a supported REST API version; the latest supported version is \"{latest}\". See the API Versions documentation for migration guidance.",
                    quoted(&requested_s)
                ),
            };
            let mut e = ApiError::new(410, message);
            e.documentation_path = Some("/rest/overview/api-versions");
            return e.render(&p.config);
        }
        _ => {}
    }

    let header_value = match (&selected.reason, &selected.version) {
        (Reason::Skipped, _) | (_, None) => None,
        (_, Some(v)) => HeaderValue::from_str(v).ok(),
    };
    req.extensions_mut().insert(selected);
    let mut res = next.run(req).await;
    if let Some(v) = header_value {
        res.headers_mut().insert(headers::API_VERSION_SELECTED, v);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_like_legacy() {
        let v = ApiVersions::default();
        let s = v.select("/repositories/1", None, "2026-12-06");
        assert_eq!(s.version.as_deref(), Some("2022-11-28"));
        assert_eq!(s.reason, Reason::Default);
        let s = v.select("/x", Some(" 2026-03-10 "), "2026-12-06");
        assert_eq!(s.reason, Reason::RequestHeader);
        assert_eq!(
            v.select("/x", Some("next"), "2026-12-06").reason,
            Reason::Invalid
        );
        assert_eq!(
            v.select("/x", Some("2022-11-28"), "2027-02-01").reason,
            Reason::Unsupported
        );
        assert_eq!(
            v.select("/graphql", Some("bogus"), "x").reason,
            Reason::Skipped
        );
    }

    #[test]
    fn sentences() {
        let s = |v: &[&str]| to_sentence(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["a"]), "a");
        assert_eq!(s(&["a", "b"]), "a and b");
        assert_eq!(s(&["a", "b", "c"]), "a, b, and c");
    }
}
