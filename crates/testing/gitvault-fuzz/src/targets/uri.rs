//! Target 4: the hand-written URI parser behind OAuth `redirect_uri`
//! matching (`gitvault-oauth`, `uri.rs` and `redirect.rs`).
//!
//! An input is `<registered>\n<attempted>`. Properties:
//! - parsing and normalising never panic;
//! - normalisation is idempotent: `normalize_str(normalize_str(x)) ==
//!   normalize_str(x)`;
//! - strict matching never accepts a URL whose scheme, userinfo, host,
//!   path, query or fragment differ from the registered one (the port only
//!   for localhost), both by this parser and by a WHATWG parser (the `url`
//!   crate, what a browser follows);
//! - permissive matching never accepts another scheme, a host that is not
//!   the registered host or a subdomain of it (by the WHATWG parser too), or
//!   another port (localhost aside);
//! - with fragment rejection on, no accepted URL has a fragment.

use gitvault_oauth::redirect::{
    bad_strict_redirect_uri, bad_wildcard_redirect_uri, localhost, redirect_url, valid_callback_url, valid_redirect_uri,
    CallbackUrl, MatchingStrategy, RedirectContext,
};
use gitvault_oauth::uri::{normalize_str, Uri};

use crate::Rng;

pub const SUCCESS: &str = "https://gitvault.com/login/oauth/success";

fn whatwg(s: &str) -> Option<url::Url> {
    url::Url::parse(s).ok()
}

fn check_idempotent(s: &str) {
    if let Ok(n1) = normalize_str(s) {
        let n2 = normalize_str(&n1);
        assert_eq!(n2.as_ref(), Ok(&n1), "normalisation is not idempotent for {s:?}");
    }
}

fn check_strict(reg: &str, att: &str) {
    if bad_strict_redirect_uri(reg, att) || reg == att {
        return;
    }
    let r = Uri::parse(reg).expect("registered parses");
    let a = Uri::parse(att).expect("accepted parses");
    let ctx = format!("strict {reg:?} accepted {att:?}");
    assert_eq!(r.scheme, a.scheme, "scheme: {ctx}");
    assert_eq!(r.userinfo, a.userinfo, "userinfo: {ctx}");
    assert_eq!(r.host, a.host, "host: {ctx}");
    assert_eq!(r.path, a.path, "path: {ctx}");
    assert_eq!(r.query, a.query, "query: {ctx}");
    assert_eq!(r.fragment, a.fragment, "fragment: {ctx}");
    let local = r.normalized_host().is_some_and(|h| localhost(&h));
    assert!(local || r.port == a.port, "port: {ctx}");
    if let (Some(wr), Some(wa)) = (whatwg(reg), whatwg(att)) {
        assert_eq!(wr.scheme(), wa.scheme(), "WHATWG scheme: {ctx}");
        assert_eq!(wr.host_str(), wa.host_str(), "WHATWG host: {ctx}");
        assert_eq!(wr.path(), wa.path(), "WHATWG path: {ctx}");
        assert_eq!(wr.username(), wa.username(), "WHATWG username: {ctx}");
        assert_eq!(wr.password(), wa.password(), "WHATWG password: {ctx}");
        assert!(local || wr.port_or_known_default() == wa.port_or_known_default(), "WHATWG port: {ctx}");
    }
}

fn check_permissive(reg: &str, att: &str) {
    if bad_wildcard_redirect_uri(reg, att, SUCCESS) || reg == att || att == SUCCESS {
        return;
    }
    let ctx = format!("permissive {reg:?} accepted {att:?}");
    let r = Uri::parse(reg).expect("registered parses");
    let a = Uri::parse(att).expect("accepted parses");
    assert_eq!(r.normalized_scheme(), a.normalized_scheme(), "scheme: {ctx}");
    let (rh, ah) = (r.normalized_host().unwrap_or_default(), a.normalized_host().unwrap_or_default());
    assert!(ah == rh || ah.ends_with(&format!(".{rh}")), "host: {ctx}");
    if let (Some(wr), Some(wa)) = (whatwg(reg), whatwg(att)) {
        assert_eq!(wr.scheme(), wa.scheme(), "WHATWG scheme: {ctx}");
        // Case and one trailing dot do not change the DNS host (WHATWG
        // keeps the case of a non-special scheme's opaque host).
        let dns = |h: Option<&str>| {
            let h = h.unwrap_or("").to_ascii_lowercase();
            h.strip_suffix('.').filter(|s| !s.ends_with('.')).unwrap_or(&h).to_owned()
        };
        let (rh, ah) = (dns(wr.host_str()), dns(wa.host_str()));
        let (rh, ah) = (rh.as_str(), ah.as_str());
        assert!(ah == rh || ah.ends_with(&format!(".{rh}")), "WHATWG host {ah:?} vs {rh:?}: {ctx}");
        assert_eq!(wa.username(), wr.username(), "WHATWG username: {ctx}");
        assert_eq!(wa.password(), wr.password(), "WHATWG password: {ctx}");
        if !localhost(rh) {
            assert_eq!(wr.port_or_known_default(), wa.port_or_known_default(), "WHATWG port: {ctx}");
        }
    }
}

fn check_fragments(reg: &str, att: &str) {
    let urls = [
        CallbackUrl { url: reg.to_owned(), strategy: MatchingStrategy::Strict },
        CallbackUrl { url: reg.to_owned(), strategy: MatchingStrategy::Permissive },
    ];
    let ctx = RedirectContext { callback_urls: &urls, success_url: SUCCESS, reject_fragments: true };
    if att != SUCCESS && valid_redirect_uri(ctx, att) {
        let a = Uri::parse(att).expect("accepted parses");
        assert!(a.fragment.as_deref().is_none_or(str::is_empty), "fragment accepted: {att:?} for {reg:?}");
        if let Some(w) = whatwg(att) {
            assert!(w.fragment().is_none_or(str::is_empty), "WHATWG fragment accepted: {att:?} for {reg:?}");
        }
    }
}

pub fn check(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let (reg, att) = text.split_once('\n').unwrap_or((&text, ""));
    for s in [reg, att] {
        if let Ok(u) = Uri::parse(s) {
            let _ = (u.normalize(), u.inferred_port(), u.query_keys(), u.to_string());
        }
        check_idempotent(s);
    }
    let _ = redirect_url(att, &[("code", Some("c".into())), ("state", Some(reg.to_owned()))]);
    if valid_callback_url(reg, true) {
        check_strict(reg, att);
    }
    if valid_callback_url(reg, false) {
        check_permissive(reg, att);
        check_fragments(reg, att);
    }
}

const REGISTERED: &[&str] = &[
    "https://example.com/cb",
    "https://example.com/cb/",
    "https://example.com",
    "https://app.example.com:8443/oauth/callback?x=1",
    "http://localhost:3000/cb",
    "http://127.0.0.1/cb",
    "http://localhost/cb",
    "myapp:///cb",
    "myapp://cb",
    "com.example.app:/oauth",
    "https://user@example.com/cb",
    "https://example.com/a%20b",
    "https://EXAMPLE.com./CB",
];

const SCHEMES: &[&str] = &["https", "http", "HTTPS", "myapp", "javascript", "data", "file", "ws", "", "1x", "a+b"];
const HOSTS: &[&str] = &[
    "example.com", "EXAMPLE.COM", "example.com.", "app.example.com", "example.com.evil.com", "evilexample.com",
    "evil.com", "localhost", "127.0.0.1", "[::1]", "[::1", "", "example.com%2f.evil.com", "evil.com%2f.example.com",
    "evil.com%40example.com", "example.com%5c.evil.com", "evil.com%5c.example.com", "evil.com%23.example.com",
    "evil.com%3f.example.com", "evil.com%3a443.example.com", "%65xample.com", "ex%41mple.com", "exa\u{AD}mple.com",
    "ｅxample.com", "xn--e-ufa.com", "example.com%00.evil.com", "evil.com%20.example.com", "a..example.com",
];
const PIECES: &[&str] = &[
    "/", "//", "\\", "\\\\", "@", ":", "?", "#", "%", "%2f", "%2F", "%5c", "%23", "%3f", "%40", "%2e", "%2e%2e", "..",
    ".", "/cb", "/cb/", "/cbx", "/cb/../x", "/./cb", "/cb%2f..%2fx", "x=1", "code=1", "&", "=", ":443", ":80",
    ":8443", ":0443", ":99999", ":", ":abc", "user@", "user:pw@", "evil.com", "example.com", "localhost", " ", "\t",
    "\n", "\u{0}", "é", "%zz", "%", "[", "]",
];

fn compose(rng: &mut Rng) -> String {
    let mut s = String::new();
    let scheme = *rng.pick(SCHEMES);
    if !scheme.is_empty() || rng.one_in(4) {
        s.push_str(scheme);
        s.push(':');
    }
    if !rng.one_in(6) {
        s.push_str("//");
    }
    if rng.one_in(6) {
        s.push_str(rng.pick(&["user@", "user:pw@", "@", "example.com@", "a%40b@"]));
    }
    s.push_str(rng.pick(HOSTS));
    if rng.one_in(3) {
        s.push_str(rng.pick(&[":443", ":80", ":3000", ":8443", ":0", ":", ":x", ":65536", ":00443"]));
    }
    s.push_str(rng.pick(&["/cb", "/cb/", "", "/", "/cb/more", "/oauth/callback", "/CB", "/cb/..", "/cb%2F..", "/a%20b"]));
    if rng.one_in(3) {
        s.push('?');
        s.push_str(rng.pick(&["x=1", "code=1", "", "state=x&x=1"]));
    }
    if rng.one_in(4) {
        s.push_str(rng.pick(&["#", "#x", "%23x", "#%23"]));
    }
    s
}

fn mutate(rng: &mut Rng, base: &str) -> String {
    let mut s = base.to_owned();
    for _ in 0..rng.range(1, 3) {
        let mut cuts: Vec<usize> = (0..=s.len()).filter(|&i| s.is_char_boundary(i)).collect();
        if cuts.is_empty() {
            cuts.push(0);
        }
        let i = *rng.pick(&cuts);
        match rng.below(3) {
            0 => s.insert_str(i, rng.pick(PIECES)),
            1 => {
                let j = *rng.pick(&cuts);
                let (a, b) = (i.min(j), i.max(j));
                s.replace_range(a..b, "");
            }
            _ => {
                let j = *rng.pick(&cuts);
                let (a, b) = (i.min(j), i.max(j));
                s.replace_range(a..b, rng.pick(PIECES));
            }
        }
    }
    s
}

pub fn generate(rng: &mut Rng) -> Vec<u8> {
    let reg = if rng.one_in(4) { compose(rng) } else { rng.pick(REGISTERED).to_string() };
    let att = match rng.below(4) {
        0 => compose(rng),
        1 => reg.clone(),
        _ => mutate(rng, &reg),
    };
    format!("{reg}\n{att}").into_bytes()
}
