//! Pages deployment records (`Page::Deployment`, `page/deployment.rb`) and
//! the request checks of the deployment endpoints
//! (`repository_pages.rb:59-139`). The deployer service that copies
//! artifacts to the file servers is the [`crate::ports::PagesDeployer`] port.

/// `Api::RepositoryPages::DEPLOYMENT_CANCELLED`.
pub const DEPLOYMENT_CANCELLED: &str = "deployment_cancelled";
/// The status set right after enqueueing (`repository_pages.rb:645`).
pub const DEPLOYMENT_QUEUED: &str = "deployment_queued";
/// The default `environment` of a deployment request.
pub const DEFAULT_ENVIRONMENT: &str = "gitvault-pages";

/// A row of `pages_deployments`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDeployment {
    pub id: u64,
    pub page_id: u64,
    /// Branch name without `refs/heads/`.
    pub ref_name: String,
    /// `generate_token`: 5 random bytes, hex. Unique per page.
    pub token: String,
    /// The deployed revision; `None` until the builder sets it.
    pub revision: Option<String>,
    pub check_run_id: Option<u64>,
    /// Unix seconds.
    pub updated_at: i64,
}

/// `#pages_deployment_status_list` (`deployment.rb:33`).
pub fn deployment_status_list() -> Vec<String> {
    let base = [
        "deployment_queued",
        "deployment_in_progress",
        "synching_files",
        "finished_file_synch",
        "updating_pages",
        "purging_cdn",
        "deployment_complete",
    ];
    let mut out: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    out.extend(base.iter().filter(|s| **s != "deployment_complete").map(|s| format!("{s}_failed")));
    out
}

/// The preview URL returned for preview deployments
/// (`repository_pages.rb:659`).
pub fn preview_url(scheme: &str, owner_login: &str, token: &str, page_id: u64) -> String {
    format!("{scheme}://{owner_login}-{token}-{page_id}.drafts.gitvault.io/")
}

/// `ValidateArtifactUrlError` outcomes, with the API messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactUrlError {
    /// "No artifact_url provided"
    Missing,
    /// "Invalid artifact url"
    Invalid,
}

impl ArtifactUrlError {
    pub fn message(&self) -> &'static str {
        match self {
            ArtifactUrlError::Missing => "No artifact_url provided",
            ArtifactUrlError::Invalid => "Invalid artifact url",
        }
    }
}

/// The parts of a URL `URI.parse` exposes here.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedUrl<'a> {
    scheme: &'a str,
    userinfo: Option<&'a str>,
    host: &'a str,
    port: Option<&'a str>,
    path: &'a str,
    rest: &'a str,
}

/// A strict subset of RFC 3986 parsing: `scheme://authority/path?query#fragment`,
/// no whitespace or control characters (where `URI.parse` raises).
fn parse_url(url: &str) -> Option<ParsedUrl<'_>> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '{' | '}' | '|' | '\\' | '^' | '`')) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let mut sc = scheme.chars();
    if !sc.next()?.is_ascii_alphabetic() || !sc.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let path_end = after.find(['?', '#']).unwrap_or(after.len());
    let (path, tail) = after.split_at(path_end);
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, (!p.is_empty()).then_some(p)),
        Some(_) => return None,
        None => (hostport, None),
    };
    Some(ParsedUrl { scheme, userinfo, host, port, path, rest: tail })
}

/// Ruby `String#split("/")`: trailing empty fields are dropped.
fn ruby_split_slash(path: &str) -> Vec<&str> {
    let mut v: Vec<&str> = path.split('/').collect();
    while v.last() == Some(&"") {
        v.pop();
    }
    v
}

fn ends_with_artifacts_path(path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    let n = segs.len();
    n >= 7
        && segs[n - 6] == "_apis"
        && segs[n - 5] == "pipelines"
        && !segs[n - 4].is_empty()
        && segs[n - 4].chars().all(|c| c.is_ascii_digit())
        && segs[n - 3] == "runs"
        && !segs[n - 2].is_empty()
        && segs[n - 2].chars().all(|c| c.is_ascii_digit())
        && segs[n - 1] == "artifacts"
}

/// The local checks of `validate_artifact_url` (`repository_pages.rb:59`),
/// before the deployer's own `validate_url`. Returns the URL to hand to the
/// deployer (on GVES, without its port).
pub fn check_artifact_url(
    url: Option<&str>,
    enterprise: bool,
    host_name: &str,
) -> Result<String, ArtifactUrlError> {
    let url = url.ok_or(ArtifactUrlError::Missing)?;
    let p = parse_url(url).ok_or(ArtifactUrlError::Invalid)?;
    let segments = ruby_split_slash(p.path);
    if segments.contains(&".") || segments.contains(&"..") {
        return Err(ArtifactUrlError::Invalid);
    }
    if !ends_with_artifacts_path(p.path) {
        return Err(ArtifactUrlError::Invalid);
    }
    if enterprise {
        if p.host != host_name {
            return Err(ArtifactUrlError::Invalid);
        }
        if p.port.is_some() {
            let user = p.userinfo.map(|u| format!("{u}@")).unwrap_or_default();
            return Ok(format!("{}://{user}{}{}{}", p.scheme, p.host, p.path, p.rest));
        }
        return Ok(url.to_owned());
    }
    if !p.host.ends_with(".actions.gitvaultusercontent.com") {
        return Err(ArtifactUrlError::Invalid);
    }
    if segments.len() != 8 {
        return Err(ArtifactUrlError::Invalid);
    }
    Ok(url.to_owned())
}

/// `validate_artifact_id` (`repository_pages.rb:123`) failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactIdError {
    /// GVES: "Invalid artifact id"
    Unsupported,
    /// "Unable to find artifact mathching the id" (legacy spelling).
    NotFound,
    /// Not an Actions results artifact.
    WrongType,
}

impl ArtifactIdError {
    pub fn message(&self) -> &'static str {
        match self {
            ArtifactIdError::Unsupported => "Invalid artifact id",
            ArtifactIdError::NotFound => "Unable to find artifact mathching the id",
            ArtifactIdError::WrongType => {
                "Artifact type is not supported. Artifact must be created with actions/upload-artifact@v4 or newer"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "https://pipelines.actions.gitvaultusercontent.com/e8hcMXr68SdeQnILT3aiw94658skZ5pAwFeS5OBSOdwOCCcxkx/_apis/pipelines/1/runs/1683/artifacts?artifactName=gitvault-pages&%24expand=SignedContent";

    #[test]
    fn artifact_urls() {
        assert_eq!(check_artifact_url(Some(GOOD), false, "x"), Ok(GOOD.into()));
        assert_eq!(check_artifact_url(None, false, "x"), Err(ArtifactUrlError::Missing));
        let traversal = GOOD.replace("/e8hc", "/../e8hc");
        assert_eq!(check_artifact_url(Some(&traversal), false, "x"), Err(ArtifactUrlError::Invalid));
        let host = GOOD.replace("pipelines.actions.gitvaultusercontent.com", "evil.com");
        assert_eq!(check_artifact_url(Some(&host), false, "x"), Err(ArtifactUrlError::Invalid));
        let extra = GOOD.replace("/e8hc", "/a/e8hc");
        assert_eq!(check_artifact_url(Some(&extra), false, "x"), Err(ArtifactUrlError::Invalid));
        assert_eq!(check_artifact_url(Some("not a url"), false, "x"), Err(ArtifactUrlError::Invalid));
        let gves = "https://ghe.local:8443/_services/pipelines/abc/_apis/pipelines/1/runs/1/artifacts?x=1";
        assert_eq!(
            check_artifact_url(Some(gves), true, "ghe.local"),
            Ok("https://ghe.local/_services/pipelines/abc/_apis/pipelines/1/runs/1/artifacts?x=1".into())
        );
        assert_eq!(check_artifact_url(Some(gves), true, "other"), Err(ArtifactUrlError::Invalid));
    }

    #[test]
    fn status_list() {
        let l = deployment_status_list();
        assert_eq!(l.len(), 13);
        assert_eq!(l[7], "deployment_queued_failed");
        assert!(!l.contains(&"deployment_complete_failed".to_string()));
    }
}
