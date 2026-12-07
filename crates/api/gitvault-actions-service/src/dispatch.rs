//! Which requests belong to the runner endpoints rather than the REST API.

use axum::http::{HeaderMap, Method};

/// Classifies request paths.
pub struct ServicePath;

impl ServicePath {
    /// Whether a request is for the runner endpoints.
    ///
    /// # Parameters:
    /// - `method`: the method.
    /// - `path`: the path, without the query.
    /// - `headers`: the request headers.
    ///
    /// # Returns
    /// `true` for `/_services/...`, the two registration paths that exist
    /// only for runners, and the runner-group, runner lookup and runner
    /// deletion paths when they carry `RemoteAuth` credentials (the REST API
    /// serves the same paths to users).
    pub fn matches(method: &Method, path: &str, headers: &HeaderMap) -> bool {
        if path.starts_with("/_services/") {
            return true;
        }
        if path == "/api/v3/actions/runner-registration" || path == "/api/v3/actions/runners/register" {
            return true;
        }
        let remote = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.len() > 11 && v[..11].eq_ignore_ascii_case("RemoteAuth "));
        if !remote {
            return false;
        }
        let Some(rest) = path.strip_prefix("/api/v3/") else { return false };
        let parts: Vec<&str> = rest.split('/').collect();
        let tail: &[&str] = match parts.as_slice() {
            ["repos", _, _, "actions", tail @ ..] => tail,
            ["orgs", _, "actions", tail @ ..] => tail,
            _ => return false,
        };
        matches!(
            (method, tail),
            (&Method::GET, ["runner-groups"]) | (&Method::GET, ["runners"]) | (&Method::DELETE, ["runners", _])
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_paths() {
        let mut h = HeaderMap::new();
        assert!(ServicePath::matches(&Method::POST, "/_services/actions/broker/session", &h));
        assert!(ServicePath::matches(&Method::POST, "/api/v3/actions/runner-registration", &h));
        assert!(!ServicePath::matches(&Method::GET, "/api/v3/repos/o/r/actions/runners", &h));
        h.insert("authorization", "RemoteAuth abc".parse().unwrap());
        assert!(ServicePath::matches(&Method::GET, "/api/v3/repos/o/r/actions/runners", &h));
        assert!(ServicePath::matches(&Method::DELETE, "/api/v3/orgs/o/actions/runners/4", &h));
        assert!(!ServicePath::matches(&Method::POST, "/api/v3/repos/o/r/actions/runners", &h));
        assert!(!ServicePath::matches(&Method::GET, "/repos/o/r/actions/runners", &h));
    }
}
