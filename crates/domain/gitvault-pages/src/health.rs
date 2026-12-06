//! The DNS health check result (`GitVaultPages::HealthCheck::Site`, as the
//! API serializes it in `pages_health_check_hash`,
//! `serializer/repositories_dependency.rb:1510`). Running the check is the
//! [`crate::ports::HealthChecker`] port.

/// One domain's checks. Each field is the legacy key in the cached JSON
/// (`dns_resolves?`, `proxied?`, ...); `None` is a JSON `null`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DomainHealth {
    pub host: Option<String>,
    pub uri: Option<String>,
    /// `nameservers`: `default`, `cloudflare`, ... or `None`.
    pub nameservers: Option<String>,
    pub dns_resolves: Option<bool>,
    pub is_proxied: Option<bool>,
    pub is_cloudflare_ip: Option<bool>,
    pub is_fastly_ip: Option<bool>,
    pub is_old_ip_address: Option<bool>,
    pub is_a_record: Option<bool>,
    pub has_cname_record: Option<bool>,
    pub has_mx_records_present: Option<bool>,
    pub is_valid_domain: Option<bool>,
    pub is_apex_domain: Option<bool>,
    pub should_be_a_record: Option<bool>,
    pub is_cname_to_gitvault_user_domain: Option<bool>,
    pub is_cname_to_pages_dot_gitvault_dot_com: Option<bool>,
    pub is_cname_to_fastly: Option<bool>,
    pub is_pointed_to_gitvault_pages_ip: Option<bool>,
    pub is_non_gitvault_pages_ip_present: Option<bool>,
    pub is_pages_domain: Option<bool>,
    pub is_served_by_pages: Option<bool>,
    pub is_valid: Option<bool>,
    pub reason: Option<String>,
    pub responds_to_https: Option<bool>,
    pub enforces_https: Option<bool>,
    pub https_error: Option<String>,
    pub is_https_eligible: Option<bool>,
    pub caa_error: Option<String>,
}

/// `{ domain:, alt_domain: }`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HealthReport {
    pub domain: Option<DomainHealth>,
    pub alt_domain: Option<DomainHealth>,
}

/// What the health endpoint answers (`repository_pages.rb:503-515`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HealthOutcome {
    /// A cached result: 200 with the report.
    Ready(Box<HealthReport>),
    /// No result yet; a check was queued if none was running: 202, no body.
    Queued,
}

/// `Page#get_alt_domain` (`page.rb:1560`): the `www.` variant of an apex
/// domain, or the apex of a `www.` domain. `apex` answers
/// `HealthCheck::Domain#apex_domain?`.
pub fn alt_domain(cname: &str, apex: impl Fn(&str) -> bool) -> Option<String> {
    if apex(cname) {
        return Some(format!("www.{cname}"));
    }
    let stripped = cname.strip_prefix("www.").unwrap_or(cname);
    if cname.to_lowercase().starts_with("www.") && apex(stripped) {
        return Some(stripped.to_owned());
    }
    None
}

/// The cache keys legacy uses (`page.rb:1147-1158`). `digest` is
/// `Digest::SHA256.base64digest(cname)[0, 5]`, computed by the adapter.
pub fn dns_kv_key(digest: &str, page_id: u64) -> String {
    format!("{digest}-pages-{page_id}-dns-response")
}

pub fn job_status_kv_key(digest: &str, page_id: u64) -> String {
    format!("{digest}-pages-{page_id}-job-status")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_domains() {
        let apex = |d: &str| d.matches('.').count() == 1;
        assert_eq!(alt_domain("example.com", apex), Some("www.example.com".into()));
        assert_eq!(alt_domain("www.example.com", apex), Some("example.com".into()));
        assert_eq!(alt_domain("blog.example.com", apex), None);
        assert_eq!(dns_kv_key("abcde", 7), "abcde-pages-7-dns-response");
    }
}
