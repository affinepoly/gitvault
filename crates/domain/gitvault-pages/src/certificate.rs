//! HTTPS certificates for custom domains, as data (`Page::Certificate`,
//! `page/certificate.rb`). The ACME and CDN flow that moves a certificate
//! between states is infrastructure behind the [`crate::ports::CertificateStore`]
//! port; only the states, their descriptions and the rules the API reads
//! are here.

/// `enum :state` (`certificate.rb:51`), with the stored integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateState {
    New,
    AuthorizationCreated,
    AuthorizationPending,
    Authorized,
    AuthorizationRevoked,
    Issued,
    Uploaded,
    Approved,
    Errored,
    BadAuthz,
    DestroyPending,
    DnsChanged,
    PrivateKeyRevoked,
}

impl CertificateState {
    pub const ALL: [CertificateState; 13] = [
        Self::New,
        Self::AuthorizationCreated,
        Self::AuthorizationPending,
        Self::Authorized,
        Self::AuthorizationRevoked,
        Self::Issued,
        Self::Uploaded,
        Self::Approved,
        Self::Errored,
        Self::BadAuthz,
        Self::DestroyPending,
        Self::DnsChanged,
        Self::PrivateKeyRevoked,
    ];

    /// The stored integer.
    pub fn code(self) -> u8 {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as u8
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    /// The enum name, as serialized in `https_certificate.state`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::AuthorizationCreated => "authorization_created",
            Self::AuthorizationPending => "authorization_pending",
            Self::Authorized => "authorized",
            Self::AuthorizationRevoked => "authorization_revoked",
            Self::Issued => "issued",
            Self::Uploaded => "uploaded",
            Self::Approved => "approved",
            Self::Errored => "errored",
            Self::BadAuthz => "bad_authz",
            Self::DestroyPending => "destroy_pending",
            Self::DnsChanged => "dns_changed",
            Self::PrivateKeyRevoked => "private_key_revoked",
        }
    }

    /// `STATE_DESCRIPTIONS` (`certificate.rb:35`).
    pub fn description(self) -> &'static str {
        match self {
            Self::New => "This domain was recently added. The certificate request process will begin shortly.",
            Self::AuthorizationCreated => "Authorization created",
            Self::AuthorizationPending => "Authorization verification pending.",
            Self::Authorized => "Domain authorization succeeded.",
            Self::AuthorizationRevoked => "Authorization has been revoked.",
            Self::Issued => "The certificate has been successfully issued.",
            Self::Uploaded => "The certificate has been uploaded and is awaiting approval.",
            Self::Approved => "The certificate has been approved.",
            Self::Errored => "An error occurred.",
            Self::BadAuthz => "The ACME authorization is in a bad state. We need to start over.",
            Self::DestroyPending => "Certificate is pending removal",
            Self::DnsChanged => "Detected a change to DNS settings. Requesting a new certificate.",
            Self::PrivateKeyRevoked => "The private key has been revoked. This cert needs to be reissued.",
        }
    }
}

/// `certificate.rb:221`: the combined ACME status of the domain and the
/// alternate domain authorizations, `(domain, alt_domain) -> combined`.
pub fn combined_authorization_status(domain: &str, alt: &str) -> Option<&'static str> {
    Some(match (domain, alt) {
        ("valid", "valid") => "valid",
        ("valid", "invalid") => "invalid",
        ("valid", "pending") => "pending",
        ("valid", "revoked") => "revoked",
        ("invalid", "invalid" | "valid" | "pending") => "invalid",
        ("invalid", "revoked") => "revoked",
        ("revoked", _) if matches!(alt, "revoked" | "valid" | "invalid" | "pending") => "revoked",
        ("pending", "pending") => "pending",
        ("pending", "invalid") => "invalid",
        ("pending", "valid") => "pending",
        ("pending", "revoked") => "revoked",
        _ => return None,
    })
}

/// `RENEWAL_WINDOW` (`certificate.rb:28`), seconds.
pub const RENEWAL_WINDOW: i64 = 30 * 24 * 3600;

/// A row of `pages_certificates`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certificate {
    pub domain: String,
    pub alt_domain: Option<String>,
    pub state: CertificateState,
    /// Unix seconds.
    pub expires_at: Option<i64>,
}

impl Certificate {
    /// `set_initial_state`: a new certificate starts in `new`.
    pub fn new(domain: impl Into<String>, alt_domain: Option<String>) -> Self {
        Self { domain: domain.into(), alt_domain, state: CertificateState::New, expires_at: None }
    }

    /// `#usable?` (`certificate.rb:431`): approved and not expired.
    pub fn usable(&self, now: i64) -> bool {
        matches!(self.expires_at, Some(e) if self.state == CertificateState::Approved && e > now)
    }

    /// `#needs_renewal?`
    pub fn needs_renewal(&self, now: i64) -> bool {
        matches!(self.expires_at, Some(e) if e - now < RENEWAL_WINDOW)
    }

    /// The domains listed in `https_certificate.domains` (`page_hash`).
    pub fn domains(&self) -> Vec<String> {
        let mut d = vec![self.domain.clone()];
        if let Some(a) = self.alt_domain.as_ref().filter(|a| !a.is_empty()) {
            d.push(a.clone());
        }
        d
    }
}

/// `Page::Certificate.denylisted?` (`certificate.rb:113`).
pub fn denylisted(denylist: &[String], domain: &str) -> bool {
    denylist.iter().any(|e| domain.ends_with(e.as_str()))
}

/// `Page#eligible_for_certificate?` (`page.rb:1135`). `https_eligible` is
/// the DNS health check's `https_eligible?` answer for the cname.
pub fn eligible_for_certificate(
    custom_domain_https: bool,
    cname: Option<&str>,
    subdomain: Option<&str>,
    denylist: &[String],
    https_eligible: impl FnOnce(&str) -> bool,
) -> bool {
    if !custom_domain_https {
        return false;
    }
    let blank = |s: Option<&str>| s.is_none_or(|s| s.trim().is_empty());
    if blank(cname) && blank(subdomain) {
        return false;
    }
    match cname {
        Some(c) if !c.trim().is_empty() && !denylisted(denylist, c) => https_eligible(c),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for s in CertificateState::ALL {
            assert_eq!(CertificateState::from_code(s.code()), Some(s));
        }
        assert_eq!(CertificateState::Approved.code(), 7);
        assert_eq!(CertificateState::PrivateKeyRevoked.code(), 12);
    }

    #[test]
    fn usable_needs_approved_and_unexpired() {
        let mut c = Certificate::new("example.com", Some("www.example.com".into()));
        assert!(!c.usable(0));
        c.state = CertificateState::Approved;
        assert!(!c.usable(0));
        c.expires_at = Some(100);
        assert!(c.usable(99));
        assert!(!c.usable(100));
        assert_eq!(c.domains(), vec!["example.com".to_string(), "www.example.com".to_string()]);
    }

    #[test]
    fn combined_status_table() {
        assert_eq!(combined_authorization_status("valid", "pending"), Some("pending"));
        assert_eq!(combined_authorization_status("revoked", "valid"), Some("revoked"));
        assert_eq!(combined_authorization_status("pending", "valid"), Some("pending"));
        assert_eq!(combined_authorization_status("x", "valid"), None);
    }

    #[test]
    fn eligibility() {
        assert!(!eligible_for_certificate(false, Some("a.com"), None, &[], |_| true));
        assert!(!eligible_for_certificate(true, None, None, &[], |_| true));
        assert!(!eligible_for_certificate(true, Some("a.bad"), None, &[".bad".into()], |_| true));
        assert!(eligible_for_certificate(true, Some("a.com"), None, &[], |_| true));
    }
}
