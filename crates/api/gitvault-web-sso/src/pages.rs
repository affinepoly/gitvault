//! The browser steps: redirects with cookies, and the repost page.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_signin::secret::SecretToken;
use gitvault_web_signin::cookies::CookieNames;

/// Responses for top-level navigations.
pub struct Pages;

impl Pages {
    /// The SSO cookie's lifetime: the pending request's (legacy 65
    /// minutes) plus a margin.
    pub const COOKIE_SECS: u64 = 65 * 60 + 60;

    /// The SSO cookie name for a deployment mode.
    ///
    /// # Parameters:
    /// - `names`: the deployment's cookie names.
    ///
    /// # Returns
    /// `__Host-gv_sso` with TLS, `gv_sso` otherwise.
    pub fn cookie_name(names: &CookieNames) -> &'static str {
        if names.secure {
            "__Host-gv_sso"
        } else {
            "gv_sso"
        }
    }

    /// A `303 See Other` to `location`, never cached.
    ///
    /// # Parameters:
    /// - `location`: the target URL or path.
    /// - `cookies`: `Set-Cookie` values.
    ///
    /// # Returns
    /// The response.
    pub fn redirect(location: &str, cookies: Vec<HeaderValue>) -> Response {
        let mut r = StatusCode::SEE_OTHER.into_response();
        let h = r.headers_mut();
        if let Ok(v) = HeaderValue::from_str(location) {
            h.insert(header::LOCATION, v);
        }
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-store"));
        for c in cookies {
            h.append(header::SET_COOKIE, c);
        }
        r
    }

    fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                c => out.push(c),
            }
        }
        out
    }

    /// A page that posts `fields` back to `action` from this origin, so the
    /// browser attaches its `SameSite=Lax` cookies (legacy
    /// `repost_saml_response`). A script submits it; the button is the
    /// fallback.
    ///
    /// # Parameters:
    /// - `action`: the path to post to.
    /// - `fields`: the names and values to post (plus `gv_repost=1`).
    ///
    /// # Returns
    /// The HTML response with a nonce-only script policy.
    pub fn repost(action: &str, fields: &[(&str, &str)]) -> Response {
        let nonce = SecretToken::generate().raw;
        let inputs: String = fields
            .iter()
            .map(|(k, v)| format!("<input type=\"hidden\" name=\"{}\" value=\"{}\">", Self::escape(k), Self::escape(v)))
            .collect();
        let html = format!(
            "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Single sign-on</title></head><body>\
             <form method=\"post\" action=\"{action}\">{inputs}<input type=\"hidden\" name=\"gv_repost\" value=\"1\">\
             <p>Completing single sign-on…</p><button type=\"submit\">Continue</button></form>\
             <script nonce=\"{nonce}\">document.forms[0].submit();</script></body></html>",
            action = Self::escape(action),
        );
        let mut r = (StatusCode::OK, html).into_response();
        let h = r.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-store"));
        if let Ok(v) = HeaderValue::from_str(&format!(
            "default-src 'none'; script-src 'nonce-{nonce}'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
        )) {
            h.insert(header::CONTENT_SECURITY_POLICY, v);
        }
        r
    }
}
