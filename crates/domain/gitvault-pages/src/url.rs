//! Where a site is served and whether HTTPS is available or required:
//! `Page::URL` (`page/url.rb`) and the HTTPS rules of `Page`
//! (`page.rb:331-430`).

use crate::certificate::Certificate;
use crate::settings::PagesSettings;
use crate::site::Page;

/// Facts about the repository and its owner that `Page::URL` reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlFacts {
    pub owner_login: String,
    pub repo_name: String,
    /// `repository.is_user_pages_repo?`
    pub primary: bool,
    /// `owner.pages_host_name` (v2 unless the owner still uses v1).
    pub owner_pages_host_name: String,
    /// The cname of the owner's user pages site, if any (`async_inherited_cname`).
    pub inherited_cname: Option<String>,
    /// `repository.created_at`, unix seconds.
    pub repo_created_at: i64,
    /// `owner.created_at`, unix seconds.
    pub owner_created_at: i64,
}

/// `Page::URL#async_pages_host_name`.
pub fn pages_host_name(s: &PagesSettings, page: &Page, f: &UrlFacts) -> String {
    if !page.public {
        s.host_name_v2.clone()
    } else {
        f.owner_pages_host_name.clone()
    }
}

/// `Page::URL#async_host` for dotcom and single-tenant GVES.
pub fn host(s: &PagesSettings, page: &Page, f: &UrlFacts) -> String {
    if s.custom_cnames {
        if let Some(c) = &page.cname {
            return c.clone();
        }
    }
    if !s.enterprise {
        if let Some(sub) = &page.subdomain {
            return format!("{}.pages.{}", sub.to_lowercase(), s.host_name_v2);
        }
    }
    if s.custom_cnames {
        if !f.primary {
            if let Some(c) = &f.inherited_cname {
                return c.clone();
            }
        }
        return format!("{}.{}", f.owner_login.to_lowercase(), pages_host_name(s, page, f));
    }
    pages_host_name(s, page, f)
}

/// `Page::URL#async_path`, with subdomain isolation on.
pub fn path(s: &PagesSettings, page: &Page, f: &UrlFacts) -> String {
    if (s.custom_cnames && page.cname.is_some()) || page.subdomain.is_some() {
        return "/".into();
    }
    let mut parts = vec![String::new()];
    if !s.custom_cnames {
        parts.push(f.owner_login.clone());
    }
    if !f.primary {
        parts.push(f.repo_name.clone());
    }
    format!("{}/", parts.join("/"))
}

/// `Page::URL#scheme`. `ssl` is `GitVault.ssl?` on GVES.
pub fn scheme(s: &PagesSettings, page: &Page, ssl: bool) -> &'static str {
    let https = if s.enterprise { ssl } else { page.https_redirect };
    if https {
        "https"
    } else {
        "http"
    }
}

/// `Page::URL#to_s` (`repo.gh_pages_url`).
pub fn url(s: &PagesSettings, page: &Page, f: &UrlFacts, ssl: bool) -> String {
    format!("{}://{}{}", scheme(s, page, ssl), host(s, page, f).to_lowercase(), path(s, page, f))
}

/// `Page::URL#async_custom_domain?`
pub fn custom_domain(s: &PagesSettings, page: &Page, f: &UrlFacts) -> bool {
    host(s, page, f) != pages_host_name(s, page, f)
}

/// `Page#certificate_domain`: the host when the site has a custom domain.
pub fn certificate_domain(s: &PagesSettings, page: &Page, f: &UrlFacts) -> Option<String> {
    custom_domain(s, page, f).then(|| host(s, page, f))
}

/// `Page#https_available?` (`page.rb:331`).
pub fn https_available(s: &PagesSettings, page: &Page, f: &UrlFacts, cert: Option<&Certificate>, now: i64) -> bool {
    if !s.https_redirect_enabled {
        return false;
    }
    let h = host(s, page, f);
    if s.https_domains.contains(&h) {
        return true;
    }
    if h.ends_with(&format!(".{}", pages_host_name(s, page, f))) {
        return true;
    }
    cert.is_some_and(|c| c.usable(now))
}

/// `Page#https_redirect_required?` (`page.rb:355`).
pub fn https_redirect_required(
    s: &PagesSettings,
    page: &Page,
    f: &UrlFacts,
    cert: Option<&Certificate>,
    now: i64,
) -> bool {
    if !s.https_redirect_enabled {
        return false;
    }
    let h = host(s, page, f);
    if h.ends_with(&format!(".{}", s.host_name_v1)) {
        return true;
    }
    if !(h.ends_with(&format!(".{}", s.host_name_v2)) || s.https_domains.contains(&h)) {
        return false;
    }
    if f.repo_created_at > s.https_required_after {
        return https_available(s, page, f, cert, now);
    }
    false
}

/// `Page#https_redirect_toggleable?` (`page.rb:389`).
pub fn https_redirect_toggleable(
    s: &PagesSettings,
    page: &Page,
    f: &UrlFacts,
    cert: Option<&Certificate>,
    now: i64,
) -> bool {
    https_available(s, page, f, cert, now) && !https_redirect_required(s, page, f, cert, now)
}

/// `Page#hsts_required?` (`page.rb:396`).
pub fn hsts_required(s: &PagesSettings, page: &Page, f: &UrlFacts, cert: Option<&Certificate>, now: i64) -> bool {
    https_redirect_required(s, page, f, cert, now) && f.owner_created_at > s.https_required_after
}

/// `set_https_redirect` and `set_hsts_max_age` (`page.rb:403-430`), the
/// `before_validation` callbacks that force the stored values.
pub fn apply_https_callbacks(s: &PagesSettings, page: &mut Page, f: &UrlFacts, cert: Option<&Certificate>, now: i64) {
    if https_redirect_required(s, page, f, cert, now) {
        page.https_redirect = true;
    } else if !https_available(s, page, f, cert, now) {
        page.https_redirect = false;
    }
    page.hsts_max_age = if hsts_required(s, page, f, cert, now) {
        Some(365 * 24 * 3600)
    } else if https_available(s, page, f, cert, now) {
        page.hsts_max_age
    } else {
        None
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::ids::RepoId;

    fn facts(primary: bool) -> UrlFacts {
        UrlFacts {
            owner_login: "Octo".into(),
            repo_name: "site".into(),
            primary,
            owner_pages_host_name: "gitvault.io".into(),
            inherited_cname: None,
            repo_created_at: 10,
            owner_created_at: 10,
        }
    }

    #[test]
    fn default_and_custom_urls() {
        let s = PagesSettings::default();
        let mut p = Page::new(RepoId::new(1).unwrap());
        assert_eq!(url(&s, &p, &facts(false), false), "http://octo.gitvault.io/site/");
        assert_eq!(url(&s, &p, &facts(true), false), "http://octo.gitvault.io/");
        p.cname = Some("www.example.com".into());
        p.https_redirect = true;
        assert_eq!(url(&s, &p, &facts(false), false), "https://www.example.com/");
        assert!(custom_domain(&s, &p, &facts(false)));
    }

    #[test]
    fn https_on_pages_domain_is_required() {
        let s = PagesSettings::default();
        let p = Page::new(RepoId::new(1).unwrap());
        let f = facts(false);
        assert!(https_available(&s, &p, &f, None, 0));
        assert!(https_redirect_required(&s, &p, &f, None, 0));
        assert!(!https_redirect_toggleable(&s, &p, &f, None, 0));
    }
}
