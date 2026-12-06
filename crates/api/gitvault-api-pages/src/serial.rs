//! Response bodies: `page_hash`, `page_build_hash`, `pages_health_check_hash`
//! (`app/api/serializer/repositories_dependency.rb:1452-1544`),
//! `pages_deployment_hash` and `pages_deployment_status_hash`
//! (`app/api/serializer/pages_dependency.rb`), and errors.

use axum::http::StatusCode;
use axum::response::Response;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::shared::time::{iso_date, xmlschema};
use gitvault_api::ApiConfig;
use gitvault_core::ports::RepoInfo;
use gitvault_pages::build::PageBuild;
use gitvault_pages::certificate::Certificate;
use gitvault_pages::health::{DomainHealth, HealthReport};
use gitvault_pages::policy::PagesError;
use gitvault_pages::protected_domain::ProtectedDomain;
use gitvault_pages::site::Page;

/// A JSON object that keeps its key order (serde_json's map sorts keys).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obj(pub Vec<(String, Json)>);

/// A JSON value whose objects keep their key order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    V(Value),
    O(Obj),
    A(Vec<Json>),
}

impl Obj {
    pub fn put(mut self, k: &str, v: impl Into<Json>) -> Self {
        self.0.push((k.to_owned(), v.into()));
        self
    }
}

impl<T: Into<Value>> From<T> for Json {
    fn from(v: T) -> Self {
        Json::V(v.into())
    }
}

impl From<Obj> for Json {
    fn from(o: Obj) -> Self {
        Json::O(o)
    }
}

impl Serialize for Obj {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::V(v) => v.serialize(s),
            Json::O(o) => o.serialize(s),
            Json::A(a) => a.serialize(s),
        }
    }
}

fn opt_str(s: Option<&str>) -> Json {
    s.map_or(Json::V(Value::Null), |s| Json::V(Value::String(s.to_owned())))
}

fn opt_bool(b: Option<bool>) -> Json {
    b.map_or(Json::V(Value::Null), |b| Json::V(Value::Bool(b)))
}

// ------------------------------------------------------------------ errors

/// `deliver_error_data` (`app/api/app/error_dependency.rb`): message, errors
/// (when given), documentation_url, status.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<Json>>,
}

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None }
    }

    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }

    pub fn not_found() -> Self {
        Self::status(404)
    }

    pub fn server() -> Self {
        Self::status(500)
    }

    /// `deliver_openapi_validation_error!` (`input_dependency.rb:287`).
    pub fn invalid(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }

    pub fn with_errors(mut self, errors: Vec<Json>) -> Self {
        self.errors = Some(errors);
        self
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let mut body = Obj::default().put("message", self.message.as_str());
        if let Some(e) = &self.errors {
            body = body.put("errors", Json::A(e.clone()));
        }
        body = body.put("documentation_url", format!("{}/rest", cfg.docs_base)).put("status", self.status.to_string());
        json_response(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::new(e.status.as_u16(), e.message)
    }
}

impl From<PagesError> for Fail {
    fn from(e: PagesError) -> Self {
        let status = e.status();
        let f = match e.message() {
            Some(m) => Fail::new(status, m),
            None => Fail::status(status),
        };
        match e {
            PagesError::InvalidCname(msg) => f.with_errors(vec![Json::from(msg)]),
            _ => f,
        }
    }
}

/// `Api::Serializer#validation_errors` (`app/api/serializer.rb:250`) for a
/// `Page`'s custom model errors.
pub fn page_validation_errors(errs: &[(&str, &str)]) -> Vec<Json> {
    errs.iter()
        .map(|(field, message)| {
            Json::O(
                Obj::default()
                    .put("resource", "Page")
                    .put("code", "custom")
                    .put("field", *field)
                    .put("message", format!("{field} {message}")),
            )
        })
        .collect()
}

// ------------------------------------------------------------------ bodies

/// `url("/repos/#{repo_path}...")`.
pub fn repo_url(cfg: &ApiConfig, repo: &RepoInfo, suffix: &str) -> String {
    format!("{}{}{}", cfg.api_base, legacy_encode(&format!("/repos/{}/{}", repo.owner_login, repo.name)), suffix)
}

/// What `page_hash` reads besides the page.
pub struct PageView<'a> {
    pub source_branch: String,
    pub html_url: String,
    pub enterprise: bool,
    pub protected_domain: Option<&'a ProtectedDomain>,
    /// `Some` when the `pages_health_check` flag is on.
    pub https: Option<HttpsView<'a>>,
}

pub struct HttpsView<'a> {
    pub certificate: Option<&'a Certificate>,
}

/// `page_hash` (`repositories_dependency.rb:1452`).
pub fn page_hash(cfg: &ApiConfig, repo: &RepoInfo, page: &Page, v: &PageView<'_>) -> Obj {
    let mut h = Obj::default()
        .put("url", repo_url(cfg, repo, "/pages"))
        .put("status", opt_str(page.status.map(|s| s.as_str())))
        .put("cname", opt_str(page.cname.as_deref()))
        .put("custom_404", page.four_oh_four)
        .put("html_url", v.html_url.as_str())
        .put("build_type", page.build_type.as_str())
        .put(
            "source",
            Obj::default().put("branch", v.source_branch.as_str()).put("path", page.source_dir()),
        )
        .put("public", page.public);
    if !v.enterprise {
        let state = v.protected_domain.map(|d| d.state.as_str());
        let pending_at = v
            .protected_domain
            .filter(|d| d.state == gitvault_pages::protected_domain::DomainState::Pending)
            .and_then(|d| d.unverified_at);
        h = h
            .put("protected_domain_state", opt_str(state))
            .put("pending_domain_unverified_at", opt_str(pending_at.map(xmlschema).as_deref()));
    }
    if let Some(https) = &v.https {
        if let Some(cert) = https.certificate {
            let domains: Vec<Value> = cert.domains().into_iter().map(Value::String).collect();
            let mut c = Obj::default()
                .put("state", cert.state.as_str())
                .put("description", cert.state.description())
                .put("domains", Value::Array(domains));
            if let Some(e) = cert.expires_at {
                c = c.put("expires_at", iso_date(e.max(0) as u64));
            }
            h = h.put("https_certificate", c);
        }
        h = h.put("https_enforced", page.https_redirect);
    }
    h
}

/// `page_build_hash` (`repositories_dependency.rb:1495`). `pusher` is
/// `user_hash(build.pusher)`.
pub fn build_hash(cfg: &ApiConfig, repo: &RepoInfo, b: &PageBuild, pusher: Value) -> Obj {
    Obj::default()
        .put("url", repo_url(cfg, repo, &format!("/pages/builds/{}", b.id)))
        .put("status", b.status.as_str())
        .put("error", Obj::default().put("message", opt_str(b.error.as_deref())))
        .put("pusher", pusher)
        .put("commit", opt_str(b.commit.as_deref()))
        .put("duration", b.duration)
        .put("created_at", xmlschema(b.created_at))
        .put("updated_at", xmlschema(b.updated_at))
}

fn domain_hash(d: Option<&DomainHealth>) -> Json {
    let Some(d) = d else { return Json::V(Value::Null) };
    Json::O(
        Obj::default()
            .put("host", opt_str(d.host.as_deref()))
            .put("uri", opt_str(d.uri.as_deref()))
            .put("nameservers", opt_str(d.nameservers.as_deref()))
            .put("dns_resolves", opt_bool(d.dns_resolves))
            .put("is_proxied", opt_bool(d.is_proxied))
            .put("is_cloudflare_ip", opt_bool(d.is_cloudflare_ip))
            .put("is_fastly_ip", opt_bool(d.is_fastly_ip))
            .put("is_old_ip_address", opt_bool(d.is_old_ip_address))
            .put("is_a_record", opt_bool(d.is_a_record))
            .put("has_cname_record", opt_bool(d.has_cname_record))
            .put("has_mx_records_present", opt_bool(d.has_mx_records_present))
            .put("is_valid_domain", opt_bool(d.is_valid_domain))
            .put("is_apex_domain", opt_bool(d.is_apex_domain))
            .put("should_be_a_record", opt_bool(d.should_be_a_record))
            .put("is_cname_to_gitvault_user_domain", opt_bool(d.is_cname_to_gitvault_user_domain))
            .put("is_cname_to_pages_dot_gitvault_dot_com", opt_bool(d.is_cname_to_pages_dot_gitvault_dot_com))
            .put("is_cname_to_fastly", opt_bool(d.is_cname_to_fastly))
            .put("is_pointed_to_gitvault_pages_ip", opt_bool(d.is_pointed_to_gitvault_pages_ip))
            .put("is_non_gitvault_pages_ip_present", opt_bool(d.is_non_gitvault_pages_ip_present))
            .put("is_pages_domain", opt_bool(d.is_pages_domain))
            .put("is_served_by_pages", opt_bool(d.is_served_by_pages))
            .put("is_valid", opt_bool(d.is_valid))
            .put("reason", opt_str(d.reason.as_deref()))
            .put("responds_to_https", opt_bool(d.responds_to_https))
            .put("enforces_https", opt_bool(d.enforces_https))
            .put("https_error", opt_str(d.https_error.as_deref()))
            .put("is_https_eligible", opt_bool(d.is_https_eligible))
            .put("caa_error", opt_str(d.caa_error.as_deref())),
    )
}

/// `pages_health_check_hash` (`repositories_dependency.rb:1510`).
pub fn health_hash(r: &HealthReport) -> Obj {
    Obj::default().put("domain", domain_hash(r.domain.as_ref())).put("alt_domain", domain_hash(r.alt_domain.as_ref()))
}

/// `pages_deployment_hash` (`pages_dependency.rb:5`). The id is the
/// numeric deployment id with deployment id tracking, otherwise the build
/// version string.
pub fn deployment_hash(cfg: &ApiConfig, repo: &RepoInfo, id: Value, page_url: &str, preview_url: &str) -> Obj {
    let id_text = match &id {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    Obj::default()
        .put("id", id)
        .put("page_url", page_url)
        .put("status_url", repo_url(cfg, repo, &format!("/pages/deployment/status/{id_text}")))
        .put("preview_url", preview_url)
}

/// `pages_deployment_status_hash` (`pages_dependency.rb:15`).
pub fn deployment_status_hash(status: &str) -> Obj {
    Obj::default().put("status", status)
}
