//! Response bodies (`app/api/serializer/scim_dependency.rb`) and the
//! response type the handlers return.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::shared::time::xmlschema;
use gitvault_api::ApiConfig;
use gitvault_sso::group::ExternalGroup;
use gitvault_sso::identity::ExternalIdentity;
use gitvault_sso::scim::{ScimError, ScimType, CONTENT_TYPE, GROUP_SCHEMA, USER_SCHEMA};
use gitvault_sso::Json;

/// A finished response, kept as text so the audit step can read it.
#[derive(Clone, Debug)]
pub struct Out {
    pub status: u16,
    /// `None` for an empty body.
    pub body: Option<String>,
    pub scim: bool,
}

impl Out {
    pub fn scim(status: u16, body: &Json) -> Self {
        Out { status, body: Some(serde_json::to_string(body).expect("json")), scim: true }
    }

    pub fn empty(status: u16) -> Self {
        Out { status, body: None, scim: false }
    }

    pub fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).expect("valid status");
        match self.body {
            None => status.into_response(),
            Some(b) => {
                let mut res = (status, b).into_response();
                let ct = if self.scim {
                    // `deliver_raw(..., content_type: SCIM::CONTENT_TYPE)`.
                    HeaderValue::from_static("application/scim+json; charset=utf-8")
                } else {
                    HeaderValue::from_static("application/json; charset=utf-8")
                };
                debug_assert!(CONTENT_TYPE == "application/scim+json");
                res.headers_mut().insert(header::CONTENT_TYPE, ct);
                res
            }
        }
    }
}

/// Why a handler stopped early.
#[derive(Clone, Debug)]
pub enum Fail {
    /// `deliver_error!`: the ordinary REST error body.
    Api { status: u16, message: String },
    /// `deliver_scim_error!`.
    Scim(ScimError),
}

impl Fail {
    pub fn api(status: u16, message: impl Into<String>) -> Self {
        Fail::Api { status, message: message.into() }
    }

    pub fn not_found() -> Self {
        Fail::api(404, "Not Found")
    }

    pub fn scim(status: u16, scim_type: Option<ScimType>, detail: Option<String>) -> Self {
        Fail::Scim(ScimError::new(status, scim_type, detail))
    }

    pub fn resource_not_found(id: &str) -> Self {
        Fail::Scim(ScimError::not_found(id))
    }

    pub fn render(&self, cfg: &ApiConfig) -> Out {
        match self {
            Fail::Api { status, message } => {
                let mut j = Json::object();
                j.set("message", Json::str(message.as_str()));
                j.set("documentation_url", Json::str(format!("{}/rest", cfg.docs_base)));
                j.set("status", Json::str(status.to_string()));
                Out { status: *status, body: Some(serde_json::to_string(&j).expect("json")), scim: false }
            }
            Fail::Scim(e) => Out::scim(e.status, &e.to_json()),
        }
    }
}

impl From<gitvault_api::response::ApiError> for Fail {
    fn from(e: gitvault_api::response::ApiError) -> Self {
        Fail::Api { status: e.status.as_u16(), message: e.message }
    }
}

/// An ActiveSupport time: `2026-12-06T15:52:57.000Z`.
pub fn time(secs: i64) -> Json {
    let s = xmlschema(secs);
    Json::str(format!("{}.000Z", s.trim_end_matches('Z')))
}

fn meta(resource_type: &str, created: i64, updated: i64, location: String) -> Json {
    let mut m = Json::object();
    m.set("resourceType", Json::str(resource_type));
    m.set("created", time(created));
    m.set("lastModified", time(updated));
    m.set("location", Json::str(location));
    m
}

/// `identity_attributes_hash`.
fn identity_attributes(cfg: &ApiConfig, i: &ExternalIdentity, path: String, active: bool) -> Json {
    let mut a = Json::object();
    a.set("schemas", Json::Array(vec![Json::str(USER_SCHEMA)]));
    a.set("id", Json::str(i.guid.as_str()));
    a.set("active", Json::Bool(active));
    a.set("meta", meta("User", i.created_at, i.updated_at, format!("{}{path}", cfg.api_base)));
    a
}

/// `scim_identity_hash`: the stored SCIM data, then the resource fields.
pub fn org_identity(cfg: &ApiConfig, org_login: &str, i: &ExternalIdentity, destroyed: bool) -> Json {
    let path = format!("/scim/v2/organizations/{org_login}/Users/{}", i.guid);
    let mut j = i.scim.scim_as_json(true);
    j.merge(identity_attributes(cfg, i, path, !destroyed));
    j
}

/// `enterprise_scim_identity_hash` with `enterprise_idp_provisioning`:
/// `groups` from the SCIM data's `groups` values.
pub fn enterprise_identity(cfg: &ApiConfig, slug: &str, i: &ExternalIdentity, destroyed: bool) -> Json {
    let path = format!("/scim/v2/enterprises/{slug}/Users/{}", i.guid);
    let active = !destroyed && i.disabled_at.is_none() && i.deleted_at.is_none() && i.scim.active();
    let mut attrs = identity_attributes(cfg, i, path, active);
    let groups: Vec<Json> = i
        .scim
        .fetch_all("groups")
        .map(|g| {
            let mut o = Json::object();
            o.set("value", g.value.clone());
            o
        })
        .collect();
    attrs.set("groups", Json::Array(groups));
    let mut j = i.scim.scim_as_json(true);
    j.merge(attrs);
    j
}

/// A member of a group: `{value, $ref, display}`.
pub struct Member {
    pub guid: String,
    pub display: Json,
}

/// `excluded_attributes`: names, never `schemas` or `id`.
pub fn excluded(param: Option<&str>) -> Vec<String> {
    match param {
        Some(p) if !p.trim().is_empty() => p
            .split(',')
            .map(|a| a.trim().to_owned())
            .filter(|a| a != "schemas" && a != "id")
            .collect(),
        _ => Vec::new(),
    }
}

/// `enterprise_scim_group_hash`.
pub fn group(cfg: &ApiConfig, slug: &str, g: &ExternalGroup, members: &[Member], excluded: &[String]) -> Json {
    let mut j = Json::object();
    j.set("schemas", Json::Array(vec![Json::str(GROUP_SCHEMA)]));
    j.set("id", Json::str(g.guid.as_str()));
    j.set("externalId", Json::str(g.external_id.as_str()));
    j.set("displayName", Json::str(g.display_name.as_str()));
    j.set(
        "meta",
        meta("Group", g.created_at, g.updated_at, format!("{}/scim/v2/enterprises/{slug}/Groups/{}", cfg.api_base, g.guid)),
    );
    let list = members
        .iter()
        .map(|m| {
            let mut o = Json::object();
            o.set("value", Json::str(m.guid.as_str()));
            o.set("$ref", Json::str(format!("{}/scim/v2/enterprises/{slug}/Users/{}", cfg.api_base, m.guid)));
            o.set("display", m.display.clone());
            o
        })
        .collect();
    j.set("members", Json::Array(list));
    for name in excluded {
        j.remove(name);
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(time(1_700_000_000), Json::str("2023-11-14T22:13:20.000Z"));
        assert_eq!(excluded(Some("members, id,schemas")), ["members"]);
    }

    #[test]
    fn rest_error_order() {
        let cfg = ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() };
        let out = Fail::not_found().render(&cfg);
        assert_eq!(
            out.body.unwrap(),
            r#"{"message":"Not Found","documentation_url":"https://docs.test/rest","status":"404"}"#
        );
        let out = Fail::resource_not_found("x").render(&cfg);
        assert_eq!(
            out.body.unwrap(),
            r#"{"schemas":["urn:ietf:params:scim:api:messages:2.0:Error"],"status":404,"scimType":null,"detail":"Resource x not found."}"#
        );
    }
}
