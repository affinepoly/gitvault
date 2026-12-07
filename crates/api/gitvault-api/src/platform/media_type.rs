//! Media types and `Accept` negotiation.
//!
//! Ports `lib/github/pi_media_type.rb` (parsing), `app/api/media_type.rb`
//! (semantic versions, `to_http_header`), `app/api/accepted_media_types.rb`
//! (the `Accept` list), `app/api/app.rb:1633` + `helpers_dependency.rb:34`
//! (415) and `app/api/middleware/enforce_media_type.rb` (Content-Type).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

use super::{headers, Platform};
use crate::response::ApiError;

/// `ReleaseAsset::DOWNLOAD_CONTENT_TYPE`, the one non-API type a route
/// (release asset download) accepts.
const OCTET_STREAM: &str = "application/octet-stream";

/// The SARIF media type code-scanning/get-analysis also accepts.
const SARIF_JSON: &str = "application/sarif+json";

/// `Api::MediaType::V3`, the default semantic version.
pub const V3: &str = "v3";
/// `Api::MediaType::V4`, the GraphQL default.
pub const V4: &str = "v4";
/// `Api::AcceptedMediaTypes::SINATRA_DEFAULT_MEDIA_TYPE`.
const SINATRA_DEFAULT_MEDIA_TYPE: &str = "*/*";

/// `MediaType.identify_api_semantic_version` (`media_type.rb:34`).
pub fn semantic_version_for_path(path: &str) -> &'static str {
    if path == "/graphql" {
        V4
    } else {
        V3
    }
}

/// `SemanticVersions` (`media_type.rb:17`). Legacy also adds
/// `Rest::Previews.media_versions`; previews are approximated by the
/// `-preview` suffix every legacy preview name has.
fn is_semantic_version(v: &str) -> bool {
    matches!(v, "beta" | "v4" | "v3") || v.ends_with("-preview")
}

/// A parsed media type (`GitVault::PiMediaType` + `Api::MediaType`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaType {
    raw: String,
    pub main_type: String,
    pub sub_type: String,
    pub suffix: String,
    pub vendor: String,
    vnd_version: Option<String>,
    params: Vec<(String, Option<String>)>,
    pub api_semantic_version: String,
    /// Insertion-ordered set, like the legacy `Set`.
    pub api_params: Vec<String>,
}

impl MediaType {
    pub fn new(raw: &str, implicit_version: &str) -> Self {
        let mut pieces = raw.split(';');
        let first = pieces.next().unwrap_or("").trim();
        let mut types = first.split('/');
        let main_type = types.next().unwrap_or("").to_owned();
        let mut sub_type = types.next().unwrap_or("").to_owned();
        // `@sub_type.sub(/\+(.+)\z/)`: the leftmost `+` with something after it.
        let mut suffix = String::new();
        if let Some(i) = sub_type.find('+') {
            if i + 1 < sub_type.len() {
                suffix = sub_type[i + 1..].to_owned();
                sub_type.truncate(i);
            }
        }
        // `/vnd\.([^\.]+)(?:\.(.*))?/`, unanchored.
        let mut vendor = String::new();
        let mut vnd_version = None;
        if let Some(i) = sub_type.find("vnd.") {
            let rest = &sub_type[i + 4..];
            let end = rest.find('.').unwrap_or(rest.len());
            if end > 0 {
                vendor = rest[..end].to_owned();
                if end < rest.len() {
                    vnd_version = Some(rest[end + 1..].to_owned());
                }
            }
        }
        let params = pieces
            .map(|pair| {
                let mut kv = pair.trim().split('=');
                (
                    kv.next().unwrap_or("").to_owned(),
                    kv.next().map(str::to_owned),
                )
            })
            .collect();
        let mut m = Self {
            raw: raw.to_owned(),
            main_type,
            sub_type,
            suffix,
            vendor,
            vnd_version,
            params,
            api_semantic_version: implicit_version.to_owned(),
            api_params: Vec::new(),
        };
        m.parse_api_options();
        m
    }

    /// `MediaType.semantic_default`.
    pub fn semantic_default(version: &str) -> Self {
        Self::new(&format!("application/vnd.gitvault.{version}+json"), version)
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// `PiMediaType#version`: the `vnd.x.VERSION` part, else `version=` param.
    pub fn version(&self) -> Option<&str> {
        self.vnd_version.as_deref().or_else(|| {
            self.params
                .iter()
                .find(|(k, _)| k == "version")
                .and_then(|(_, v)| v.as_deref())
        })
    }

    fn parse_api_options(&mut self) {
        let Some(version) = self.version().map(str::to_owned) else {
            return;
        };
        let mut pieces = version.split('.').peekable();
        if let Some(first) = pieces.peek() {
            if is_semantic_version(first) {
                self.api_semantic_version = (*first).to_owned();
                pieces.next();
            }
        }
        for p in pieces {
            self.add_param(p.to_owned());
        }
    }

    fn add_param(&mut self, p: String) {
        if !self.api_params.contains(&p) {
            self.api_params.push(p);
        }
    }

    /// `MediaType#api?` (`media_type.rb:43`).
    pub fn is_api(&self) -> bool {
        let s = self.raw.to_ascii_lowercase();
        let json_like = ["application/", "text/", "*/"].iter().any(|main| {
            ["json", "*"]
                .iter()
                .any(|sub| s.contains(&format!("{main}{sub}")))
        });
        json_like || self.vendor.to_ascii_lowercase().starts_with("gitvault")
    }

    pub fn is_preview(&self) -> bool {
        self.api_semantic_version.ends_with("-preview")
    }

    /// `MediaType#to_http_header` (`media_type.rb:113`).
    pub fn to_http_header(&self) -> String {
        if !self.is_api() {
            return "unknown".to_owned();
        }
        let mut h = format!("gitvault.{}", self.api_semantic_version);
        if !self.api_params.is_empty() {
            h.push_str(&format!("; param={}", self.api_params.join(".")));
        }
        if !self.suffix.is_empty() {
            h.push_str(&format!("; format={}", self.suffix));
        }
        h
    }
}

/// The `Accept` list (`accepted_media_types.rb`).
#[derive(Clone, Debug)]
pub struct AcceptedMediaTypes {
    pub raw: Vec<String>,
    pub types: Vec<MediaType>,
}

impl AcceptedMediaTypes {
    /// `AcceptedMediaTypes.new(accept, path)` and `api_media_types` (line 300).
    pub fn parse(accept: &str, path: &str) -> Self {
        let implicit = semantic_version_for_path(path);
        let raw: Vec<String> = if accept.is_empty() {
            Vec::new()
        } else {
            accept.split(',').map(str::to_owned).collect()
        };
        // `.uniq.sort` on the unstripped strings, as legacy does.
        let mut sorted = raw.clone();
        sorted.sort();
        sorted.dedup();
        let mut types: Vec<MediaType> = Vec::new();
        for s in &sorted {
            let parsed = MediaType::new(s.trim(), implicit);
            if types.is_empty()
                || parsed.is_preview()
                || (parsed.is_api() && !types.iter().any(MediaType::is_api))
            {
                types.push(parsed);
            } else if let Some(last) = types.last_mut() {
                // "merge API params into last media type, per RFC"
                for p in parsed.api_params {
                    last.add_param(p);
                }
            }
        }
        let joined: Vec<&str> = types.iter().map(MediaType::as_str).collect();
        if types.is_empty() || joined.join(",") == SINATRA_DEFAULT_MEDIA_TYPE {
            types = vec![MediaType::semantic_default(implicit)];
        }
        Self { raw, types }
    }

    /// `acceptable?`.
    pub fn acceptable(&self) -> bool {
        self.types.iter().any(MediaType::is_api)
    }

    /// Whether a release asset download may skip the 415.
    ///
    /// Legacy `repository_releases.rb` overrides
    /// `ensure_acceptable_media_types!` to run in `control_access`, after
    /// `allow_media ReleaseAsset::DOWNLOAD_CONTENT_TYPE` (RR:322) added
    /// `application/octet-stream` to the acceptable types of
    /// repos/get-release-asset. The handler then serves the bytes.
    ///
    /// # Parameters:
    /// - `method`: the request method.
    /// - `path`: the request path.
    ///
    /// # Returns
    /// True for a GET or HEAD on `/repos/{owner}/{repo}/releases/assets/{id}`
    /// or `/repositories/{id}/releases/assets/{id}` whose Accept names
    /// `application/octet-stream`.
    pub fn allows_asset_download(&self, method: &axum::http::Method, path: &str) -> bool {
        if method != axum::http::Method::GET && method != axum::http::Method::HEAD {
            return false;
        }
        let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
        let asset_route = match segs.as_slice() {
            ["repos", _, _, "releases", "assets", id] | ["repositories", _, "releases", "assets", id] => !id.is_empty(),
            _ => false,
        };
        asset_route
            && self
                .raw
                .iter()
                .flat_map(|v| v.split(','))
                .any(|m| m.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case(OCTET_STREAM))
    }

    /// Whether a code scanning analysis SARIF download may skip the 415.
    ///
    /// Legacy `repository_code_scanning.rb:246` runs
    /// `allow_media("application/sarif+json")` for code-scanning/get-analysis,
    /// so `unacceptable_media_types?` finds the type acceptable there. The
    /// handler then serves the analysis's SARIF.
    ///
    /// # Parameters:
    /// - `method`: the request method.
    /// - `path`: the request path.
    ///
    /// # Returns
    /// True for a GET or HEAD on
    /// `/repos/{owner}/{repo}/code-scanning/analyses/{id}` or
    /// `/repositories/{id}/code-scanning/analyses/{id}` whose Accept names
    /// `application/sarif+json`.
    pub fn allows_sarif_download(&self, method: &axum::http::Method, path: &str) -> bool {
        if method != axum::http::Method::GET && method != axum::http::Method::HEAD {
            return false;
        }
        let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
        let analysis_route = match segs.as_slice() {
            ["repos", _, _, "code-scanning", "analyses", id] | ["repositories", _, "code-scanning", "analyses", id] => !id.is_empty(),
            _ => false,
        };
        analysis_route
            && self
                .raw
                .iter()
                .flat_map(|v| v.split(','))
                .any(|m| m.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case(SARIF_JSON))
    }

    /// `to_http_header`, the `X-GitVault-Media-Type` value.
    pub fn to_http_header(&self) -> String {
        self.types
            .iter()
            .map(MediaType::to_http_header)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `api_param?`, such as the `raw` in `vnd.gitvault.v3.raw+json`.
    pub fn api_param(&self, p: &str) -> bool {
        self.types
            .iter()
            .any(|m| m.api_params.iter().any(|x| x == p))
    }
}

/// `ensure_acceptable_media_types!` (415) and the `x-gitvault-media-type`
/// response header (`delivery_dependency.rb:179`). Inserts
/// [`AcceptedMediaTypes`] as a request extension for handlers.
pub async fn negotiate(State(p): State<Arc<Platform>>, mut req: Request, next: Next) -> Response {
    let accept = req
        .headers()
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(",");
    let medias = AcceptedMediaTypes::parse(&accept, req.uri().path());
    let media_header = HeaderValue::from_str(&medias.to_http_header()).ok();

    if !medias.acceptable()
        && !medias.allows_asset_download(req.method(), req.uri().path())
        && !medias.allows_sarif_download(req.method(), req.uri().path())
    {
        // Legacy has no API media type to report here; the 415 body is the
        // only signal.
        let entries: Vec<&str> = medias.raw.iter().map(|s| s.trim()).collect();
        let mut e = ApiError::new(
            415,
            format!(
                "Unsupported 'Accept' header: '{}'. Must accept 'application/json'.",
                entries.join(", ")
            ),
        );
        e.documentation_path = Some("/v3/media");
        return e.render(&p.config);
    }

    req.extensions_mut().insert(medias);
    let mut res = next.run(req).await;
    if let Some(v) = media_header {
        res.headers_mut().insert(headers::MEDIA_TYPE, v);
    }
    res
}

/// `Api::Middleware::EnforceMediaType#call`: form encodings and a missing
/// Content-Type become the default GitVault media type. The parsed type is
/// inserted as a [`MediaType`] extension.
pub async fn enforce_content_type(mut req: Request, next: Next) -> Response {
    let version = semantic_version_for_path(req.uri().path());
    let ctype = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|c| !c.to_ascii_lowercase().contains("form") && !c.trim().is_empty())
        .map(str::to_owned);
    let media = match ctype {
        Some(c) => MediaType::new(&c, version),
        None => MediaType::semantic_default(version),
    };
    if let Ok(v) = HeaderValue::from_str(media.as_str()) {
        req.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    req.extensions_mut().insert(media);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octet_stream_is_acceptable_only_for_release_asset_downloads() {
        use axum::http::Method;
        let a = AcceptedMediaTypes::parse("application/octet-stream", "/x");
        assert!(!a.acceptable());
        assert!(a.allows_asset_download(&Method::GET, "/repos/o/r/releases/assets/7"));
        assert!(a.allows_asset_download(&Method::GET, "/repositories/3/releases/assets/7"));
        assert!(!a.allows_asset_download(&Method::GET, "/repos/o/r/releases/7"));
        assert!(!a.allows_asset_download(&Method::DELETE, "/repos/o/r/releases/assets/7"));
        let json = AcceptedMediaTypes::parse("text/html", "/x");
        assert!(!json.allows_asset_download(&Method::GET, "/repos/o/r/releases/assets/7"));
    }

    #[test]
    fn sarif_is_acceptable_only_for_analysis_downloads() {
        use axum::http::Method;
        let a = AcceptedMediaTypes::parse("application/sarif+json", "/x");
        assert!(!a.acceptable());
        assert!(a.allows_sarif_download(&Method::GET, "/repos/o/r/code-scanning/analyses/3"));
        assert!(a.allows_sarif_download(&Method::GET, "/repositories/1/code-scanning/analyses/3"));
        assert!(!a.allows_sarif_download(&Method::GET, "/repos/o/r/code-scanning/analyses"));
        assert!(!a.allows_sarif_download(&Method::GET, "/repos/o/r/code-scanning/alerts/3"));
        assert!(!a.allows_sarif_download(&Method::DELETE, "/repos/o/r/code-scanning/analyses/3"));
        let html = AcceptedMediaTypes::parse("text/html", "/x");
        assert!(!html.allows_sarif_download(&Method::GET, "/repos/o/r/code-scanning/analyses/3"));
    }

    #[test]
    fn parses_vendor_types() {
        let m = MediaType::new("application/vnd.gitvault.v3.raw+json", V3);
        assert_eq!(m.vendor, "gitvault");
        assert_eq!(m.suffix, "json");
        assert_eq!(m.api_semantic_version, "v3");
        assert_eq!(m.api_params, vec!["raw"]);
        assert_eq!(m.to_http_header(), "gitvault.v3; param=raw; format=json");
    }

    #[test]
    fn default_header() {
        let a = AcceptedMediaTypes::parse("", "/x");
        assert_eq!(a.to_http_header(), "gitvault.v3; format=json");
        let a = AcceptedMediaTypes::parse("*/*", "/x");
        assert_eq!(a.to_http_header(), "gitvault.v3; format=json");
        let a = AcceptedMediaTypes::parse("application/json", "/x");
        assert_eq!(a.to_http_header(), "gitvault.v3");
        let a = AcceptedMediaTypes::parse("", "/graphql");
        assert_eq!(a.to_http_header(), "gitvault.v4; format=json");
    }

    #[test]
    fn merges_params_and_flags_unacceptable() {
        let a = AcceptedMediaTypes::parse(
            "application/vnd.gitvault.v3+json, application/vnd.gitvault.raw",
            "/x",
        );
        assert!(a.api_param("raw"));
        assert!(!AcceptedMediaTypes::parse("text/html", "/x").acceptable());
    }
}
