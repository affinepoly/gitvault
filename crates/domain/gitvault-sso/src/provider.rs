//! SAML SSO configuration per organization or enterprise.
//!
//! Legacy: `packages/external_identities/app/models/organization/saml_provider.rb`
//! (table `organization_saml_providers`), `business/saml_provider.rb`
//! (`business_saml_providers`), `saml_provider_settings_validator.rb` and
//! `saml_provider_algorithms.rb`.
//!
//! The IdP certificate is data: it is stored as given and only checked to be
//! an X.509 certificate (PEM or DER), as `OpenSSL::X509::Certificate.new`
//! does. Verifying assertion signatures with it is the
//! [`crate::assertion::AssertionVerifier`] port.

use crate::ids::{ProviderId, ProviderTarget};

/// `SESSION_LENGTH_IN_MINUTES_MIN` / `_MAX` (organization/saml_provider.rb:12-13).
pub const SESSION_LENGTH_IN_MINUTES_MIN: i64 = 30;
pub const SESSION_LENGTH_IN_MINUTES_MAX: i64 = 10080;

/// Seconds in a day: the default SSO session length (`1.day.from_now`).
pub const DEFAULT_SESSION_SECONDS: i64 = 86_400;

/// `SIGNATURE_METHOD_MAPPING` (saml_provider_algorithms.rb:10-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SignatureMethod {
    RsaSha1,
    #[default]
    RsaSha256,
    RsaSha384,
    RsaSha512,
}

impl SignatureMethod {
    pub fn uri(self) -> &'static str {
        match self {
            Self::RsaSha1 => "http://www.w3.org/2001/04/xmldsig-more#rsa-sha1",
            Self::RsaSha256 => "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256",
            Self::RsaSha384 => "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384",
            Self::RsaSha512 => "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512",
        }
    }

    /// The stored column value.
    pub fn code(self) -> u64 {
        match self {
            Self::RsaSha1 => 160,
            Self::RsaSha256 => 256,
            Self::RsaSha384 => 384,
            Self::RsaSha512 => 512,
        }
    }

    /// From the column; `0` (`USE_DEFAULT_SIGNATURE_MAPPING`) is the default
    /// (`set_default_signature_method`).
    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            0 => Some(Self::default()),
            160 => Some(Self::RsaSha1),
            256 => Some(Self::RsaSha256),
            384 => Some(Self::RsaSha384),
            512 => Some(Self::RsaSha512),
            _ => None,
        }
    }

    pub fn from_uri(uri: &str) -> Option<Self> {
        [Self::RsaSha1, Self::RsaSha256, Self::RsaSha384, Self::RsaSha512].into_iter().find(|m| m.uri() == uri)
    }
}

/// `DIGEST_METHOD_MAPPING` (saml_provider_algorithms.rb:20-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DigestMethod {
    Sha1,
    #[default]
    Sha256,
    Sha384,
    Sha512,
}

impl DigestMethod {
    pub fn uri(self) -> &'static str {
        match self {
            Self::Sha1 => "http://www.w3.org/2000/09/xmldsig#sha1",
            Self::Sha256 => "http://www.w3.org/2001/04/xmlenc#sha256",
            Self::Sha384 => "http://www.w3.org/2001/04/xmlenc#sha384",
            Self::Sha512 => "http://www.w3.org/2001/04/xmlenc#sha512",
        }
    }

    pub fn code(self) -> u64 {
        match self {
            Self::Sha1 => 160,
            Self::Sha256 => 256,
            Self::Sha384 => 384,
            Self::Sha512 => 512,
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            0 => Some(Self::default()),
            160 => Some(Self::Sha1),
            256 => Some(Self::Sha256),
            384 => Some(Self::Sha384),
            512 => Some(Self::Sha512),
            _ => None,
        }
    }

    pub fn from_uri(uri: &str) -> Option<Self> {
        [Self::Sha1, Self::Sha256, Self::Sha384, Self::Sha512].into_iter().find(|m| m.uri() == uri)
    }
}

/// `ENCRYPTION_METHOD_MAPPING` (saml_provider_algorithms.rb:30-36).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EncryptionMethod {
    Aes128Cbc,
    Aes192Cbc,
    #[default]
    Aes256Cbc,
}

impl EncryptionMethod {
    pub fn uri(self) -> &'static str {
        match self {
            Self::Aes128Cbc => "http://www.w3.org/2001/04/xmlenc#aes128-cbc",
            Self::Aes192Cbc => "http://www.w3.org/2001/04/xmlenc#aes192-cbc",
            Self::Aes256Cbc => "http://www.w3.org/2001/04/xmlenc#aes256-cbc",
        }
    }

    pub fn code(self) -> u64 {
        match self {
            Self::Aes128Cbc => 128,
            Self::Aes192Cbc => 192,
            Self::Aes256Cbc => 256,
        }
    }
}

/// `KEY_TRANSPORT_METHOD_MAPPING` (saml_provider_algorithms.rb:39-43): one
/// method, `rsa-oaep-mgf1p`.
pub const KEY_TRANSPORT_METHOD_URI: &str = "http://www.w3.org/2001/04/xmlenc#rsa-oaep-mgf1p";

/// `scim_provisioning_state` (business/saml_provider.rb:19).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ScimProvisioningState {
    #[default]
    Disabled,
    Enabled,
}

/// A SAML provider. Secrets (`secret`, `recovery_secret`, `encrypted_key`)
/// and recovery codes are not modelled here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SamlProvider {
    pub id: ProviderId,
    pub target: ProviderTarget,
    pub sso_url: String,
    pub issuer: Option<String>,
    /// PEM (or DER) text, stored as given.
    pub idp_certificate: String,
    pub signature_method: SignatureMethod,
    pub digest_method: DigestMethod,
    pub encrypted_assertions: bool,
    pub encryption_method: EncryptionMethod,
    pub disable_admin_demote: bool,
    /// Organization providers only (`organization_saml_providers.enforced`).
    /// An enterprise provider is enforced whenever it exists
    /// (`Business#saml_sso_enforced?` is `saml_sso_enabled?`).
    pub enforced: bool,
    /// Organization providers only.
    pub session_length_in_minutes: Option<i64>,
    /// Enterprise providers only.
    pub provisioning_enabled: bool,
    pub saml_deprovisioning_enabled: bool,
    pub scim_deprovisioning_enabled: bool,
    pub scim_provisioning_state: ScimProvisioningState,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
}

impl SamlProvider {
    /// A provider with legacy defaults (enum columns default to their
    /// `USE_DEFAULT_*` value, which `before_validation` rewrites).
    pub fn new(
        id: ProviderId,
        target: ProviderTarget,
        sso_url: impl Into<String>,
        idp_certificate: impl Into<String>,
        now: i64,
    ) -> Self {
        Self {
            id,
            target,
            sso_url: sso_url.into(),
            issuer: None,
            idp_certificate: idp_certificate.into(),
            signature_method: SignatureMethod::default(),
            digest_method: DigestMethod::default(),
            encrypted_assertions: false,
            encryption_method: EncryptionMethod::default(),
            disable_admin_demote: false,
            enforced: false,
            session_length_in_minutes: None,
            provisioning_enabled: false,
            saml_deprovisioning_enabled: false,
            scim_deprovisioning_enabled: false,
            scim_provisioning_state: ScimProvisioningState::Disabled,
            created_at: now,
            updated_at: now,
        }
    }

    /// Whether SAML SSO is enforced through this provider: the org flag, or
    /// always for an enterprise provider.
    pub fn is_enforced(&self) -> bool {
        match self.target {
            ProviderTarget::Org(_) => self.enforced,
            ProviderTarget::Business(_) => true,
        }
    }

    /// `default_session_expiration` (organization/saml_provider.rb:117-123,
    /// business/saml_provider.rb:183). `configurable` is the
    /// `org_saml_session_length_configurable` flag.
    pub fn default_session_expiration(&self, now: i64, configurable: bool) -> i64 {
        match (self.target, self.session_length_in_minutes) {
            (ProviderTarget::Org(_), Some(m)) if configurable => now + m * 60,
            _ => now + DEFAULT_SESSION_SECONDS,
        }
    }
}

/// One validation failure, `errors.add(attribute, message)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsError {
    pub attribute: &'static str,
    pub message: String,
}

impl SettingsError {
    fn new(attribute: &'static str, message: impl Into<String>) -> Self {
        Self { attribute, message: message.into() }
    }

    /// ActiveModel `full_message`: the humanized attribute and the message.
    pub fn full_message(&self) -> String {
        format!("{} {}", humanize(self.attribute), self.message)
    }
}

/// ActiveSupport `humanize` for column names: drops a trailing `_id`,
/// underscores to spaces, first letter capitalized.
pub fn humanize(attribute: &str) -> String {
    let base = attribute.strip_suffix("_id").unwrap_or(attribute).replace('_', " ");
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// What the validators need beyond the record.
#[derive(Clone, Debug, Default)]
pub struct SettingsContext<'a> {
    /// The stored provider when updating, for the "must be tested" rule.
    pub previous: Option<&'a SamlProvider>,
    /// `user_that_must_test_settings` was set (the settings form does this).
    pub must_test: bool,
    /// `successfully_tested_by?(user)`: a successful test with exactly these
    /// `sso_url`, `issuer` and `idp_certificate` exists.
    pub tested: bool,
    /// The enterprise has OIDC single sign-on (`business.oidc_enabled?`).
    pub business_oidc_enabled: bool,
}

/// Every validation of the provider, in legacy order:
/// `SamlProviderSettingsValidator` (sso_url, idp_certificate, tested
/// settings), then the per-class validations.
pub fn validate(p: &SamlProvider, ctx: &SettingsContext<'_>) -> Vec<SettingsError> {
    let mut errors = Vec::new();
    if !valid_sso_url(&p.sso_url) {
        errors.push(SettingsError::new("sso_url", "must be a valid URL"));
    }
    if !is_x509_certificate(&p.idp_certificate) {
        errors.push(SettingsError::new("idp_certificate", "must be a valid X509 formatted certificate"));
    }
    if ctx.must_test {
        for attr in untested_changes(ctx.previous, p) {
            if !ctx.tested {
                errors.push(SettingsError::new(attr, "new configurations must be tested before saving"));
            }
        }
    }
    match p.target {
        ProviderTarget::Org(_) => {
            // organization/saml_provider.rb:43
            if let Some(m) = p.session_length_in_minutes {
                if m < SESSION_LENGTH_IN_MINUTES_MIN {
                    errors.push(SettingsError::new(
                        "session_length_in_minutes",
                        format!("must be greater than or equal to {SESSION_LENGTH_IN_MINUTES_MIN}"),
                    ));
                } else if m > SESSION_LENGTH_IN_MINUTES_MAX {
                    errors.push(SettingsError::new(
                        "session_length_in_minutes",
                        format!("must be less than or equal to {SESSION_LENGTH_IN_MINUTES_MAX}"),
                    ));
                }
            }
        }
        ProviderTarget::Business(_) => {
            // business/saml_provider.rb:195-204
            if !p.provisioning_enabled && p.saml_deprovisioning_enabled {
                errors.push(SettingsError::new(
                    "saml_deprovisioning_enabled",
                    "Please enable SAML user provisioning before enabling SAML user deprovisioning",
                ));
            }
            // business/saml_provider.rb:36-37
            for (attr, value) in [("sso_url", Some(p.sso_url.as_str())), ("issuer", p.issuer.as_deref())] {
                let Some(v) = value else { continue };
                if v.chars().count() > 255 {
                    errors.push(SettingsError::new(attr, "is too long (maximum is 255 characters)"));
                }
                if v.chars().any(|c| c as u32 > 0xFFFF) {
                    errors.push(SettingsError::new(attr, "doesn't accept 4-byte Unicode"));
                }
            }
            // business/saml_provider.rb:215-220
            if ctx.business_oidc_enabled {
                errors.push(SettingsError::new("business_id", "cannot enable both SAML and OIDC single sign-on"));
            }
        }
    }
    errors
}

/// `validate_changed_settings_are_tested_by` (saml_provider_settings_validator.rb:30-41):
/// `sso_url`, `issuer` and `idp_certificate` that changed, ignoring
/// whitespace runs (`squish`). A new record counts every set attribute.
pub fn untested_changes(previous: Option<&SamlProvider>, next: &SamlProvider) -> Vec<&'static str> {
    let pairs: [(&'static str, Option<&str>, Option<&str>); 3] = [
        ("sso_url", previous.map(|p| p.sso_url.as_str()), Some(next.sso_url.as_str())),
        ("issuer", previous.and_then(|p| p.issuer.as_deref()), next.issuer.as_deref()),
        ("idp_certificate", previous.map(|p| p.idp_certificate.as_str()), Some(next.idp_certificate.as_str())),
    ];
    pairs
        .into_iter()
        .filter(|(_, old, new)| old != new && old.map(squish) != new.map(squish))
        .map(|(attr, _, _)| attr)
        .collect()
}

/// ActiveSupport `squish`.
pub fn squish(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Platform::Scalars::URI.coerce_isolated_input` (Addressable, after
/// `strip`) with a host and an `http` or `https` scheme. Addressable keeps
/// the scheme's case, so `HTTPS://` is not accepted.
pub fn valid_sso_url(s: &str) -> bool {
    let s = s.trim();
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') {
        return false;
    }
    url::Url::parse(s).ok().and_then(|u| u.host_str().map(|h| !h.is_empty())).unwrap_or(false)
}

/// `OpenSSL::X509::Certificate.new(value)` succeeds: the first PEM
/// certificate block, or the bytes as DER, decode to the X.509
/// `Certificate` shape (a sequence of the TBS certificate sequence, the
/// signature algorithm sequence and the signature bit string).
pub fn is_x509_certificate(s: &str) -> bool {
    let der = match pem::parse(s) {
        Ok(block) if matches!(block.tag(), "CERTIFICATE" | "X509 CERTIFICATE" | "TRUSTED CERTIFICATE") => {
            block.into_contents()
        }
        Ok(_) => return false,
        Err(_) => s.as_bytes().to_vec(),
    };
    certificate_shape(&der)
}

fn certificate_shape(der: &[u8]) -> bool {
    use simple_asn1::ASN1Block;
    let Ok(blocks) = simple_asn1::from_der(der) else { return false };
    let [ASN1Block::Sequence(_, parts)] = blocks.as_slice() else { return false };
    match parts.as_slice() {
        [ASN1Block::Sequence(_, tbs), ASN1Block::Sequence(_, _), ASN1Block::BitString(_, _, _)] => tbs.len() >= 6,
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ids::{BusinessId, OrgId};

    /// A self-signed test certificate (RSA 1024, CN=idp.example.com).
    pub const CERT: &str = "-----BEGIN CERTIFICATE-----
MIICEDCCAXmgAwIBAgIUN5WByU/0X6uq65agdzsD4+ze4fkwDQYJKoZIhvcNAQEL
BQAwGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMB4XDTI2MTIwNjE0NTQwMloX
DTM2MTIwMzE0NTQwMlowGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMIGfMA0G
CSqGSIb3DQEBAQUAA4GNADCBiQKBgQDeLs4ZXHgucprsN0HV+M+U84+4RYzCtjbl
YzWf8zsZYah5/TP402/lSOVN8qo4mGzHGWYqQ/BfEyVYvo9Ps2kO8xmHbzuvxj63
9UqTzSW8ZyIjt3mzWhPnUgpdxS3jzjIl0n9uHVSnwUeJnIXj72+0wvJi1diXXxkP
Iu2gedZKOwIDAQABo1MwUTAdBgNVHQ4EFgQUF+miDfpyOuMa+N9DzLdxipq2xNww
HwYDVR0jBBgwFoAUF+miDfpyOuMa+N9DzLdxipq2xNwwDwYDVR0TAQH/BAUwAwEB
/zANBgkqhkiG9w0BAQsFAAOBgQAh01EKQF5c7MTrJ5nP52mHzwKwcwFmr/TTGLW2
izO/ovfV32GgapUSg72+RJ2Lxz1mxmQ23UzbI1DTl0KRE1iFcbCfxxWJtezXRTri
XxP1XGW68oi6P6aZ4pS1SHSZzv5O04zdPY0J0W1dvRPNDUYc9Tr/lGFYC0gMC+tX
U5DigQ==
-----END CERTIFICATE-----";

    fn org_provider() -> SamlProvider {
        SamlProvider::new(ProviderId(1), ProviderTarget::Org(OrgId(1)), "https://idp.example.com/sso", CERT, 0)
    }

    #[test]
    fn certificate_is_data_checked_for_shape() {
        assert!(is_x509_certificate(CERT));
        assert!(!is_x509_certificate("not a cert"));
        assert!(!is_x509_certificate("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----"));
    }

    #[test]
    fn sso_url_rules() {
        assert!(valid_sso_url(" https://idp.example.com/saml "));
        assert!(valid_sso_url("http://localhost:8080"));
        assert!(!valid_sso_url("HTTPS://idp.example.com"));
        assert!(!valid_sso_url("ftp://idp.example.com"));
        assert!(!valid_sso_url("https:///path"));
        assert!(!valid_sso_url("idp.example.com"));
    }

    #[test]
    fn validation_messages() {
        let mut p = org_provider();
        p.sso_url = "nope".into();
        p.idp_certificate = "nope".into();
        p.session_length_in_minutes = Some(10);
        let msgs: Vec<String> =
            validate(&p, &SettingsContext::default()).iter().map(SettingsError::full_message).collect();
        assert_eq!(
            msgs,
            [
                "Sso url must be a valid URL",
                "Idp certificate must be a valid X509 formatted certificate",
                "Session length in minutes must be greater than or equal to 30",
            ]
        );
        assert!(validate(&org_provider(), &SettingsContext::default()).is_empty());
    }

    #[test]
    fn changed_settings_must_be_tested() {
        let old = org_provider();
        let mut new = old.clone();
        new.sso_url = "https://idp.example.com/sso ".into();
        assert!(untested_changes(Some(&old), &new).is_empty(), "squish ignores whitespace");
        new.issuer = Some("urn:idp".into());
        let ctx = SettingsContext { previous: Some(&old), must_test: true, tested: false, ..Default::default() };
        let msgs: Vec<String> = validate(&new, &ctx).iter().map(SettingsError::full_message).collect();
        assert_eq!(msgs, ["Issuer new configurations must be tested before saving"]);
        let ctx = SettingsContext { tested: true, ..ctx };
        assert!(validate(&new, &ctx).is_empty());
    }

    #[test]
    fn business_rules() {
        let mut p = SamlProvider::new(ProviderId(1), ProviderTarget::Business(BusinessId(1)), "https://x.io", CERT, 0);
        p.saml_deprovisioning_enabled = true;
        p.issuer = Some("\u{1F600}".into());
        let ctx = SettingsContext { business_oidc_enabled: true, ..Default::default() };
        let msgs: Vec<String> = validate(&p, &ctx).iter().map(SettingsError::full_message).collect();
        assert_eq!(
            msgs,
            [
                "Saml deprovisioning enabled Please enable SAML user provisioning before enabling SAML user deprovisioning",
                "Issuer doesn't accept 4-byte Unicode",
                "Business cannot enable both SAML and OIDC single sign-on",
            ]
        );
        assert!(p.is_enforced());
    }

    #[test]
    fn algorithms_and_sessions() {
        assert_eq!(SignatureMethod::from_code(0), Some(SignatureMethod::RsaSha256));
        assert_eq!(DigestMethod::from_uri("http://www.w3.org/2000/09/xmldsig#sha1"), Some(DigestMethod::Sha1));
        let mut p = org_provider();
        p.session_length_in_minutes = Some(60);
        assert_eq!(p.default_session_expiration(100, true), 100 + 3600);
        assert_eq!(p.default_session_expiration(100, false), 100 + DEFAULT_SESSION_SECONDS);
    }
}
