//! Callback URL registration rules, `redirect_uri` matching and the redirect
//! URL builder.
//!
//! Legacy sources:
//! - Registration: `IntegrationUrl` (`packages/apps/app/models/integration_url.rb:4-107`),
//!   `IntegrationUrlValidator` (`integration_url_validator.rb:7-77`),
//!   `ApplicationCallbackUrl` (`application_callback_url.rb:31-51`),
//!   `UrlHelper::URL_HOST_PATTERN` (`app/helpers/url_helper.rb:90,165-167`).
//! - Matching: `OauthUtil.valid_redirect_uri?` (`lib/oauth_util.rb:119-201`),
//!   `bad_wildcard_redirect_uri?` (:205-333), `bad_strict_redirect_uri?`
//!   (:460-496), `subdomain?`/`subpath?`/`localhost?` (:546-564),
//!   `should_normalize_redirect_uri_param_for?` (:572-579). The per-URL
//!   strategy is the gitvault.com path (`callback_url_matching_strategy_enabled?`
//!   is true outside single-tenant zero-downtime upgrades, :596-601).
//! - `OauthUtil.redirect_url` (:505-527) and `Hash#to_query`.

use crate::uri::{self, Uri};

/// `ApplicationCallbackUrl` `enum :matching_strategy, { permissive: 0, strict: 1 }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchingStrategy {
    /// Legacy "wildcard" rules: subdomains and subpaths of the registered URL
    /// are accepted.
    Permissive,
    /// Exact match, except that the port of a localhost URL is ignored.
    Strict,
}

impl MatchingStrategy {
    /// `legacy_default_matching_strategy_for(count)`: strict when an app has
    /// more than one callback URL (`application_callback_url.rb:49-51`).
    pub fn legacy_default(count: usize) -> Self {
        if count > 1 {
            MatchingStrategy::Strict
        } else {
            MatchingStrategy::Permissive
        }
    }
}

/// One registered callback URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackUrl {
    pub url: String,
    pub strategy: MatchingStrategy,
}

impl CallbackUrl {
    /// URLs for an app registered here: strict matching (an exact match,
    /// localhost ports aside). The default for new apps.
    pub fn strict<S: AsRef<str>>(urls: &[S]) -> Vec<CallbackUrl> {
        urls.iter().map(|u| CallbackUrl { url: u.as_ref().to_owned(), strategy: MatchingStrategy::Strict }).collect()
    }

    /// URLs with the legacy count-based default strategy (permissive for a
    /// single URL). An explicit per-app choice, for apps carried over from
    /// legacy that rely on subdomain or subpath matching; new apps use
    /// [`CallbackUrl::strict`].
    pub fn with_legacy_defaults<S: AsRef<str>>(urls: &[S]) -> Vec<CallbackUrl> {
        let strategy = MatchingStrategy::legacy_default(urls.len());
        urls.iter().map(|u| CallbackUrl { url: u.as_ref().to_owned(), strategy }).collect()
    }
}

/// `IntegrationUrl::BLOCKED_SCHEMES`.
pub const BLOCKED_SCHEMES: &[&str] = &["javascript", "data", "file", "ssh"];
/// `IntegrationUrl::URL_HTTP_SCHEMES`.
pub const URL_HTTP_SCHEMES: &[&str] = &["http", "https"];
/// `OauthUtil::RESERVED_REDIRECT_URI_QUERY_KEYS`.
pub const RESERVED_REDIRECT_URI_QUERY_KEYS: &[&str] = &["code", "state", "browser_session_id"];
/// `OauthUtil::VALID_LOCALHOSTS`.
pub const VALID_LOCALHOSTS: &[&str] = &["localhost", "127.0.0.1"];

/// `UrlHelper.valid_host?`: `host.present? && host =~ /\A(?!-)[[:word:]\-\.]+(?<!-)\z/`.
pub fn valid_host(host: Option<&str>) -> bool {
    let Some(h) = host.filter(|h| !h.trim().is_empty()) else { return false };
    !h.starts_with('-')
        && !h.ends_with('-')
        && h.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// `[[:graph:]]*`: no whitespace and no control characters.
pub fn all_graph(s: &str) -> bool {
    s.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// Options of `IntegrationUrl.new`.
#[derive(Clone, Copy, Debug)]
pub struct UrlRules<'a> {
    pub blocked_schemes: &'a [&'a str],
    pub allowed_schemes: &'a [&'a str],
    pub blocked_query_keys: &'a [&'a str],
    pub allow_fragment: bool,
}

/// `IntegrationUrl#valid?` (integration_url.rb:67-107).
pub fn valid_url(url: &str, rules: UrlRules<'_>) -> bool {
    let Ok(uri) = Uri::parse(url) else { return false };
    let Some(scheme) = uri.scheme.as_deref() else { return false };
    let lower = scheme.to_ascii_lowercase();
    let valid_scheme = !rules.blocked_schemes.contains(&lower.as_str())
        && (rules.allowed_schemes.is_empty() || rules.allowed_schemes.contains(&lower.as_str()));
    let valid_userinfo = uri.userinfo.as_deref().is_none_or(|u| !u.is_empty() && all_graph(u));
    let valid_host = if valid_scheme && URL_HTTP_SCHEMES.contains(&lower.as_str()) {
        valid_host(uri.host.as_deref())
    } else {
        uri.host.as_deref() == Some("") || valid_host(uri.host.as_deref())
    };
    let valid_query = uri.query_keys().iter().all(|k| !rules.blocked_query_keys.contains(&k.as_str()));
    let valid_fragment = rules.allow_fragment || uri.fragment.is_none();
    valid_scheme && valid_userinfo && valid_host && valid_query && valid_fragment
}

/// `IntegrationUrl.valid_callback_url?(url, options)`.
pub fn valid_callback_url(url: &str, strict: bool) -> bool {
    valid_url(
        url,
        UrlRules {
            blocked_schemes: BLOCKED_SCHEMES,
            allowed_schemes: &[],
            blocked_query_keys: if strict { RESERVED_REDIRECT_URI_QUERY_KEYS } else { &[] },
            allow_fragment: !strict,
        },
    )
}

/// `IntegrationUrl.valid_application_url?`: http or https only.
pub fn valid_application_url(url: &str) -> bool {
    valid_url(
        url,
        UrlRules { blocked_schemes: &[], allowed_schemes: URL_HTTP_SCHEMES, blocked_query_keys: &[], allow_fragment: true },
    )
}

/// `OauthUtil.subdomain?`.
pub fn subdomain(parent: &str, child: &str) -> bool {
    let p: Vec<&str> = parent.split('.').rev().collect();
    let c: Vec<&str> = child.split('.').rev().collect();
    // Ruby's zip pads the shorter receiver with nil, so a child shorter than
    // the parent never matches.
    p.iter().enumerate().all(|(i, x)| c.get(i) == Some(x))
}

/// `OauthUtil.subpath?`. Ruby `split("/")` drops trailing empty fields.
pub fn subpath(parent: &str, child: &str) -> bool {
    let split = |s: &str| {
        let mut v: Vec<String> = s.split('/').map(str::to_owned).collect();
        while v.last().is_some_and(|x| x.is_empty()) {
            v.pop();
        }
        v
    };
    let p = split(parent);
    let c = split(child);
    p.iter().enumerate().all(|(i, x)| c.get(i) == Some(x))
}

pub fn localhost(host: &str) -> bool {
    VALID_LOCALHOSTS.contains(&host)
}

fn chomp_slash(s: &str) -> &str {
    s.strip_suffix('/').unwrap_or(s)
}

/// `OauthUtil.bad_wildcard_redirect_uri?`. `success_url` is the always
/// accepted `https://gitvault.com/login/oauth/success`.
pub fn bad_wildcard_redirect_uri(registered: &str, url: &str, success_url: &str) -> bool {
    if url == success_url {
        return false;
    }
    if url.trim().is_empty() {
        return true;
    }
    if registered == url {
        return !valid_callback_url(url, false);
    }
    let Ok(configured) = Uri::parse(registered) else { return true };
    let Ok(attempted) = Uri::parse(url) else { return true };

    if !all_graph(&attempted.to_string()) {
        return true;
    }
    if !valid_host(attempted.host.as_deref()) {
        return true;
    }
    let attempted_path = uri::unescape(chomp_slash(&attempted.path));
    if attempted_path.contains('\\') || attempted_path.contains("..") || !all_graph(&attempted_path) {
        return true;
    }

    let normalized = attempted.normalize();
    if configured.normalized_scheme() != normalized.normalized_scheme() {
        return true;
    }
    if normalized.normalized_scheme().as_deref().is_some_and(|s| BLOCKED_SCHEMES.contains(&s)) {
        return true;
    }
    if configured.normalized_userinfo() != normalized.normalized_userinfo() {
        return true;
    }
    let c_host = configured.normalized_host().unwrap_or_default();
    let a_host = normalized.normalized_host().unwrap_or_default();
    if c_host != a_host && !subdomain(&c_host, &a_host) {
        return true;
    }
    if configured.inferred_port() != normalized.inferred_port() && !localhost(&c_host) {
        return true;
    }
    let c_path = configured.normalized_path();
    let c_path = chomp_slash(&c_path);
    let a_path = uri::unescape(chomp_slash(&normalized.normalized_path()));
    c_path != a_path && !subpath(c_path, &a_path)
}

/// `OauthUtil.bad_strict_redirect_uri?`: an exact string match, or a
/// localhost URL that differs only in its port.
pub fn bad_strict_redirect_uri(registered: &str, url: &str) -> bool {
    if registered == url {
        return false;
    }
    let Ok(mut configured) = Uri::parse(registered) else { return true };
    let Ok(mut attempted) = Uri::parse(url) else { return true };
    if !configured.normalized_host().is_some_and(|h| localhost(&h)) {
        return true;
    }
    configured.port = None;
    attempted.port = None;
    configured.to_string() != attempted.to_string()
}

/// Inputs of `OauthUtil.valid_redirect_uri?` that come from the app.
#[derive(Clone, Copy, Debug)]
pub struct RedirectContext<'a> {
    pub callback_urls: &'a [CallbackUrl],
    /// `https://gitvault.com/login/oauth/success`.
    pub success_url: &'a str,
    /// The `oauth_fragment_rejection` flag applies to this app (always for
    /// GitHub Apps when the flag is on; OAuth apps unless exempt).
    pub reject_fragments: bool,
}

/// `OauthUtil.valid_redirect_uri?` with per-URL matching strategies.
///
/// An app without callback URL rows takes the legacy app-level fallback in
/// Ruby (`bad_redirect_uri?` against the `callback_url` column); apps here
/// always carry their URLs as rows, so no rows means nothing matches.
pub fn valid_redirect_uri(ctx: RedirectContext<'_>, url: &str) -> bool {
    if url == ctx.success_url {
        return true;
    }
    if ctx.reject_fragments {
        let has_fragment = match Uri::parse(url) {
            Ok(u) => u.fragment.as_deref().is_some_and(|f| !f.is_empty()) || uri::unescape(&u.path).contains('#'),
            Err(_) => false,
        };
        if has_fragment {
            return false;
        }
    }
    ctx.callback_urls.iter().any(|r| match r.strategy {
        MatchingStrategy::Permissive => !bad_wildcard_redirect_uri(&r.url, url, ctx.success_url),
        MatchingStrategy::Strict => !bad_strict_redirect_uri(&r.url, url),
    })
}

/// `should_normalize_redirect_uri_param_for?`: the app's first callback URL
/// is permissive.
pub fn should_normalize(callback_urls: &[CallbackUrl]) -> bool {
    callback_urls.first().is_some_and(|c| c.strategy == MatchingStrategy::Permissive)
}

/// `CGI.escape`: everything but `a-zA-Z0-9_.-~` is percent-encoded and a
/// space becomes `+`.
pub fn cgi_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `Hash#to_query`: `key=value` pairs, CGI-escaped, sorted.
pub fn to_query(pairs: &[(&str, String)]) -> String {
    let mut parts: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v))).collect();
    parts.sort();
    parts.join("&")
}

/// `OauthUtil.redirect_url(url, params)`: appends the parameters (with
/// `nil` values removed) to the query, keeping an existing query and
/// fragment.
pub fn redirect_url(url: &str, params: &[(&str, Option<String>)]) -> String {
    let (base_and_query, fragment) = match url.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (url, None),
    };
    let (base, query) = match base_and_query.split_once('?') {
        Some((b, q)) => (b, q),
        None => (base_and_query, ""),
    };
    let present: Vec<(&str, String)> = params.iter().filter_map(|(k, v)| v.clone().map(|v| (*k, v))).collect();
    let separator = if query.is_empty() { "" } else { "&" };
    let query = format!("{query}{separator}{}", to_query(&present));
    let mut out = base.to_owned();
    if !query.is_empty() {
        out.push('?');
        out.push_str(&query);
    }
    if let Some(f) = fragment.filter(|f| !f.is_empty()) {
        out.push('#');
        out.push_str(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "https://gitvault.com/login/oauth/success";

    fn permissive(url: &str) -> Vec<CallbackUrl> {
        vec![CallbackUrl { url: url.into(), strategy: MatchingStrategy::Permissive }]
    }

    fn valid(cbs: &[CallbackUrl], url: &str) -> bool {
        valid_redirect_uri(RedirectContext { callback_urls: cbs, success_url: OK, reject_fragments: false }, url)
    }

    #[test]
    fn wildcard_accepts_subdomains_and_subpaths() {
        let cb = permissive("https://example.com/cb");
        assert!(valid(&cb, "https://example.com/cb"));
        assert!(valid(&cb, "https://example.com/cb/"));
        assert!(valid(&cb, "https://app.example.com/cb/more?x=1"));
        assert!(valid(&cb, "https://EXAMPLE.com:443/cb"));
        assert!(valid(&cb, OK));
        assert!(!valid(&cb, "https://example.com/other"));
        assert!(!valid(&cb, "https://example.com/cbx"));
        assert!(!valid(&cb, "http://example.com/cb"));
        assert!(!valid(&cb, "https://evil.com/cb"));
        assert!(!valid(&cb, "https://example.com.evil.com/cb"));
        assert!(!valid(&cb, "https://example.com:8443/cb"));
        assert!(!valid(&cb, "https://example.com/cb/../x"));
        assert!(!valid(&cb, "https://example.com/cb/%2e%2e/x"));
        assert!(!valid(&cb, "https://example.com/cb/%5cx"));
        assert!(!valid(&cb, "https://user@example.com/cb"));
        assert!(!valid(&cb, "https://example.com\\@evil.com/cb"));
        assert!(!valid(&cb, ""));
    }

    #[test]
    fn localhost_port_is_ignored() {
        assert!(valid(&permissive("http://localhost:3000/cb"), "http://localhost:9999/cb"));
        let strict = vec![
            CallbackUrl { url: "http://127.0.0.1:1/cb".into(), strategy: MatchingStrategy::Strict },
            CallbackUrl { url: "https://a.com/cb".into(), strategy: MatchingStrategy::Strict },
        ];
        assert!(valid(&strict, "http://127.0.0.1:5555/cb"));
        assert!(valid(&strict, "https://a.com/cb"));
        assert!(!valid(&strict, "https://a.com/cb/x"));
        assert!(!valid(&strict, "https://sub.a.com/cb"));
        assert!(!valid(&strict, "http://127.0.0.1:5555/cb/x"));
    }

    #[test]
    fn fragments_rejected_when_flagged() {
        let cb = permissive("https://example.com/cb");
        let ctx = RedirectContext { callback_urls: &cb, success_url: OK, reject_fragments: true };
        assert!(!valid_redirect_uri(ctx, "https://example.com/cb#x"));
        assert!(!valid_redirect_uri(ctx, "https://example.com/cb%23x"));
        assert!(valid(&cb, "https://example.com/cb#x"));
    }

    #[test]
    fn registration_rules() {
        assert!(valid_callback_url("https://example.com/cb", false));
        assert!(valid_callback_url("myapp:///cb", false));
        assert!(valid_callback_url("myapp://cb", false));
        assert!(!valid_callback_url("javascript://x.com/a", false));
        assert!(!valid_callback_url("/relative", false));
        assert!(!valid_callback_url("https://-bad.com/", false));
        assert!(!valid_callback_url("https:///nohost", false));
        assert!(valid_callback_url("https://a.com/cb?code=1#f", false));
        assert!(!valid_callback_url("https://a.com/cb?code=1", true));
        assert!(!valid_callback_url("https://a.com/cb?state=1", true));
        assert!(!valid_callback_url("https://a.com/cb#f", true));
        assert!(valid_application_url("https://a.com"));
        assert!(!valid_application_url("ftp://a.com"));
    }

    #[test]
    fn redirect_url_appends_sorted_params() {
        assert_eq!(
            redirect_url("https://a.com/cb?x=1#frag", &[("state", Some("a b".into())), ("code", Some("c0de".into()))]),
            "https://a.com/cb?x=1&code=c0de&state=a+b#frag"
        );
        assert_eq!(redirect_url("https://a.com/cb", &[("code", Some("c".into())), ("state", None)]), "https://a.com/cb?code=c");
    }

    #[test]
    fn helpers() {
        assert!(subdomain("example.com", "a.example.com"));
        assert!(!subdomain("a.example.com", "example.com"));
        assert!(subpath("/cb", "/cb/x"));
        assert!(!subpath("/cb", "/cbx"));
        assert!(subpath("", "/anything"));
        assert_eq!(MatchingStrategy::legacy_default(1), MatchingStrategy::Permissive);
        assert_eq!(MatchingStrategy::legacy_default(2), MatchingStrategy::Strict);
    }
}
