//! Verified custom domains (`Page::ProtectedDomain`,
//! `page/protected_domain.rb`): name validation, the TXT challenge record,
//! and the verification state machine. DNS lookups are the
//! [`crate::ports::DnsTxtResolver`] port.

use crate::domain_name::{parent_domain_of, to_ascii, DomainNames};

/// `VERIFICATION_SCAN_GRACE_DURATION` (`protected_domain.rb:28`), seconds.
pub const VERIFICATION_SCAN_GRACE: i64 = 7 * 24 * 3600;
/// `DAYS_UNTIL_UNVERIFIED_GRACE_DURATION` (`protected_domain.rb:31`), seconds.
pub const UNVERIFIED_GRACE: i64 = 7 * 24 * 3600;

/// `enum :state` (`protected_domain.rb:24`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DomainState {
    #[default]
    Unverified,
    Pending,
    Verified,
}

impl DomainState {
    pub fn as_str(self) -> &'static str {
        match self {
            DomainState::Unverified => "unverified",
            DomainState::Pending => "pending",
            DomainState::Verified => "verified",
        }
    }

    /// Verified and pending domains protect a name (`self.protected?`).
    pub fn protects(self) -> bool {
        matches!(self, DomainState::Verified | DomainState::Pending)
    }
}

/// Owner of a protected domain (a user or an organization).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainOwner {
    pub id: u64,
    /// `owner.to_param`: the login.
    pub login: String,
}

/// A row of `pages_protected_domains`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedDomain {
    pub id: u64,
    pub owner: DomainOwner,
    pub name: String,
    pub parent_domain: Option<String>,
    pub state: DomainState,
    /// The TXT record value (`generate_verification_code`: 15 random bytes, hex).
    pub challenge: String,
    /// End of the pending grace period, unix seconds.
    pub unverified_at: Option<i64>,
    pub last_verified_at: Option<i64>,
}

/// `#validate_name` (`protected_domain.rb:278`): `(attribute, message)`
/// errors, in legacy order. `taken_by_owner` is the uniqueness check
/// (`validates_uniqueness_of :name, scope: :owner`).
pub fn validate_name(names: &dyn DomainNames, name: &str, taken_by_owner: bool) -> Vec<(&'static str, &'static str)> {
    let mut e = Vec::new();
    if name.trim().is_empty() {
        e.push(("name", "can't be blank"));
        return e;
    }
    if taken_by_owner {
        e.push(("name", "has already been added"));
    }
    if !names.valid(name) {
        e.push(("domain", "is not a valid public domain."));
    }
    if name.trim().starts_with("www.") {
        e.push(("domain", "cannot start with a 'www' prefix. Verify your root domain instead."));
    }
    if names.homograph(name) {
        e.push(("domain", "is not eligible for verification, as it is a potential homograph."));
    }
    let lower: Vec<String> = name.trim().to_lowercase().split('.').map(str::to_owned).collect();
    if lower.len() >= 2 && lower[lower.len() - 2] == "gitvault" && lower[lower.len() - 1] == "io" {
        e.push(("domain", "cannot end with gitvault.io."));
    }
    let t = name.trim();
    let chars: Vec<char> = t.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let shaped = chars.len() >= 3
        && word(chars[0])
        && chars[1..chars.len() - 1].iter().all(|&c| word(c) || c == '-' || c == '.')
        && (word(chars[chars.len() - 1]) || chars[chars.len() - 1] == '-');
    if !shaped || !name.contains('.') {
        e.push(("domain", "is not properly formatted."));
    }
    let parts: Vec<&str> = name.split('.').collect();
    let quad = parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if quad || name.contains(':') {
        e.push(("domain", "cannot be an ip address."));
    }
    e
}

impl ProtectedDomain {
    /// A new, unverified record. `challenge` comes from the caller's random
    /// source; `parent_domain` is computed as in `generate_parent_domain`.
    pub fn new(names: &dyn DomainNames, owner: DomainOwner, name: &str, challenge: String) -> Self {
        Self {
            id: 0,
            owner,
            name: name.to_owned(),
            parent_domain: parent_domain_of(names, Some(name)),
            state: DomainState::Unverified,
            challenge,
            unverified_at: None,
            last_verified_at: None,
        }
    }

    /// `#dns_txt_key` (`protected_domain.rb:258`): where the TXT record goes.
    pub fn dns_txt_key(&self) -> String {
        format!("_gitvault-pages-challenge-{}.{}", self.owner.login, to_ascii(&self.name))
    }

    /// `#dns_txt_key_copy_challenge`: the host part to copy into a DNS UI.
    pub fn dns_txt_key_copy_challenge(&self, names: &dyn DomainNames) -> String {
        let trd = names.subdomain_part(&self.name).unwrap_or_default();
        format!("_gitvault-pages-challenge-{}.{}", self.owner.login, trd).trim_end_matches('.').to_owned()
    }

    /// `#verified!`
    pub fn mark_verified(&mut self, now: i64) {
        self.unverified_at = None;
        self.last_verified_at = Some(now);
        self.state = DomainState::Verified;
    }

    /// `#pending!`: starts the grace period.
    pub fn mark_pending(&mut self, now: i64) {
        self.unverified_at = Some(now + UNVERIFIED_GRACE);
        self.state = DomainState::Pending;
    }

    /// `#unverified!`
    pub fn mark_unverified(&mut self) {
        self.unverified_at = None;
        self.state = DomainState::Unverified;
    }

    /// `#process_verification_result_for_pending`
    pub fn process_pending(&mut self, now: i64) {
        match self.unverified_at {
            None => self.mark_pending(now),
            Some(t) if t < now => self.mark_unverified(),
            Some(_) => {}
        }
    }

    /// `#verify` (`protected_domain.rb:61`): applies the DNS answer. `Ok` when
    /// verified; otherwise the base error message.
    pub fn verify(&mut self, status: VerifyStatus, now: i64) -> Result<(), &'static str> {
        match status {
            VerifyStatus::Verified => {
                if self.state != DomainState::Verified {
                    self.mark_verified(now);
                }
                Ok(())
            }
            VerifyStatus::DnsRecordNotFound | VerifyStatus::NoDomain => {
                match self.state {
                    DomainState::Verified => self.mark_pending(now),
                    DomainState::Pending => self.process_pending(now),
                    DomainState::Unverified => {}
                }
                Err("We couldn't find the TXT record. Note that DNS changes can take up to 24 hours.")
            }
            VerifyStatus::ResolveError => Err("We couldn't find the TXT record. If it was recently added, wait a few moments before trying again. Note that it may take up to 24 hours for DNS changes to take effect globally."),
            VerifyStatus::DnsError => Err("An error occurred while verifying this DNS record."),
        }
    }

    /// Due for re-verification (`for_verification_scan`).
    pub fn due_for_scan(&self, now: i64) -> bool {
        self.state == DomainState::Verified && self.last_verified_at.is_none_or(|t| t <= now - VERIFICATION_SCAN_GRACE)
    }

    /// Due for the pending scan (`for_pending_verification_scan`).
    pub fn due_for_pending_scan(&self, now: i64) -> bool {
        self.state == DomainState::Pending && self.unverified_at.is_none_or(|t| t <= now)
    }
}

/// `#check_dns_txt_record_exists?` results (`protected_domain.rb:207`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyStatus {
    Verified,
    DnsRecordNotFound,
    NoDomain,
    ResolveError,
    DnsError,
}

/// `Page#protected_domain` (`page.rb:1571`): which of the direct and parent
/// protected domains (both of the page owner) covers the page.
pub fn covering_domain<'a>(
    direct: Option<&'a ProtectedDomain>,
    parent: Option<&'a ProtectedDomain>,
) -> Option<&'a ProtectedDomain> {
    if let Some(d) = direct.filter(|d| d.state == DomainState::Verified) {
        return Some(d);
    }
    if let Some(p) = parent.filter(|p| p.state == DomainState::Verified) {
        return Some(p);
    }
    if let (Some(d), Some(p)) = (direct, parent) {
        if d.state == DomainState::Pending && p.state == DomainState::Pending {
            return Some(if p.unverified_at > d.unverified_at { p } else { d });
        }
    }
    direct.or(parent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_name::SimpleDomainNames;

    fn domain(state: DomainState) -> ProtectedDomain {
        let n = SimpleDomainNames::default();
        let mut d = ProtectedDomain::new(&n, DomainOwner { id: 1, login: "octo".into() }, "example.com", "abc".into());
        d.state = state;
        d
    }

    #[test]
    fn txt_key() {
        let d = domain(DomainState::Unverified);
        assert_eq!(d.dns_txt_key(), "_gitvault-pages-challenge-octo.example.com");
        assert_eq!(d.dns_txt_key_copy_challenge(&SimpleDomainNames::default()), "_gitvault-pages-challenge-octo");
    }

    #[test]
    fn verification_transitions() {
        let mut d = domain(DomainState::Unverified);
        assert!(d.verify(VerifyStatus::Verified, 10).is_ok());
        assert_eq!(d.state, DomainState::Verified);
        assert_eq!(d.last_verified_at, Some(10));
        let msg = d.verify(VerifyStatus::DnsRecordNotFound, 20).unwrap_err();
        assert_eq!(msg, "We couldn't find the TXT record. Note that DNS changes can take up to 24 hours.");
        assert_eq!(d.state, DomainState::Pending);
        assert_eq!(d.unverified_at, Some(20 + UNVERIFIED_GRACE));
        d.verify(VerifyStatus::NoDomain, 30 + UNVERIFIED_GRACE).unwrap_err();
        assert_eq!(d.state, DomainState::Unverified);
    }

    #[test]
    fn name_rules() {
        let n = SimpleDomainNames::default();
        assert!(validate_name(&n, "example.com", false).is_empty());
        let e = validate_name(&n, "www.example.com", false);
        assert_eq!(e, vec![("domain", "cannot start with a 'www' prefix. Verify your root domain instead.")]);
        assert!(validate_name(&n, "x.gitvault.io", false).contains(&("domain", "cannot end with gitvault.io.")));
        assert!(validate_name(&n, "1.2.3.4", false).contains(&("domain", "cannot be an ip address.")));
        assert!(validate_name(&n, "example.com", true).contains(&("name", "has already been added")));
    }

    #[test]
    fn covering() {
        let v = domain(DomainState::Verified);
        let p = domain(DomainState::Pending);
        assert_eq!(covering_domain(Some(&p), Some(&v)), Some(&v));
        assert_eq!(covering_domain(None, Some(&p)), Some(&p));
    }
}
