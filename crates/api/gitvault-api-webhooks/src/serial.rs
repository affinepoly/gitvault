//! Response bodies: hook hashes (`app/api/serializer/hooks_dependency.rb`),
//! masked config (`hook.rb:292`), deliveries (Hookshot's body, passed through
//! by `repository_hooks.rb:301,330`) and errors.

use axum::http::StatusCode;
use axum::response::Response;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::ApiConfig;
use gitvault_core::ports::RepoInfo;
use gitvault_webhooks::delivery::{status_code_to_label, StatusLabel};
use gitvault_webhooks::hook::{Hook, HookError, HookName, VALID_CONFIG_ATTRIBUTE_NAMES};

use crate::{Delivery, StoredHook};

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
        self.set(k, v);
        self
    }
    /// Ruby `Hash#[]=`: replaces in place, or appends.
    pub fn set(&mut self, k: &str, v: impl Into<Json>) {
        let v = v.into();
        match self.0.iter_mut().find(|(ek, _)| ek == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_owned(), v)),
        }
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

// ------------------------------------------------------------------ errors

/// `deliver_error_data` (`app/api/app/error_dependency.rb:62-112`): message,
/// errors (when given), documentation_url, status.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<Obj>>,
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
        Self::new(500, "Something went wrong.")
    }
    /// `deliver_schema_validation_error!` (`error_dependency.rb:176`).
    pub fn invalid(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }
    /// 422 "Validation Failed" with model errors.
    pub fn validation(errors: Vec<Obj>) -> Self {
        Self { errors: Some(errors), ..Self::status(422) }
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let mut body = Obj::default().put("message", self.message.as_str());
        if let Some(e) = &self.errors {
            body.set("errors", Json::A(e.iter().cloned().map(Json::O).collect()));
        }
        body.set("documentation_url", format!("{}/rest", cfg.docs_base));
        body.set("status", self.status.to_string());
        json_response(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::new(e.status.as_u16(), e.message)
    }
}

/// `Api::Serializer#validation_errors` (`app/api/serializer.rb:250-286`)
/// for a `Hook`'s errors, with `ERROR_MAP` (`error_dependency.rb:11`).
pub fn validation_errors(errs: &[HookError]) -> Vec<Obj> {
    errs.iter()
        .map(|e| {
            let o = Obj::default().put("resource", "Hook");
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            match code {
                Some(c) => o.put("code", c).put("field", e.field),
                None if e.field == "base" => o.put("code", "custom").put("message", e.message.as_str()),
                None => o
                    .put("code", "custom")
                    .put("field", e.field)
                    .put("message", format!("{} {}", e.field, e.message)),
            }
        })
        .collect()
}

// ------------------------------------------------------------------- hooks

/// `Hook#masked_config` (`hook.rb:292-308`): the secret becomes `********`,
/// `insecure_ssl` and `content_type` are always present (defaults `"0"` and
/// `"form"`, `hook.rb:347-353`), unknown keys are dropped. Keys come out in
/// name order (the store keeps no insertion order).
pub fn masked_config(hook: &Hook) -> Obj {
    let mut o = Obj::default();
    for (k, v) in &hook.config {
        if !VALID_CONFIG_ATTRIBUTE_NAMES.contains(&k.as_str()) {
            continue;
        }
        if k == "secret" {
            o.set(k, "********");
        } else {
            o.set(k, v.as_str());
        }
    }
    let insecure = hook.config.get("insecure_ssl").map_or("0", String::as_str).to_owned();
    let content_type = hook.config.get("content_type").map_or("form", String::as_str).to_owned();
    o.set("insecure_ssl", insecure);
    o.set("content_type", content_type);
    o.0.sort_by(|a, b| a.0.cmp(&b.0));
    o
}

/// `simple_hook_hash` (`hooks_dependency.rb:16`).
fn simple_hook_hash(h: &StoredHook) -> Obj {
    Obj::default()
        .put("type", h.hook.target.kind.legacy_type())
        .put("id", h.id())
        .put("name", h.hook.name.as_str())
        .put("active", h.hook.active)
        .put("events", h.hook.events.clone())
        .put("config", masked_config(&h.hook))
        .put("updated_at", xmlschema(h.updated_at))
        .put("created_at", xmlschema(h.created_at))
}

fn ws_url(h: &StoredHook, forwarder: &str, o: &mut Obj) {
    if h.hook.kind() == Some(HookName::Cli) {
        o.set("ws_url", format!("{forwarder}/forward?hook_id={}", h.id()));
    }
}

/// `repo_hook_hash` (`hooks_dependency.rb:58-83`).
pub fn repo_hook_hash(cfg: &ApiConfig, forwarder: &str, repo: &RepoInfo, h: &StoredHook) -> Obj {
    let base = format!(
        "{}/repos/{}/hooks/{}",
        cfg.api_base,
        legacy_encode(&format!("{}/{}", repo.owner_login, repo.name)),
        h.id()
    );
    let label = status_code_to_label(h.last_status.unwrap_or(0)).map(label_str);
    let mut o = simple_hook_hash(h)
        .put("url", base.as_str())
        .put("test_url", format!("{base}/test"))
        .put("ping_url", format!("{base}/pings"))
        .put("deliveries_url", format!("{base}/deliveries"))
        .put(
            "last_response",
            Obj::default()
                .put("code", h.last_status)
                .put("status", label)
                .put("message", h.last_status_message.clone()),
        );
    ws_url(h, forwarder, &mut o);
    o
}

/// `org_hook_hash` (`hooks_dependency.rb:91-108`). `type` keeps its first
/// position: `Hash#update` replaces in place.
pub fn org_hook_hash(cfg: &ApiConfig, forwarder: &str, org_login: &str, h: &StoredHook) -> Obj {
    let base = format!("{}/orgs/{}/hooks/{}", cfg.api_base, org_login, h.id());
    let mut o = simple_hook_hash(h)
        .put("url", base.as_str())
        .put("ping_url", format!("{base}/pings"))
        .put("deliveries_url", format!("{base}/deliveries"));
    ws_url(h, forwarder, &mut o);
    o.set("type", "Organization");
    o
}

/// `Hookshot::Delivery.status_code_to_label` symbols.
fn label_str(l: StatusLabel) -> &'static str {
    match l {
        StatusLabel::Unused => "unused",
        StatusLabel::Active => "active",
        StatusLabel::Missing => "missing",
        StatusLabel::Misconfigured => "misconfigured",
        StatusLabel::HookshotError => "hookshot_error",
        StatusLabel::ConnectionError => "connection_error",
        StatusLabel::ExternalServiceOffline => "external_service_offline",
        StatusLabel::Timeout => "timeout",
    }
}

// -------------------------------------------------------------- deliveries

fn headers_obj(h: &[(String, String)]) -> Obj {
    let mut o = Obj::default();
    for (k, v) in h {
        o.set(k, v.as_str());
    }
    o
}

/// One item of the deliveries list (`components/schemas/hook-delivery-item.yaml`).
pub fn delivery_item(d: &Delivery) -> Obj {
    delivery_head(d).put("throttled_at", d.throttled_at.map(xmlschema))
}

fn delivery_head(d: &Delivery) -> Obj {
    Obj::default()
        .put("id", d.id)
        .put("guid", d.guid.as_str())
        .put("delivered_at", xmlschema(d.delivered_at))
        .put("redelivery", d.redelivery)
        .put("duration", d.duration)
        .put("status", d.status.as_str())
        .put("status_code", d.status_code)
        .put("event", d.event.as_str())
        .put("action", d.action.clone())
        .put("installation_id", d.installation_id)
        .put("repository_id", d.repository_id)
}

/// A single delivery with request and response (`hook-delivery.yaml`); the
/// `include_payload` keys legacy deletes are never added.
pub fn delivery_full(d: &Delivery) -> Obj {
    delivery_head(d)
        .put("url", d.url.as_str())
        .put("throttled_at", d.throttled_at.map(xmlschema))
        .put(
            "request",
            Obj::default().put("headers", headers_obj(&d.request_headers)).put("payload", d.request_payload.clone()),
        )
        .put(
            "response",
            Obj::default()
                .put("headers", headers_obj(&d.response_headers))
                .put("payload", d.response_payload.clone()),
        )
}
