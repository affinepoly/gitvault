//! Query strings and the registry-path `Link` header.

use gitvault_api::platform::pagination::cgi_escape;

/// Decoded query pairs; Rack keeps the last value of a repeated key.
#[derive(Clone, Debug, Default)]
pub struct Query(Vec<(String, String)>);

impl Query {
    pub fn parse(raw: Option<&str>) -> Self {
        let mut out: Vec<(String, String)> = Vec::new();
        for pair in raw.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let (k, v) = (form_decode(k), form_decode(v));
            match out.iter_mut().find(|(ek, _)| *ek == k) {
                Some(e) => e.1 = v,
                None => out.push((k, v)),
            }
        }
        Self(out)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Ruby `String#to_i` of the parameter (0 when absent or not numeric).
    pub fn to_i(&self, key: &str) -> i64 {
        ruby_to_i(self.get(key).unwrap_or(""))
    }

    /// The URL with these parameters, `merge`d with `extra` (existing keys
    /// keep their position, new keys are appended).
    pub fn url_with(&self, base: &str, extra: &[(&str, String)]) -> String {
        let mut params = self.0.clone();
        for (k, v) in extra {
            match params.iter_mut().find(|(ek, _)| ek == k) {
                Some(e) => e.1 = v.clone(),
                None => params.push(((*k).to_owned(), v.clone())),
            }
        }
        let q: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v))).collect();
        format!("{base}?{}", q.join("&"))
    }
}

/// Ruby `String#to_i`: optional sign and leading digits, else 0.
pub fn ruby_to_i(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '_').filter(|c| *c != '_').collect();
    let n: i64 = digits.parse().unwrap_or(0);
    if neg {
        -n
    } else {
        n
    }
}

fn form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `build_pagination_links` (packages.rb:1534-1550), the registry metadata
/// paths' own `Link` builder: next, prev, first, last, each with `page`
/// and `per_page`.
pub fn registry_links(q: &Query, base: &str, per_page: u64, page: u64, total: u64) -> Vec<(String, &'static str)> {
    let page = page.max(1);
    let has_next = total > per_page * page;
    let has_prev = page > 1 && per_page < total;
    let last_page = total.div_ceil(per_page);
    let has_last = page != last_page;
    let next = page + 1;
    let prev = (page - 1).min(last_page);
    let link = |p: u64| q.url_with(base, &[("page", p.to_string()), ("per_page", per_page.to_string())]);
    let mut out = Vec::new();
    if has_next {
        out.push((link(next), "next"));
    }
    if has_prev {
        out.push((link(prev), "prev"));
        out.push((link(1), "first"));
    }
    if has_last {
        out.push((link(last_page), "last"));
    }
    out
}

pub fn link_header(links: &[(String, &'static str)]) -> Option<String> {
    if links.is_empty() {
        return None;
    }
    Some(links.iter().map(|(u, r)| format!("<{u}>; rel=\"{r}\"")).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        let q = Query::parse(Some("a=1&b=x+y&a=2&c=%2F"));
        assert_eq!(q.get("a"), Some("2"));
        assert_eq!(q.get("b"), Some("x y"));
        assert_eq!(q.get("c"), Some("/"));
        assert_eq!(ruby_to_i("12abc"), 12);
        assert_eq!(ruby_to_i("abc"), 0);
        assert_eq!(ruby_to_i("-3"), -3);
    }

    #[test]
    fn registry_link_order() {
        let q = Query::parse(Some("package_type=container&per_page=2&page=2"));
        let l = registry_links(&q, "https://api/x", 2, 2, 5);
        let rels: Vec<&str> = l.iter().map(|(_, r)| *r).collect();
        assert_eq!(rels, ["next", "prev", "first", "last"]);
        assert_eq!(l[0].0, "https://api/x?package_type=container&per_page=2&page=3");
        assert_eq!(l[3].0, "https://api/x?package_type=container&per_page=2&page=3");
        // Last page: no next, no last.
        let l = registry_links(&q, "https://api/x", 2, 3, 5);
        let rels: Vec<&str> = l.iter().map(|(_, r)| *r).collect();
        assert_eq!(rels, ["prev", "first"]);
    }
}
