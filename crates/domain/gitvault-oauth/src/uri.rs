//! A small RFC 3986 parser with the parts of `Addressable::URI` that the
//! redirect rules use.
//!
//! The legacy code parses callback and redirect URLs with Addressable
//! (`lib/oauth_util.rb`, `packages/apps/app/models/integration_url.rb`).
//! Addressable is lenient and does not apply WHATWG rules: a backslash stays
//! a backslash and is not turned into a `/`. The `url` crate follows WHATWG
//! and would hide exactly the crafted inputs the legacy checks reject, so it
//! is not used here.
//!
//! What is reproduced:
//! - `parse`: the RFC 3986 appendix B split, the scheme format check, the
//!   port check, the "Invalid character in host" check and the missing
//!   hierarchical segment check that make Addressable raise
//!   `InvalidURIError`.
//! - `normalize`: lowercase scheme and host, a single trailing dot dropped
//!   from the host, the default port dropped, dot segments removed, `/` for an
//!   empty path with an authority, and percent-encoding normalized (escapes
//!   of unreserved characters decoded, other escapes upper-cased, characters
//!   that may not appear raw encoded).
//! - `inferred_port`, `unescape`.
//!
//! Not reproduced: IDNA (Unicode host names are compared as given) and the
//! per-component character classes of `Addressable::URI.normalize_component`
//! (one conservative class is used for every component). See the crate
//! report.

/// `Addressable::URI::InvalidURIError`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidUri(pub &'static str);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uri {
    pub scheme: Option<String>,
    /// `Some` when the URI has `//` (the host may be empty).
    pub userinfo: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

/// `Addressable::URI.port_mapping`.
pub fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        "tftp" => Some(69),
        "sftp" | "ssh" | "svn+ssh" => Some(22),
        "telnet" => Some(23),
        "nntp" => Some(119),
        "gopher" => Some(70),
        "wais" => Some(210),
        "ldap" => Some(389),
        "prospero" => Some(1525),
        _ => None,
    }
}

/// `ip_based?`: the scheme is a key of addressable's `PORT_MAPPING`
/// (`uri.rb:89-103`, `:1855`).
fn ip_based(scheme: &str) -> bool {
    matches!(
        scheme.trim().to_ascii_lowercase().as_str(),
        "http" | "https" | "ftp" | "tftp" | "sftp" | "ssh" | "svn+ssh" | "telnet" | "nntp" | "gopher" | "wais" | "ldap" | "prospero"
    )
}

fn valid_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

impl Uri {
    /// `Addressable::URI.parse`.
    pub fn parse(input: &str) -> Result<Uri, InvalidUri> {
        // ^(([^:/?#]+):)?(//([^/?#]*))?([^?#]*)(\?([^#]*))?(#(.*))?$
        let mut rest = input;
        let mut scheme = None;
        if let Some(i) = rest.find([':', '/', '?', '#']) {
            if i > 0 && rest.as_bytes()[i] == b':' {
                scheme = Some(rest[..i].to_owned());
                rest = &rest[i + 1..];
            }
        }
        let mut authority = None;
        if let Some(after) = rest.strip_prefix("//") {
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            authority = Some(after[..end].to_owned());
            rest = &after[end..];
        }
        let (before_frag, fragment) = match rest.split_once('#') {
            Some((a, f)) => (a, Some(f.to_owned())),
            None => (rest, None),
        };
        let (path, query) = match before_frag.split_once('?') {
            Some((p, q)) => (p.to_owned(), Some(q.to_owned())),
            None => (before_frag.to_owned(), None),
        };

        if let Some(s) = &scheme {
            if !valid_scheme(s) {
                return Err(InvalidUri("Invalid scheme format"));
            }
        }

        let (userinfo, host, port) = match &authority {
            None => (None, None, None),
            Some(a) => {
                // Addressable: userinfo is everything before the last '@'
                // that is not inside brackets; port is what follows the last
                // ':' if it holds no ':', '@' or brackets.
                let (userinfo, hostport) = match a.rfind('@') {
                    Some(i) => (Some(a[..i].to_owned()), &a[i + 1..]),
                    None => (None, a.as_str()),
                };
                let (host, port) = match hostport.rfind(':') {
                    Some(i) if !hostport[i + 1..].contains([']', '[']) && !hostport.ends_with(']') => {
                        (hostport[..i].to_owned(), Some(hostport[i + 1..].to_owned()))
                    }
                    _ => (hostport.to_owned(), None),
                };
                (userinfo, Some(host), port)
            }
        };
        let port = port.filter(|p| !p.is_empty());
        if let Some(p) = &port {
            if !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(InvalidUri("Invalid port number"));
            }
        }
        if let Some(h) = &host {
            if h.chars().any(|c| matches!(c, '<' | '>' | '{' | '}' | '/' | '\\' | '?' | '#' | '@' | '"') || c.is_whitespace()) {
                return Err(InvalidUri("Invalid character in host"));
            }
        }
        if scheme.as_deref().is_some_and(ip_based) && host.as_deref().is_none_or(str::is_empty) && path.is_empty() {
            return Err(InvalidUri("Absolute URI missing hierarchical segment"));
        }
        if authority.is_none() && path.starts_with("//") {
            return Err(InvalidUri("Cannot have a path with two leading slashes without an authority set"));
        }
        if authority.is_some() && !path.is_empty() && !path.starts_with('/') {
            return Err(InvalidUri("Cannot have a relative path with an authority set"));
        }
        Ok(Uri { scheme, userinfo, host, port, path, query, fragment })
    }

    /// `absolute?`: has a scheme.
    pub fn is_absolute(&self) -> bool {
        self.scheme.is_some()
    }

    pub fn normalized_scheme(&self) -> Option<String> {
        self.scheme.as_ref().map(|s| s.to_ascii_lowercase())
    }

    pub fn normalized_userinfo(&self) -> Option<String> {
        self.userinfo.as_ref().map(|u| normalize_component(u))
    }

    /// `normalized_host`: unescaped, lowercased, one trailing dot dropped,
    /// then re-escaped with the host character class
    /// (`normalize_component(result, HOST)`, addressable `uri.rb:1126-1150`).
    /// Without the re-escaping an escaped `/`, `@`, `?` or `#` would come
    /// back raw and change what the normalized URL means when parsed again.
    pub fn normalized_host(&self) -> Option<String> {
        self.host.as_ref().map(|h| {
            let mut out = unescape(h.trim()).to_lowercase();
            let b = out.as_bytes();
            if b.len() >= 2 && b[b.len() - 1] == b'.' && b[b.len() - 2] != b'.' {
                out.pop();
            }
            escape_host(&out)
        })
    }

    /// `inferred_port`: the explicit port, else the scheme's default.
    pub fn inferred_port(&self) -> Option<u16> {
        match &self.port {
            Some(p) => p.parse().ok(),
            None => self.normalized_scheme().as_deref().and_then(default_port),
        }
    }

    /// `normalized_path`: an empty result is `/` with an authority, and for
    /// `http`, `https`, `ftp` and `tftp` (addressable `uri.rb:1552-1555`).
    pub fn normalized_path(&self) -> String {
        let mut p = remove_dot_segments(&normalize_component(&self.path));
        let slash_scheme = self.normalized_scheme().is_some_and(|s| matches!(s.as_str(), "http" | "https" | "ftp" | "tftp"));
        if p.is_empty() && (self.host.is_some() || slash_scheme) {
            p = "/".to_owned();
        }
        // A relative path whose first segment has a `:` would read back as
        // a scheme (`./x:y` becomes `x:y`); addressable escapes that colon
        // (`uri.rb:1538-1541`, which writes `%2F`; `%3A` is the colon).
        if self.scheme.is_none() && self.host.is_none() {
            let first = p.find('/').unwrap_or(p.len());
            let escaped = p[..first].replace(':', "%3A");
            p.replace_range(..first, &escaped);
        }
        p
    }

    /// `normalize`: a copy with every component normalized.
    pub fn normalize(&self) -> Uri {
        let scheme = self.normalized_scheme();
        let port = match (&self.port, scheme.as_deref().and_then(default_port)) {
            (Some(p), Some(d)) if p.parse::<u16>().ok() == Some(d) => None,
            (p, _) => p.clone(),
        };
        Uri {
            userinfo: self.normalized_userinfo(),
            host: self.normalized_host(),
            port,
            path: self.normalized_path(),
            query: self.query.as_ref().map(|q| normalize_component(q)),
            fragment: self.fragment.as_ref().map(|f| normalize_component(f)),
            scheme,
        }
    }

    /// Query keys in order (`query_values.keys`), unescaped.
    pub fn query_keys(&self) -> Vec<String> {
        let Some(q) = &self.query else { return Vec::new() };
        q.split('&')
            .filter(|p| !p.is_empty())
            .map(|p| unescape(&p.split_once('=').map_or(p, |(k, _)| k).replace('+', " ")))
            .collect()
    }
}

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = &self.scheme {
            write!(f, "{s}:")?;
        }
        if let Some(h) = &self.host {
            f.write_str("//")?;
            if let Some(u) = &self.userinfo {
                write!(f, "{u}@")?;
            }
            f.write_str(h)?;
            if let Some(p) = &self.port {
                write!(f, ":{p}")?;
            }
        }
        f.write_str(&self.path)?;
        if let Some(q) = &self.query {
            write!(f, "?{q}")?;
        }
        if let Some(fr) = &self.fragment {
            write!(f, "#{fr}")?;
        }
        Ok(())
    }
}

/// `Addressable::URI.parse(s).normalize.to_s`.
///
/// Addressable builds the normalized URI with `URI.new`, which validates it
/// again: a path that dot-segment removal turned into `//...` without an
/// authority is refused there, rather than read back as an authority
/// (`http:%2e///evil.com/` would otherwise become `http://evil.com/`).
pub fn normalize_str(s: &str) -> Result<String, InvalidUri> {
    let n = Uri::parse(s)?.normalize();
    if n.host.is_none() && n.path.starts_with("//") {
        return Err(InvalidUri("Cannot have a path with two leading slashes without an authority set"));
    }
    Ok(n.to_string())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `Addressable::URI.unescape`: decode every `%XX`.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// Characters kept raw by the normalization: unreserved, sub-delims and the
/// general delimiters that may appear inside a component.
fn keep_raw(b: u8) -> bool {
    unreserved(b)
        || matches!(
            b,
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':' | b'@' | b'/' | b'?'
        )
}

/// Percent-encoding normalization (`Addressable::URI.normalize_component`,
/// simplified to one character class).
pub fn normalize_component(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                let v = h * 16 + l;
                if unreserved(v) {
                    out.push(v as char);
                } else {
                    out.push_str(&format!("%{v:02X}"));
                }
                i += 3;
                continue;
            }
        }
        if keep_raw(c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
        i += 1;
    }
    out
}

/// Percent-encodes what may not appear raw in a host: everything but
/// unreserved characters and sub-delims (addressable's `HOST` class), with
/// `:`, `[` and `]` kept only in an IP literal (`[...]`; elsewhere a raw `:`
/// would be read back as a port). Non-ASCII letters and digits stay raw, as
/// IDNA is not applied (see the module docs).
fn escape_host(host: &str) -> String {
    let literal = host.starts_with('[') && host.ends_with(']');
    let mut out = String::with_capacity(host.len());
    for c in host.chars() {
        let raw = if c.is_ascii() {
            let b = c as u8;
            unreserved(b)
                || matches!(b, b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=')
                || (literal && matches!(b, b':' | b'[' | b']'))
        } else {
            c.is_alphanumeric()
        };
        if raw {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// RFC 3986 5.2.4.
fn remove_dot_segments(path: &str) -> String {
    let mut input = path.to_owned();
    let mut out = String::new();
    while !input.is_empty() {
        if let Some(r) = input.strip_prefix("../") {
            input = r.to_owned();
        } else if let Some(r) = input.strip_prefix("./") {
            input = r.to_owned();
        } else if input.starts_with("/./") {
            input = input[2..].to_owned();
        } else if input == "/." {
            input = "/".to_owned();
        } else if input.starts_with("/../") || input == "/.." {
            input = if input == "/.." { "/".to_owned() } else { input[3..].to_owned() };
            if let Some(i) = out.rfind('/') {
                out.truncate(i);
            } else {
                out.clear();
            }
        } else if input == "." || input == ".." {
            input.clear();
        } else {
            let start = usize::from(input.starts_with('/'));
            let end = input[start..].find('/').map_or(input.len(), |i| i + start);
            out.push_str(&input[..end]);
            input = input[end..].to_owned();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_components() {
        let u = Uri::parse("https://u:p@Example.COM.:8443/a/./b/../c?x=1#frag").unwrap();
        assert_eq!(u.scheme.as_deref(), Some("https"));
        assert_eq!(u.userinfo.as_deref(), Some("u:p"));
        assert_eq!(u.host.as_deref(), Some("Example.COM."));
        assert_eq!(u.port.as_deref(), Some("8443"));
        assert_eq!(u.normalized_host().as_deref(), Some("example.com"));
        assert_eq!(u.normalized_path(), "/a/c");
        assert_eq!(u.inferred_port(), Some(8443));
        assert_eq!(u.normalize().to_string(), "https://u:p@example.com:8443/a/c?x=1#frag");
    }

    #[test]
    fn default_port_dropped_and_empty_path() {
        assert_eq!(normalize_str("HTTPS://example.com:443").unwrap(), "https://example.com/");
        assert_eq!(Uri::parse("http://x").unwrap().inferred_port(), Some(80));
    }

    #[test]
    fn invalid_inputs() {
        assert!(Uri::parse("https://exa mple.com/").is_err());
        assert!(Uri::parse("https://good.com\\.evil.com/").is_err());
        assert!(Uri::parse("https://example.com:80a/").is_err());
        assert!(Uri::parse("1http://x").is_err());
        // Only IP-based schemes need a hierarchical segment (addressable
        // `validate`).
        assert!(Uri::parse("http:").is_err());
        assert!(Uri::parse("https://").is_err());
        assert!(Uri::parse("foo:").is_ok());
        // A backslash in the path is kept as is.
        assert_eq!(Uri::parse("https://x.com/a\\b").unwrap().path, "/a\\b");
        // Custom schemes with an empty host.
        let u = Uri::parse("myapp:///cb").unwrap();
        assert_eq!(u.host.as_deref(), Some(""));
    }

    /// Found by the gitvault-fuzz `uri` target: an escaped delimiter in the
    /// host came back raw from normalisation, so parsing the normalized URL
    /// again gave another host (`evil.com%2f.example.com` became host
    /// `evil.com` with path `/.example.com/cb`).
    #[test]
    fn normalized_host_keeps_delimiters_escaped() {
        for (input, want) in [
            ("https://evil.com%2f.example.com/cb", "https://evil.com%2F.example.com/cb"),
            ("https://evil.com%40example.com/cb", "https://evil.com%40example.com/cb"),
            ("https://evil.com%23.example.com/cb", "https://evil.com%23.example.com/cb"),
            ("https://evil.com%3a443.example.com/cb", "https://evil.com%3A443.example.com/cb"),
            ("https://%65xample.COM/cb", "https://example.com/cb"),
            ("http://[::1]:8080/cb", "http://[::1]:8080/cb"),
        ] {
            let once = normalize_str(input).unwrap();
            assert_eq!(once, want, "{input}");
            assert_eq!(normalize_str(&once).unwrap(), once, "{input}");
        }
        let u = Uri::parse(&normalize_str("https://evil.com%2f.example.com/cb").unwrap()).unwrap();
        assert_eq!(u.host.as_deref(), Some("evil.com%2F.example.com"));
    }

    /// Found by the gitvault-fuzz `uri` target: a path made only of dot
    /// segments normalized to an empty path that the parser then refused,
    /// for every scheme (addressable refuses it for IP-based schemes only,
    /// and normalizes an empty `http` path to `/`).
    #[test]
    fn dot_only_paths_normalize_to_parsable_urls() {
        for (input, want) in [("H:..?code=1", "h:?code=1"), ("http:..", "http:/"), ("myapp:./.", "myapp:"), ("./x://cb", "x%3A//cb"), ("./a:b:c/d:e", "a%3Ab%3Ac/d:e")] {
            let once = normalize_str(input).unwrap();
            assert_eq!(once, want, "{input}");
            assert_eq!(normalize_str(&once).unwrap(), once, "{input}");
        }
        // Dot removal leaving `//` without an authority is refused, not
        // turned into an authority.
        assert!(normalize_str("myapp:%2e///cb").is_err());
        assert!(normalize_str("http:%2e///evil.com/cb").is_err());
        assert!(normalize_str("http:/.//evil.com/cb").is_err());
    }

    #[test]
    fn percent_handling() {
        assert_eq!(unescape("%2e%2E%5c"), "..\\");
        assert_eq!(normalize_component("%7euser%2fx y"), "~user%2Fx%20y");
        assert_eq!(remove_dot_segments("/a/b/c/./../../g"), "/a/g");
    }
}
