//! Cookie names, parsing and `Set-Cookie` values.
//!
//! Every cookie here is `HttpOnly`, `Path=/` and has no `Domain`. With TLS
//! (the default) they are `Secure` and carry the `__Host-` prefix, which
//! browsers only accept on secure, host-only, path-`/` cookies. Plain-HTTP
//! development turns both off, because browsers refuse them over HTTP.
//!
//! - session (`__Host-user_session`, `SameSite=Lax`): the session key.
//!   Lax keeps a signed-in user signed in on top-level navigations from
//!   other sites (OAuth authorize links) but not on their form posts.
//! - same-site companion (`__Host-user_session_same_site`,
//!   `SameSite=Strict`): the same key; state-changing requests need both
//!   cookies to match (legacy).
//! - csrf (`__Host-gv_csrf`, `SameSite=Lax`): a random secret behind the
//!   CSRF token of signed-out forms (sign-in, password reset).
//! - pending (`__Host-gv_two_factor`, `SameSite=Strict`): the handle of a
//!   sign-in waiting for its second factor.

use axum::http::{header, HeaderMap, HeaderValue};

/// The cookie names of one deployment mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CookieNames {
    /// The session key cookie (`SameSite=Lax`).
    pub session: &'static str,
    /// The same key, `SameSite=Strict`, required on state-changing requests.
    pub same_site: &'static str,
    /// The signed-out CSRF secret.
    pub csrf: &'static str,
    /// The handle of a sign-in waiting for its second factor.
    pub pending: &'static str,
    /// Whether cookies carry `Secure`.
    pub secure: bool,
}

impl CookieNames {
    /// The names for a deployment.
    ///
    /// # Parameters:
    /// - `secure`: TLS in front of the server (the default); `false` only
    ///   for plain-HTTP development.
    ///
    /// # Returns
    /// Host-prefixed names when secure, bare names otherwise.
    pub fn for_mode(secure: bool) -> Self {
        if secure {
            Self {
                session: "__Host-user_session",
                same_site: "__Host-user_session_same_site",
                csrf: "__Host-gv_csrf",
                pending: "__Host-gv_two_factor",
                secure,
            }
        } else {
            Self { session: "user_session", same_site: "user_session_same_site", csrf: "gv_csrf", pending: "gv_two_factor", secure }
        }
    }

    /// A `Set-Cookie` value.
    ///
    /// # Parameters:
    /// - `name`: the cookie name.
    /// - `value`: the value (URL-safe characters only).
    /// - `same_site`: `Lax` or `Strict`.
    /// - `max_age`: seconds to live; `None` for a browser-session cookie,
    ///   `Some(0)` to delete.
    ///
    /// # Returns
    /// The header value.
    pub fn set(&self, name: &str, value: &str, same_site: &str, max_age: Option<u64>) -> HeaderValue {
        let mut c = format!("{name}={value}; Path=/; HttpOnly; SameSite={same_site}");
        if self.secure {
            c.push_str("; Secure");
        }
        if let Some(age) = max_age {
            c.push_str(&format!("; Max-Age={age}"));
        }
        HeaderValue::from_str(&c).unwrap_or_else(|_| HeaderValue::from_static("invalid=; Max-Age=0"))
    }

    /// The two session cookies for a key.
    ///
    /// # Parameters:
    /// - `key`: the session key.
    /// - `max_age`: seconds until the session's absolute end.
    ///
    /// # Returns
    /// Both `Set-Cookie` values.
    pub fn session_pair(&self, key: &str, max_age: u64) -> [HeaderValue; 2] {
        [self.set(self.session, key, "Lax", Some(max_age)), self.set(self.same_site, key, "Strict", Some(max_age))]
    }

    /// Deletes both session cookies.
    ///
    /// # Returns
    /// Both `Set-Cookie` values.
    pub fn clear_session(&self) -> [HeaderValue; 2] {
        [self.set(self.session, "", "Lax", Some(0)), self.set(self.same_site, "", "Strict", Some(0))]
    }
}

/// The cookies of a request.
#[derive(Clone, Debug, Default)]
pub struct RequestCookies {
    pairs: Vec<(String, String)>,
}

impl RequestCookies {
    /// Parses every `Cookie` header.
    ///
    /// # Parameters:
    /// - `headers`: the request headers.
    ///
    /// # Returns
    /// The name/value pairs, in order.
    pub fn parse(headers: &HeaderMap) -> Self {
        let mut pairs = Vec::new();
        for v in headers.get_all(header::COOKIE) {
            let Ok(s) = v.to_str() else { continue };
            for part in s.split(';') {
                if let Some((k, val)) = part.trim().split_once('=') {
                    pairs.push((k.trim().to_owned(), val.trim().to_owned()));
                }
            }
        }
        Self { pairs }
    }

    /// The value of a cookie.
    ///
    /// # Parameters:
    /// - `name`: the cookie name.
    ///
    /// # Returns
    /// The first non-empty value, if any. A name sent twice with different
    /// values (cookie tossing) yields `None`.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut values = self.pairs.iter().filter(|(k, v)| k == name && !v.is_empty()).map(|(_, v)| v.as_str());
        let first = values.next()?;
        if values.any(|v| v != first) {
            return None;
        }
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_cookies_are_host_prefixed() {
        let n = CookieNames::for_mode(true);
        let [a, b] = n.session_pair("k", 60);
        assert_eq!(a.to_str().unwrap(), "__Host-user_session=k; Path=/; HttpOnly; SameSite=Lax; Secure; Max-Age=60");
        assert_eq!(b.to_str().unwrap(), "__Host-user_session_same_site=k; Path=/; HttpOnly; SameSite=Strict; Secure; Max-Age=60");
        let plain = CookieNames::for_mode(false);
        assert_eq!(plain.set(plain.csrf, "x", "Lax", None).to_str().unwrap(), "gv_csrf=x; Path=/; HttpOnly; SameSite=Lax");
    }

    #[test]
    fn parsing_and_tossing() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1; b=2"));
        h.append(header::COOKIE, HeaderValue::from_static("c=3"));
        let c = RequestCookies::parse(&h);
        assert_eq!((c.get("a"), c.get("c"), c.get("z")), (Some("1"), Some("3"), None));
        h.append(header::COOKIE, HeaderValue::from_static("a=9"));
        assert_eq!(RequestCookies::parse(&h).get("a"), None);
    }
}
