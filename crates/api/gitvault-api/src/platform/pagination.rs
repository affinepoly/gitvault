//! Page-number pagination and the `Link` header.
//!
//! Ports `packages/substrate/app/models/rest/paginator.rb` (`Rest::Paginator`),
//! `app/api/app.rb:28-29,1147` (defaults), `app/api/app/pagination_dependency.rb`
//! (`set_pagination_headers`), and `lib/github/pi_link_collection.rb` /
//! `pi_link_header.rb` (URL building and header format). Unlike the refs.rs
//! helper, links keep the request's own query parameters, in order.

use axum::http::HeaderValue;

/// `Api::App::DEFAULT_PER_PAGE`.
pub const DEFAULT_PER_PAGE: u64 = 30;
/// `Api::App::MAX_PER_PAGE`.
pub const MAX_PER_PAGE: u64 = 100;

/// `Rest::Paginator`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paginator {
    pub page: u64,
    pub per_page: u64,
    pub collection_size: Option<u64>,
}

/// Ruby `Integer(s)` for the decimal case; `None` where Ruby raises.
fn ruby_integer(s: Option<&str>) -> Option<i64> {
    s.and_then(|s| s.trim().replace('_', "").parse().ok())
}

impl Paginator {
    pub fn new(page: Option<&str>, per_page: Option<&str>) -> Self {
        Self::with_limits(page, per_page, DEFAULT_PER_PAGE, MAX_PER_PAGE)
    }

    pub fn with_limits(
        page: Option<&str>,
        per_page: Option<&str>,
        default_per_page: u64,
        max_per_page: u64,
    ) -> Self {
        let page = ruby_integer(page).map_or(1, |p| p.max(1) as u64);
        let mut pp = ruby_integer(per_page).unwrap_or(default_per_page as i64);
        if pp <= 0 {
            pp = default_per_page as i64;
        }
        let per_page = (pp as u64).min(max_per_page);
        Self {
            page,
            per_page,
            collection_size: None,
        }
    }

    pub fn last_page(&self) -> u64 {
        self.collection_size
            .unwrap_or(0)
            .max(1)
            .div_ceil(self.per_page)
    }

    pub fn previous_page(&self) -> u64 {
        if (1..=self.last_page()).contains(&self.page) {
            self.page - 1
        } else {
            self.last_page()
        }
    }

    pub fn has_previous(&self) -> bool {
        1 < self.page
    }

    pub fn has_next(&self) -> bool {
        self.page < self.last_page()
    }

    /// Zero-based offset of the first item on this page.
    pub fn offset(&self) -> u64 {
        (self.page - 1).saturating_mul(self.per_page)
    }

    /// `set_pagination_headers(skip_last_page_link:)` into `links`. No links
    /// for an unknown or empty collection.
    pub fn add_links(&self, links: &mut LinkCollection, skip_last_page_link: bool) {
        if self.collection_size.unwrap_or(0) == 0 {
            return;
        }
        if self.has_previous() {
            links.add_current("page", &self.previous_page().to_string(), "prev");
        }
        if self.has_next() {
            links.add_current("page", &(self.page + 1).to_string(), "next");
        }
        if self.page != self.last_page() && !skip_last_page_link {
            links.add_current("page", &self.last_page().to_string(), "last");
        }
        if self.page != 1 {
            links.add_current("page", "1", "first");
        }
    }
}

/// Ruby `CGI.escape`.
pub fn cgi_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `PiLinkCollection`.
#[derive(Clone, Debug, Default)]
pub struct LinkCollection {
    url: String,
    params: Vec<(String, String)>,
    links: Vec<(String, String)>,
}

impl LinkCollection {
    /// `url` is the current URL without a query (legacy `@current_url`);
    /// `query` is the raw request query string.
    pub fn new(url: impl Into<String>, query: Option<&str>) -> Self {
        let params = query
            .unwrap_or("")
            .split('&')
            .filter(|s| !s.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                (form_decode(k), form_decode(v))
            })
            .fold(Vec::<(String, String)>::new(), |mut acc, (k, v)| {
                // Rack keeps the last value for a repeated plain key.
                match acc.iter_mut().find(|(ek, _)| *ek == k) {
                    Some(e) => e.1 = v,
                    None => acc.push((k, v)),
                }
                acc
            });
        Self {
            url: url.into(),
            params,
            links: Vec::new(),
        }
    }

    /// `add_current({key => value}, rel:)`.
    pub fn add_current(&mut self, key: &str, value: &str, rel: &str) {
        let mut params = self.params.clone();
        match params.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = value.to_owned(),
            None => params.push((key.to_owned(), value.to_owned())),
        }
        let q: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v)))
            .collect();
        self.links
            .push((format!("{}?{}", self.url, q.join("&")), rel.to_owned()));
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// `to_header`: `<url>; rel="next", ...`.
    pub fn to_header(&self) -> Option<HeaderValue> {
        if self.links.is_empty() {
            return None;
        }
        let s = self
            .links
            .iter()
            .map(|(u, r)| format!("<{u}>; rel=\"{r}\""))
            .collect::<Vec<_>>()
            .join(", ");
        HeaderValue::from_str(&s).ok()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_keep_query_order() {
        let mut p = Paginator::new(Some("2"), Some("1"));
        p.collection_size = Some(3);
        let mut l = LinkCollection::new("https://api.test/x", Some("per_page=1&page=2&q=a b"));
        p.add_links(&mut l, false);
        assert_eq!(
            l.to_header().unwrap(),
            "<https://api.test/x?per_page=1&page=1&q=a+b>; rel=\"prev\", \
             <https://api.test/x?per_page=1&page=3&q=a+b>; rel=\"next\", \
             <https://api.test/x?per_page=1&page=3&q=a+b>; rel=\"last\", \
             <https://api.test/x?per_page=1&page=1&q=a+b>; rel=\"first\""
        );
    }

    #[test]
    fn paginator_limits() {
        let p = Paginator::new(Some("x"), Some("500"));
        assert_eq!((p.page, p.per_page), (1, 100));
        assert_eq!(Paginator::new(Some("-3"), Some("0")).per_page, 30);
        let mut p = Paginator::new(None, None);
        p.collection_size = Some(0);
        let mut l = LinkCollection::new("u", None);
        p.add_links(&mut l, false);
        assert!(l.is_empty());
    }
}
