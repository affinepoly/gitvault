//! Response bodies.

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::shared::time::xmlschema;
use gitvault_api::ApiConfig;
use gitvault_oauth::redirect::cgi_escape;
use gitvault_oauth::{Body, Field, OAuthAccess, OAuthClient};

/// Ordered JSON object text (serde_json here does not keep key order).
#[derive(Default)]
pub struct Obj(Vec<(String, String)>);

impl Obj {
    pub fn put(mut self, k: &str, v: impl Into<Value>) -> Self {
        self.0.push((k.to_owned(), v.into().to_string()));
        self
    }
    pub fn raw(mut self, k: &str, text: String) -> Self {
        self.0.push((k.to_owned(), text));
        self
    }
    pub fn text(&self) -> String {
        let parts: Vec<String> = self.0.iter().map(|(k, v)| format!("{}:{v}", Value::from(k.as_str()))).collect();
        format!("{{{}}}", parts.join(","))
    }
}

fn field_json(f: &Field) -> String {
    match f {
        Field::S(s) => Value::from(s.as_str()).to_string(),
        Field::N(n) => n.to_string(),
        Field::Null => "null".into(),
    }
}

fn field_text(f: &Field) -> String {
    match f {
        Field::S(s) => s.clone(),
        Field::N(n) => n.to_string(),
        Field::Null => String::new(),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Form,
    Json,
    Xml,
}

/// `respond_to` in `render_token_response` (oauth_token_response_rendering.rb:72-94):
/// html and form first (so `*/*` and no `Accept` get a form body), then
/// xml, then json.
pub fn negotiate(headers: &HeaderMap) -> Format {
    let accept = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let mut best: Option<(usize, Format)> = None;
    for (i, part) in accept.split(',').enumerate() {
        let mt = part.split(';').next().unwrap_or("").trim();
        let f = match mt {
            "text/html" | "application/x-www-form-urlencoded" | "*/*" | "" => Format::Form,
            "application/xml" | "text/xml" => Format::Xml,
            m if m == "application/json" || m.ends_with("+json") => Format::Json,
            _ => continue,
        };
        if mt.is_empty() && i > 0 {
            continue;
        }
        if best.is_none() {
            best = Some((i, f));
        }
    }
    best.map_or(Format::Form, |(_, f)| f)
}

/// `token_response` in the negotiated format.
pub fn token_response(status: u16, body: &Body, format: Format) -> Response {
    let (ct, text) = match format {
        Format::Form => {
            // `Hash#to_query`: sorted, CGI-escaped.
            let mut parts: Vec<String> =
                body.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(&field_text(v)))).collect();
            parts.sort();
            ("application/x-www-form-urlencoded", parts.join("&"))
        }
        Format::Json => {
            let parts: Vec<String> = body.iter().map(|(k, v)| format!("\"{k}\":{}", field_json(v))).collect();
            ("application/json; charset=utf-8", format!("{{{}}}", parts.join(",")))
        }
        Format::Xml => {
            // `to_xml(root: :OAuth, dasherize: false, skip_types: true, skip_instruct: true)`.
            let mut s = String::from("<OAuth>\n");
            for (k, v) in body {
                match v {
                    Field::Null => s.push_str(&format!("  <{k} nil=\"true\"/>\n")),
                    _ => s.push_str(&format!("  <{k}>{}</{k}>\n", xml_escape(&field_text(v)))),
                }
            }
            s.push_str("</OAuth>\n");
            ("application/xml; charset=utf-8", s)
        }
    };
    let mut res = (StatusCode::from_u16(status).expect("valid status"), text).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    res
}

pub fn json_text(status: StatusCode, text: String) -> Response {
    let mut res = (status, text).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

fn hex_of_hash(hashed: &str) -> Option<String> {
    gitvault_auth::format::hashed_token_hex(hashed)
}

/// `oauth_access_hash(access, user: true, token:, installation:)`
/// (app/api/serializer/user_dependency.rb:541-567) with
/// `oauth_application_hash` (:620-627).
pub fn oauth_access_hash(
    cfg: &ApiConfig,
    access: &OAuthAccess,
    client: &OAuthClient,
    token: &str,
    user: Option<Value>,
    installation: Option<Value>,
) -> String {
    let app = Obj::default().put("name", client.name.as_str()).put("url", client.url.as_str()).put("client_id", client.client_id.as_str());
    let mut o = Obj::default()
        .put("id", access.id)
        .put("url", format!("{}/authorizations/{}", cfg.api_base, access.id))
        .raw("app", app.text())
        .put("token", token)
        .put("hashed_token", access.hashed_token.as_deref().and_then(hex_of_hash))
        .put("token_last_eight", access.token_last_eight.clone())
        .put("note", Value::Null)
        .put("note_url", Value::Null)
        .put("created_at", xmlschema(access.created_at as i64))
        .put("updated_at", xmlschema(access.updated_at as i64))
        .put("scopes", access.scopes.clone())
        .put("fingerprint", Value::Null)
        .put("expires_at", access.expires_at.map(|e| xmlschema(e as i64)));
    o = o.put("user", user.unwrap_or(Value::Null));
    if let Some(i) = installation {
        o = o.put("installation", i);
    }
    o.text()
}
