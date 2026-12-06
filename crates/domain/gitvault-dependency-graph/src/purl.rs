//! Package URLs, ported from dependency-graph-api
//! `app/models/package_urls/package_url.rb`.

use crate::ecosystem::PackageManager;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageUrl {
    /// Lower case.
    pub ty: String,
    pub namespace: Option<String>,
    pub name: String,
    pub version: Option<String>,
    /// Sorted by key.
    pub qualifiers: Vec<(String, String)>,
    pub sub_path: Option<String>,
}

/// Ruby `CGI.escape`.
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

/// Ruby `CGI.unescape` (`+` is a space; invalid escapes stay as they are).
pub fn cgi_unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn trim(value: &str, s: &str) -> String {
    let v = value.strip_prefix(s).unwrap_or(value);
    v.strip_suffix(s).unwrap_or(v).to_owned()
}

fn valid_type(t: &str) -> Vec<&'static str> {
    let mut errors = Vec::new();
    if t.trim().is_empty() {
        errors.push("PackageURL Type cannot be nil or empty");
    }
    // TYPE_REGEX = /^[a-zA-Z][a-zA-Z0-9.+-]+$/
    let mut chars = t.chars();
    let ok = matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && t.len() >= 2
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'));
    if !ok {
        errors.push("PackageURL Type is invalid");
    }
    errors
}

fn normalize_name(ty: &str, name: &str) -> String {
    let mut n = if ty == "pypi" { name.replace('_', "-") } else { name.to_owned() };
    if ty != "nuget" {
        n = n.to_lowercase();
    }
    cgi_unescape(&n)
}

impl PackageUrl {
    /// `PackageUrl.valid_purl` then `from_purl`: the parsed URL, or the
    /// legacy error strings.
    pub fn parse(purl: &str) -> Result<PackageUrl, Vec<String>> {
        if purl.trim().is_empty() {
            return Err(vec!["Invalid PackageURL provided".into()]);
        }
        let Some(rest) = purl.strip_prefix("pkg:") else {
            return Err(vec!["Invalid PackageURL scheme provided".into()]);
        };
        let mut remainder = rest.to_owned();
        let mut sub_path = None;
        if let Some(i) = remainder.rfind('#') {
            let sp = trim(&remainder[i + 1..], "/");
            if !sp.trim().is_empty() {
                sub_path = Some(sp.split('/').map(cgi_unescape).collect::<Vec<_>>().join("/"));
            }
            remainder.truncate(i);
        }
        let mut qualifiers = Vec::new();
        if let Some(i) = remainder.rfind('?') {
            for q in remainder[i + 1..].split('&') {
                if let Some((k, v)) = q.split_once('=') {
                    let v = v.split('=').next().unwrap_or("");
                    match qualifiers.iter_mut().find(|(ek, _): &&mut (String, String)| ek == k) {
                        Some(e) => e.1 = cgi_unescape(v),
                        None => qualifiers.push((k.to_owned(), cgi_unescape(v))),
                    }
                }
            }
            qualifiers.sort();
            remainder.truncate(i);
        }
        let mut version = None;
        if let Some(i) = remainder.rfind('@') {
            let v = remainder[i + 1..].to_owned();
            if !v.trim().is_empty() {
                version = Some(cgi_unescape(&v));
            }
            remainder.truncate(i);
        }
        let remainder = trim(&remainder, "/");
        let parts: Vec<&str> = remainder.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() < 2 {
            return Err(vec!["Invalid PackageURL, it requires type and name".into()]);
        }
        let mut errors: Vec<String> = valid_type(parts[0]).into_iter().map(String::from).collect();
        let ty = parts[0].to_ascii_lowercase();
        let raw_name = parts[parts.len() - 1];
        if raw_name.trim().is_empty() {
            errors.push("PackageURL Name cannot be nil or empty".into());
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let namespace = if parts.len() > 2 {
            let ns = parts[1..parts.len() - 1].iter().filter(|p| !p.trim().is_empty()).copied().collect::<Vec<_>>().join("/");
            (!ns.trim().is_empty()).then(|| cgi_unescape(&ns))
        } else {
            None
        };
        Ok(PackageUrl { name: normalize_name(&ty, raw_name), ty, namespace, version, qualifiers, sub_path })
    }

    /// `PackageUrl.parse_package_name` then `new(...)`: the URL for a
    /// package name in an ecosystem.
    pub fn for_package(pm: PackageManager, package_name: &str, version: Option<&str>) -> PackageUrl {
        let ty = pm.purl_type();
        let (namespace, name) = parse_package_name(ty, package_name);
        PackageUrl {
            ty: ty.to_owned(),
            namespace,
            name: normalize_name(ty, &name),
            version: version.filter(|v| !v.trim().is_empty()).map(str::to_owned),
            qualifiers: Vec::new(),
            sub_path: None,
        }
    }

    /// `to_purl`.
    pub fn to_purl(&self) -> String {
        let mut s = format!("pkg:{}/", self.ty);
        if let Some(ns) = self.namespace.as_deref().filter(|n| !n.trim().is_empty()) {
            s.push_str(&escape_segments(ns));
            s.push('/');
        }
        s.push_str(&cgi_escape(&self.name));
        if let Some(v) = self.version.as_deref().filter(|v| !v.trim().is_empty()) {
            s.push('@');
            s.push_str(&cgi_escape(v));
        }
        let qs: Vec<String> = self
            .qualifiers
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| format!("{}={}", k.to_lowercase(), cgi_escape(v)))
            .collect();
        if !self.qualifiers.is_empty() {
            s.push('?');
            s.push_str(&qs.join("&"));
        }
        if let Some(sp) = self.sub_path.as_deref().filter(|p| !p.trim().is_empty()) {
            s.push('#');
            s.push_str(&escape_segments(sp));
        }
        s
    }

    pub fn package_manager(&self) -> PackageManager {
        PackageManager::from_purl_type(&self.ty)
    }

    /// `full_package_name`: the name the rest of the system uses.
    pub fn full_package_name(&self) -> String {
        let with = |d: &str| match self.namespace.as_deref().filter(|n| !n.trim().is_empty()) {
            Some(ns) => format!("{}{d}{}", ns.split('/').map(cgi_unescape).collect::<Vec<_>>().join("/"), self.name),
            None => self.name.clone(),
        };
        match self.ty.as_str() {
            "maven" => with(":"),
            "nuget" | "pypi" | "gem" | "cargo" | "pub" => self.name.clone(),
            _ => with("/"),
        }
    }
}

fn escape_segments(s: &str) -> String {
    s.split('/').map(cgi_escape).collect::<Vec<_>>().join("/")
}

/// `PackageUrl.parse_package_name`: split a package name into namespace
/// and name for the ecosystems that have namespaces.
pub fn parse_package_name(purl_type: &str, package_name: &str) -> (Option<String>, String) {
    match purl_type {
        "maven" => {
            let parts: Vec<&str> = package_name.split(':').collect();
            if parts.len() == 2 {
                (Some(parts[0].to_owned()), parts[1].to_owned())
            } else {
                (None, package_name.to_owned())
            }
        }
        "npm" | "composer" | "golang" | "gitvaultactions" => {
            let parts: Vec<&str> = package_name.split('/').collect();
            let name = parts.last().copied().unwrap_or("").to_owned();
            let ns = parts[..parts.len().saturating_sub(1)].iter().map(|p| cgi_unescape(p)).collect::<Vec<_>>().join("/");
            (Some(ns), name)
        }
        _ => (None, package_name.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scoped_npm() {
        let p = PackageUrl::parse("pkg:/npm/%40actions/core@1.1.9").unwrap();
        assert_eq!(p.ty, "npm");
        assert_eq!(p.namespace.as_deref(), Some("@actions"));
        assert_eq!(p.name, "core");
        assert_eq!(p.version.as_deref(), Some("1.1.9"));
        assert_eq!(p.full_package_name(), "@actions/core");
        assert_eq!(p.to_purl(), "pkg:npm/%40actions/core@1.1.9");
    }

    #[test]
    fn errors() {
        assert_eq!(PackageUrl::parse("").unwrap_err(), vec!["Invalid PackageURL provided"]);
        assert_eq!(PackageUrl::parse("npm/x").unwrap_err(), vec!["Invalid PackageURL scheme provided"]);
        assert_eq!(PackageUrl::parse("pkg:npm").unwrap_err(), vec!["Invalid PackageURL, it requires type and name"]);
        assert_eq!(PackageUrl::parse("pkg:1x/y").unwrap_err(), vec!["PackageURL Type is invalid"]);
    }

    #[test]
    fn normalizes_names() {
        assert_eq!(PackageUrl::parse("pkg:pypi/Django_Rest@1").unwrap().name, "django-rest");
        assert_eq!(PackageUrl::parse("pkg:nuget/Newtonsoft.Json@1").unwrap().name, "Newtonsoft.Json");
        let m = PackageUrl::for_package(PackageManager::Maven, "org.apache:commons", Some("1.0+b"));
        assert_eq!(m.to_purl(), "pkg:maven/org.apache/commons@1.0%2Bb");
        assert_eq!(m.full_package_name(), "org.apache:commons");
    }
}
