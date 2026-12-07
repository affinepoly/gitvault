//! Hook URL rules and SSRF checks.
//!
//! Two layers:
//!
//! 1. [`validate_url`] ports `Hook#webhook_url_is_valid` (`hook.rb:820-884`):
//!    the save-time checks with the legacy messages. Legacy notes at
//!    `hook.rb:873` that the loopback check is "just for UX reasons and does not
//!    securely enforce restrictions". It is a host-string check only.
//! 2. [`check_resolved_addr`] is the delivery-time guard on the resolved IP.
//!    Legacy does this inside Hookshot (Go, not in the Ruby source), so the
//!    blocked ranges here are a rewrite decision: loopback, private, link-local,
//!    unspecified, CGNAT, multicast, broadcast, documentation, and the IPv6
//!    equivalents (unique-local, link-local, IPv4-mapped).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Maximum URL length. Legacy reads the `value` column limit of
/// `hook_config_attributes` (`hook.rb:834`); the model caps values at 1024
/// (`hook_config_attribute.rb:7`).
pub const URL_MAX_LEN: usize = 1024;

/// Settings that legacy reads from `GitVault` config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UrlPolicy {
    /// `GitVault.enterprise?`: skips the `DISALLOWED_HOSTS_PATTERNS` check.
    pub enterprise: bool,
    /// `GitVault.allow_webhook_loopback_addresses?`.
    pub allow_loopback: bool,
    /// Marketplace and Sponsors listing hooks must be https and verify SSL
    /// (`hook.rb:857`).
    pub listing_hook: bool,
}

/// A URL validation error: `(attribute, message)` as Rails would add it.
/// `field` is `"url"` or `"base"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlError {
    pub field: &'static str,
    pub message: String,
}

impl UrlError {
    fn url(m: impl Into<String>) -> Self {
        Self { field: "url", message: m.into() }
    }
}

/// `Hook#webhook_url_is_valid`. Returns the stripped URL on success, plus any
/// errors (legacy adds the loopback error and keeps going, so a URL can be
/// returned together with an error).
pub fn validate_url(raw: Option<&str>, insecure_ssl: Option<&str>, policy: UrlPolicy) -> Vec<UrlError> {
    let mut errors = Vec::new();
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
        errors.push(UrlError::url("cannot be blank"));
        return errors;
    };
    // `hook.rb:830`: whitespace is stripped and written back.
    let url = raw.trim();
    if url.chars().count() > URL_MAX_LEN {
        errors.push(UrlError::url(format!("must have no more than {URL_MAX_LEN} characters")));
        return errors;
    }
    let Some(uri) = parse(url) else {
        errors.push(UrlError::url(
            "is not valid. Please make sure that you encode all special characters first",
        ));
        return errors;
    };
    let Some(scheme) = uri.scheme else {
        errors.push(UrlError::url("is missing a scheme"));
        return errors;
    };
    // `uri.scheme =~ /https?/` is unanchored in legacy, so any scheme that
    // contains "http" passes here. Kept for parity; the sender only speaks
    // http and https.
    if !scheme.to_ascii_lowercase().contains("http") {
        errors.push(UrlError::url("scheme is invalid"));
        return errors;
    }
    if policy.listing_hook {
        if !scheme.to_ascii_lowercase().contains("https") {
            errors.push(UrlError::url("must be secure"));
        }
        if insecure_ssl.is_some_and(|v| !v.is_empty() && v != "0") {
            errors.push(UrlError { field: "base", message: "SSL must be verified".into() });
        }
        return errors;
    }
    let host = uri.host.unwrap_or_default();
    if !valid_host(&host) {
        errors.push(UrlError::url("host is invalid"));
        return errors;
    }
    if !policy.allow_loopback && is_loopback_host(&host) {
        errors.push(UrlError::url(format!(
            "is not supported because it isn't reachable over the public Internet ({host})"
        )));
    }
    if !policy.enterprise && is_disallowed_host(&host) {
        errors.push(UrlError::url("host is not allowed"));
    }
    errors
}

struct ParsedUri {
    scheme: Option<String>,
    host: Option<String>,
}

/// A small RFC 3986 split, close to Ruby `URI()`: rejects whitespace and
/// characters Ruby's parser rejects, and returns the scheme and host as written
/// (bracketed IPv6 literals keep their brackets, as `URI#host` does).
fn parse(s: &str) -> Option<ParsedUri> {
    if s.chars().any(|c| c.is_whitespace() || c.is_control() || !c.is_ascii() || "<>\"{}|\\^`".contains(c)) {
        return None;
    }
    let (scheme, rest) = match s.find(':') {
        Some(i)
            if i > 0
                && s[..i].starts_with(|c: char| c.is_ascii_alphabetic())
                && s[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) =>
        {
            (Some(s[..i].to_string()), &s[i + 1..])
        }
        _ => (None, s),
    };
    let host = rest.strip_prefix("//").map(|auth| {
        let auth = auth.split(['/', '?', '#']).next().unwrap_or("");
        let hostport = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
        if hostport.starts_with('[') {
            hostport.find(']').map_or(hostport, |i| &hostport[..=i]).to_string()
        } else {
            hostport.split(':').next().unwrap_or("").to_string()
        }
    });
    Some(ParsedUri { scheme, host })
}

/// `UrlHelper.valid_host?` (`app/helpers/url_helper.rb:90,165`):
/// `/\A(?!-)[[:word:]\-\.]+(?<!-)\z/`.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && !host.ends_with('-')
        && host.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// `DISALLOWED_HOSTS_PATTERNS` (`hook.rb:26`): `gitvault.net` and `consul`, any
/// subdomain, optional trailing dot, case-insensitive.
pub fn is_disallowed_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let h = h.strip_suffix('.').unwrap_or(&h);
    ["gitvault.net", "consul"].iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// `LOOPBACK_HOSTS_PATTERN` (`hook.rb:30`): `localhost` (any subdomain,
/// optional trailing dot) or a dotted string matching
/// `\A(127|0)\.(?=.*[^\.]$)((25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\.?){3}\z`.
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let bare = h.strip_suffix('.').unwrap_or(&h);
    if bare == "localhost" || bare.ends_with(".localhost") {
        return true;
    }
    let rest = h.strip_prefix("127.").or_else(|| h.strip_prefix("0."));
    match rest {
        Some(rest) if !rest.is_empty() && !rest.ends_with('.') => octets_match(rest.as_bytes(), 3),
        _ => false,
    }
}

/// Backtracking match of `((25[0-5]|2[0-4][0-9]|[01]?[0-9][0-9]?)\.?){n}\z`.
fn octets_match(s: &[u8], n: usize) -> bool {
    if n == 0 {
        return s.is_empty();
    }
    (1..=3.min(s.len())).rev().any(|len| {
        let (oct, rest) = s.split_at(len);
        if !octet(oct) {
            return false;
        }
        (rest.first() == Some(&b'.') && octets_match(&rest[1..], n - 1)) || octets_match(rest, n - 1)
    })
}

fn octet(o: &[u8]) -> bool {
    if !o.iter().all(u8::is_ascii_digit) {
        return false;
    }
    match o {
        [_] | [_, _] => true,
        [a, b, c] => match a {
            b'0' | b'1' => true,
            b'2' => *b < b'5' || (*b == b'5' && *c <= b'5'),
            _ => false,
        },
        _ => false,
    }
}

/// Why a resolved address was refused at delivery time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockedAddr(pub IpAddr);

/// Delivery-time SSRF guard for one resolved address (rewrite decision; see
/// the module docs).
pub fn check_resolved_addr(addr: IpAddr, allow_loopback: bool) -> Result<(), BlockedAddr> {
    let blocked = match addr {
        IpAddr::V4(v4) => v4_blocked(v4, allow_loopback),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4_blocked(v4, allow_loopback),
            None => v6_blocked(v6, allow_loopback),
        },
    };
    if blocked {
        Err(BlockedAddr(addr))
    } else {
        Ok(())
    }
}

fn v4_blocked(ip: Ipv4Addr, allow_loopback: bool) -> bool {
    let o = ip.octets();
    (ip.is_loopback() && !allow_loopback)
        || o[0] == 0
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15 benchmarking
        || o[0] >= 240 // reserved
}

fn v6_blocked(ip: Ipv6Addr, allow_loopback: bool) -> bool {
    let s = ip.segments();
    (ip.is_loopback() && !allow_loopback)
        || ip.is_unspecified()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // unique local
        || (s[0] & 0xffc0) == 0xfe80 // link local
        || (s[0] & 0xffc0) == 0xfec0 // site local (deprecated)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || s[..4] == [0x0100, 0, 0, 0] // discard-only, 100::/64
        || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64 can reach private v4
        // Tunnels that embed an IPv4 address, which may be a private one:
        || s[0] == 0x2002 // 6to4, 2002::/16
        || (s[0] == 0x2001 && s[1] == 0x0000) // Teredo, 2001::/32
        || (s[..6] == [0; 6] && !ip.is_loopback()) // IPv4-compatible, ::/96 (deprecated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs(url: &str) -> Vec<String> {
        validate_url(Some(url), None, UrlPolicy::default())
            .into_iter()
            .map(|e| format!("{} {}", e.field, e.message))
            .collect()
    }

    #[test]
    fn accepts_public_https() {
        assert!(msgs("https://example.com/hook").is_empty());
        assert!(msgs("  http://example.com:8080/x?y=1  ").is_empty());
    }

    #[test]
    fn legacy_messages() {
        assert_eq!(validate_url(None, None, UrlPolicy::default())[0].message, "cannot be blank");
        assert_eq!(msgs("example.com"), ["url is missing a scheme"]);
        assert_eq!(msgs("ftp://example.com"), ["url scheme is invalid"]);
        assert_eq!(
            msgs("http://exa mple.com"),
            ["url is not valid. Please make sure that you encode all special characters first"]
        );
        assert_eq!(msgs("http://-bad.com"), ["url host is invalid"]);
        assert_eq!(msgs("http://[::1]/"), ["url host is invalid"]);
        assert_eq!(msgs("https://api.gitvault.net/"), ["url host is not allowed"]);
        assert_eq!(msgs("https://vault.service.consul./"), ["url host is not allowed"]);
        assert_eq!(
            msgs("http://127.0.0.1:9000/"),
            ["url is not supported because it isn't reachable over the public Internet (127.0.0.1)"]
        );
        let long = format!("https://example.com/{}", "a".repeat(1100));
        assert_eq!(msgs(&long), ["url must have no more than 1024 characters"]);
    }

    #[test]
    fn enterprise_and_loopback_settings() {
        let p = UrlPolicy { enterprise: true, allow_loopback: true, listing_hook: false };
        assert!(validate_url(Some("http://localhost/"), None, p).is_empty());
        assert!(validate_url(Some("https://x.gitvault.net/"), None, p).is_empty());
    }

    #[test]
    fn listing_hooks_need_https_and_ssl() {
        let p = UrlPolicy { listing_hook: true, ..UrlPolicy::default() };
        let e = validate_url(Some("http://example.com"), Some("1"), p);
        assert_eq!(e[0].message, "must be secure");
        assert_eq!(e[1], UrlError { field: "base", message: "SSL must be verified".into() });
    }

    #[test]
    fn loopback_regex_parity() {
        for h in ["localhost", "a.LOCALHOST.", "127.0.0.1", "0.0.0.0", "127.1.1.1", "127.111", "0.255.255.255"] {
            assert!(is_loopback_host(h), "{h}");
        }
        for h in ["127.0.0.1.", "127.1", "128.0.0.1", "10.0.0.1", "127.256.0.1", "localhost.com", "0.0.0.0.0"] {
            assert!(!is_loopback_host(h), "{h}");
        }
    }

    #[test]
    fn resolved_addresses() {
        for a in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "0.0.0.0",
            "100.64.0.1", "::1", "fe80::1", "fd00::1", "::ffff:10.0.0.1", "::ffff:127.0.0.1",
        ] {
            let ip: IpAddr = a.parse().unwrap();
            assert!(check_resolved_addr(ip, false).is_err(), "{a}");
        }
        for a in ["8.8.8.8", "140.82.112.3", "2606:4700::1111"] {
            assert!(check_resolved_addr(a.parse().unwrap(), false).is_ok(), "{a}");
        }
        assert!(check_resolved_addr("127.0.0.1".parse().unwrap(), true).is_ok());
    }

    /// 6to4, Teredo and IPv4-compatible addresses embed an IPv4 address
    /// (possibly a private one): blocked as whole ranges.
    #[test]
    fn ipv4_embedding_ranges() {
        for a in [
            "2002:7f00:1::1",  // 6to4 of 127.0.0.1
            "2002:0a00:0001::", // 6to4 of 10.0.0.1
            "2002:0808:0808::1", // 6to4 of a public address: still a tunnel
            "2001:0:4136:e378:8000:63bf:3fff:fdd2", // Teredo
            "2001::1",
            "::10.0.0.1", // IPv4-compatible
            "::127.0.0.1",
            "::8.8.8.8",
            "100::1", // discard-only
        ] {
            let ip: IpAddr = a.parse().unwrap();
            assert!(check_resolved_addr(ip, false).is_err(), "{a}");
            assert!(check_resolved_addr(ip, true).is_err(), "{a} with loopback allowed");
        }
        // Neighbours of those ranges stay allowed.
        for a in ["2003::1", "2001:4860:4860::8888", "2001:1::1", "::1:0:0:0:1"] {
            assert!(check_resolved_addr(a.parse().unwrap(), false).is_ok(), "{a}");
        }
        // Loopback remains governed by allow_loopback.
        assert!(check_resolved_addr("::1".parse().unwrap(), true).is_ok());
    }
}
