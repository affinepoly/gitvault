//! One web request: its parameters, cookies, client address, session and
//! CSRF checks; and [`Reply`], the JSON responses with their cookies.
//!
//! CSRF: every state-changing request must carry a token, in the
//! `authenticity_token` parameter or the `Scoped-CSRF-Token` header
//! (legacy; `X-CSRF-Token` is not accepted). Signed in, the token is
//! derived from the session key and both session cookies must match;
//! signed out, it is derived from the `gv_csrf` cookie. Requests a browser
//! marks `Sec-Fetch-Site: cross-site` are refused outright.

use std::collections::HashMap;

use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use gitvault_core::StorageError;
use gitvault_signin::secret::SecretToken;
use gitvault_signin::{ClientInfo, CurrentSession, SignInPorts, SignInService};

use crate::cookies::{CookieNames, RequestCookies};
use crate::WebConfig;

/// The CSRF header name (legacy `Scoped-CSRF-Token`).
pub const CSRF_HEADER: &str = "scoped-csrf-token";

/// Derives CSRF tokens.
#[derive(Clone, Copy, Debug, Default)]
pub struct CsrfToken;

impl CsrfToken {
    /// The token of a signed-in session.
    ///
    /// # Parameters:
    /// - `session_key`: the session cookie value.
    ///
    /// # Returns
    /// The token; it changes whenever the session is re-keyed.
    pub fn for_session(session_key: &str) -> String {
        SecretToken::derive(&[b"gitvault-csrf-session", session_key.as_bytes()])
    }

    /// The token of a signed-out browser.
    ///
    /// # Parameters:
    /// - `secret`: the `gv_csrf` cookie value.
    ///
    /// # Returns
    /// The token.
    pub fn for_anonymous(secret: &str) -> String {
        SecretToken::derive(&[b"gitvault-csrf-anonymous", secret.as_bytes()])
    }
}

/// A parsed web request.
pub struct WebRequest {
    /// The request method.
    pub method: Method,
    /// The request headers.
    pub headers: HeaderMap,
    /// The parsed cookies.
    pub cookies: RequestCookies,
    /// Query and body parameters (the body wins).
    pub params: HashMap<String, String>,
    /// The client address and user agent.
    pub client: ClientInfo,
    /// The cookie names of this deployment.
    pub names: CookieNames,
}

impl WebRequest {
    /// Parses a request: form or JSON body parameters (body wins over the
    /// query), cookies and the client address.
    ///
    /// # Parameters:
    /// - `config`: the web settings.
    /// - `method`: the request method.
    /// - `headers`: the request headers.
    /// - `query`: the raw query string.
    /// - `body`: the raw body.
    /// - `peer_ip`: the connection's address, when known.
    ///
    /// # Returns
    /// The request.
    pub fn parse(config: &WebConfig, method: Method, headers: HeaderMap, query: Option<&str>, body: &[u8], peer_ip: Option<String>) -> Self {
        let mut params: HashMap<String, String> =
            form_urlencoded::parse(query.unwrap_or("").as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let ctype = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if ctype == "application/json" {
            if let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(body) {
                for (k, v) in m {
                    let s = match v {
                        Value::String(s) => s,
                        Value::Null => String::new(),
                        other => other.to_string(),
                    };
                    params.insert(k, s);
                }
            }
        } else if ctype == "application/x-www-form-urlencoded" {
            for (k, v) in form_urlencoded::parse(body) {
                params.insert(k.into_owned(), v.into_owned());
            }
        }
        let ip = config
            .trust_client_ip_header
            .then(|| headers.get("x-client-ip").and_then(|v| v.to_str().ok()).map(|s| s.trim().to_owned()))
            .flatten()
            .filter(|s| !s.is_empty())
            .or(peer_ip)
            .unwrap_or_else(|| "unknown".into());
        let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
        let client = ClientInfo::new(ip, ua);
        let cookies = RequestCookies::parse(&headers);
        Self { method, headers, cookies, params, client, names: CookieNames::for_mode(config.secure_cookies) }
    }

    /// A parameter, empty when missing.
    ///
    /// # Parameters:
    /// - `name`: the parameter name.
    ///
    /// # Returns
    /// The value.
    pub fn param(&self, name: &str) -> &str {
        self.params.get(name).map_or("", String::as_str)
    }

    /// The session cookie value.
    ///
    /// # Returns
    /// The key, if sent.
    pub fn session_key(&self) -> Option<&str> {
        self.cookies.get(self.names.session)
    }

    /// The live session behind the cookie.
    ///
    /// # Parameters:
    /// - `service`: the sign-in service.
    ///
    /// # Returns
    /// The session and account, if signed in.
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn current<P: SignInPorts>(&self, service: &SignInService<P>) -> Result<Option<CurrentSession>, StorageError> {
        match self.session_key() {
            Some(key) => service.authenticate(key, &self.client.ip).await,
            None => Ok(None),
        }
    }

    /// Whether the browser marked the request as coming from another site.
    ///
    /// # Returns
    /// `true` for `Sec-Fetch-Site: cross-site`.
    pub fn cross_site(&self) -> bool {
        self.headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("cross-site"))
    }

    /// The submitted CSRF token: the header, else the form field.
    ///
    /// # Returns
    /// The token, empty when missing.
    pub fn submitted_csrf(&self) -> String {
        self.headers
            .get(CSRF_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .unwrap_or_else(|| self.param("authenticity_token").to_owned())
    }

    /// The CSRF token this browser should send next.
    ///
    /// # Parameters:
    /// - `signed_in`: the request has a live session.
    ///
    /// # Returns
    /// The session's token, or the signed-out token when a `gv_csrf` cookie
    /// exists; `None` when a new cookie is needed first.
    pub fn expected_csrf(&self, signed_in: bool) -> Option<String> {
        if signed_in {
            return self.session_key().map(CsrfToken::for_session);
        }
        self.cookies.get(self.names.csrf).map(CsrfToken::for_anonymous)
    }

    /// Checks a state-changing request: not cross-site, the token matches,
    /// and (signed in) both session cookies carry the same key.
    ///
    /// # Parameters:
    /// - `signed_in`: the request has a live session.
    ///
    /// # Returns
    /// `Ok(())`, or the refusal response.
    pub fn verify_csrf(&self, signed_in: bool) -> Result<(), Response> {
        if self.cross_site() {
            return Err(Reply::error(StatusCode::FORBIDDEN, "Cross-site requests are not allowed."));
        }
        if signed_in && self.cookies.get(self.names.same_site) != self.session_key() {
            return Err(Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Invalid authenticity token."));
        }
        let Some(expected) = self.expected_csrf(signed_in) else {
            return Err(Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Invalid authenticity token."));
        };
        if !SecretToken::ct_eq(expected.as_bytes(), self.submitted_csrf().as_bytes()) {
            return Err(Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Invalid authenticity token."));
        }
        Ok(())
    }

    /// A local path to return to: starts with one `/`, no backslash, no
    /// scheme, not a sign-in page.
    ///
    /// # Returns
    /// The validated `return_to` parameter, if acceptable.
    pub fn return_to(&self) -> Option<String> {
        let r = self.param("return_to");
        let ok = r.starts_with('/')
            && !r.starts_with("//")
            && !r.contains('\\')
            && !r.chars().any(|c| c.is_control())
            && !r.starts_with("/login")
            && !r.starts_with("/session")
            && r.len() <= 2048;
        ok.then(|| r.to_owned())
    }
}

/// A JSON response with cookies, never cached.
pub struct Reply {
    status: StatusCode,
    body: Value,
    cookies: Vec<HeaderValue>,
}

impl Reply {
    /// A reply.
    ///
    /// # Parameters:
    /// - `status`: the status.
    /// - `body`: the JSON body.
    ///
    /// # Returns
    /// The reply, without cookies.
    pub fn new(status: StatusCode, body: Value) -> Self {
        Self { status, body, cookies: Vec::new() }
    }

    /// A 200 reply.
    ///
    /// # Parameters:
    /// - `body`: the JSON body.
    ///
    /// # Returns
    /// The reply.
    pub fn ok(body: Value) -> Self {
        Self::new(StatusCode::OK, body)
    }

    /// Adds `Set-Cookie` values.
    ///
    /// # Parameters:
    /// - `cookies`: the values.
    ///
    /// # Returns
    /// The reply.
    pub fn cookies(mut self, cookies: impl IntoIterator<Item = HeaderValue>) -> Self {
        self.cookies.extend(cookies);
        self
    }

    /// An error response `{"error": message}`.
    ///
    /// # Parameters:
    /// - `status`: the status.
    /// - `message`: the user-facing message.
    ///
    /// # Returns
    /// The response.
    pub fn error(status: StatusCode, message: &str) -> Response {
        Self::new(status, json!({ "error": message })).into_response()
    }

    /// The response for a store failure: 503, nothing granted.
    ///
    /// # Returns
    /// The response.
    pub fn unavailable() -> Response {
        Self::error(StatusCode::SERVICE_UNAVAILABLE, "Something went wrong. Please try again later.")
    }

    /// The response when sign-in is required.
    ///
    /// # Returns
    /// 401 `{"error": "Requires authentication", "sign_in_required": true}`.
    pub fn sign_in_required() -> Response {
        Self::new(StatusCode::UNAUTHORIZED, json!({ "error": "Requires authentication", "sign_in_required": true })).into_response()
    }

    /// The response when sudo mode is required.
    ///
    /// # Returns
    /// 403 `{"error": "Sudo mode required", "sudo_required": true}`.
    pub fn sudo_required() -> Response {
        Self::new(StatusCode::FORBIDDEN, json!({ "error": "Sudo mode required", "sudo_required": true })).into_response()
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        let mut r = (self.status, axum::Json(self.body)).into_response();
        let h = r.headers_mut();
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-store"));
        for c in self.cookies {
            h.append(header::SET_COOKIE, c);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(headers: &[(&str, &str)], query: &str) -> WebRequest {
        let mut h = HeaderMap::new();
        for (k, v) in headers {
            h.append(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        WebRequest::parse(&WebConfig { secure_cookies: true, trust_client_ip_header: false }, Method::POST, h, Some(query), b"", Some("10.0.0.1".into()))
    }

    #[test]
    fn return_to_is_local_only() {
        assert_eq!(req(&[], "return_to=/octo/hello").return_to().as_deref(), Some("/octo/hello"));
        for bad in ["//evil.test", "/\\evil.test", "https://evil.test", "/login?x", "relative"] {
            let q = format!("return_to={}", form_urlencoded::byte_serialize(bad.as_bytes()).collect::<String>());
            assert_eq!(req(&[], &q).return_to(), None, "{bad}");
        }
    }

    #[test]
    fn csrf_rules() {
        let anon_token = CsrfToken::for_anonymous("s");
        let ok = req(&[("cookie", "__Host-gv_csrf=s"), (CSRF_HEADER, &anon_token)], "");
        assert!(ok.verify_csrf(false).is_ok());
        let wrong = req(&[("cookie", "__Host-gv_csrf=s"), (CSRF_HEADER, "nope")], "");
        assert!(wrong.verify_csrf(false).is_err());
        let cross = req(&[("cookie", "__Host-gv_csrf=s"), (CSRF_HEADER, &anon_token), ("sec-fetch-site", "cross-site")], "");
        assert!(cross.verify_csrf(false).is_err());
        let token = CsrfToken::for_session("k");
        let signed = req(&[("cookie", "__Host-user_session=k; __Host-user_session_same_site=k")], &format!("authenticity_token={token}"));
        assert!(signed.verify_csrf(true).is_ok());
        let no_companion = req(&[("cookie", "__Host-user_session=k"), (CSRF_HEADER, &token)], "");
        assert!(no_companion.verify_csrf(true).is_err());
    }

    #[test]
    fn client_ip_header_is_ignored_unless_trusted() {
        assert_eq!(req(&[("x-client-ip", "1.1.1.1")], "").client.ip, "10.0.0.1");
    }
}
