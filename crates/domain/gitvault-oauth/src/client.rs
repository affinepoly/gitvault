//! OAuth clients: OAuth apps and the OAuth side of GitVault Apps.
//!
//! Legacy sources:
//! - `OauthApplication` (`packages/app_security/app/models/oauth_application.rb`):
//!   client id formats (:35-63), `validate_client_secret` (:709-718),
//!   `generate_client_secret` (:726-732), `max_client_secrets_reached?`
//!   (:734-736), `user_token_expiration_enabled?` (:705-707),
//!   `strict_callback_url_validation?` (:1047-1049), `valid_callback_url?`
//!   (:1188-1196), `check_application_url` (:1178-1186).
//! - `Integration` client ids (`packages/apps/app/models/integration.rb:54-93`)
//!   and `MAX_APPLICATION_CALLBACK_URLS` (:117, :368-372).
//! - `OauthAccess::ClientId` (`packages/oauth_access_tokens/app/models/oauth_access/client_id.rb`):
//!   generation (:210-244) and recognition (:257-269).
//! - `OauthApplicationClientSecret` (`packages/app_security/app/models/oauth_application_client_secret.rb`):
//!   `MAX_SECRETS = 5`, 40 hex characters, Base64 SHA-256 hash, last eight,
//!   access throttling, last-secret protection (:21-121).
//! - `IntegrationUrlValidator` (`integration_url_validator.rb:7-77`):
//!   GitVault App callback URLs are always validated strictly.

use base64::Engine;
use sha2::{Digest, Sha256};

use crate::random;
use crate::redirect::{self, CallbackUrl, MatchingStrategy};

/// Which model the client is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClientKind {
    /// `OauthApplication`.
    OAuthApp,
    /// `Integration` (a GitVault App).
    GitVaultApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientRef {
    pub kind: ClientKind,
    pub id: u64,
}

/// `OauthApplicationClientSecret`. Only the hash and last eight are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientSecret {
    pub id: u64,
    /// `Digest::SHA256.base64digest(secret)`.
    pub secret_hash: String,
    pub secret_last_eight: String,
    pub creator_id: u64,
    pub created_at: u64,
    pub accessed_at: Option<u64>,
}

/// `MAX_SECRETS`.
pub const MAX_SECRETS: usize = 5;
/// `SECRET_HEX_LENGTH`: `SecureRandom.hex(20)`, 40 characters.
pub const SECRET_HEX_BYTES: usize = 20;
/// `ACCESS_THROTTLING = 1.week`.
pub const SECRET_ACCESS_THROTTLING_SECS: u64 = 7 * 24 * 3600;
/// `Integration::MAX_APPLICATION_CALLBACK_URLS`.
pub const MAX_APPLICATION_CALLBACK_URLS: usize = 10;
/// `OauthApplication::INVALID_URL_MESSAGE` / `Integration::INVALID_URL_MESSAGE`.
pub const INVALID_URL_MESSAGE: &str = "must be a valid URL";

/// `OauthApplicationClientSecret.hash_for`.
pub fn hash_secret(secret: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(secret.as_bytes()))
}

/// A freshly generated secret: shown once, redacted from `Debug`.
pub struct NewSecret {
    pub plaintext: String,
    pub record: ClientSecret,
}

impl std::fmt::Debug for NewSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewSecret").field("plaintext", &"[REDACTED]").field("record", &self.record).finish()
    }
}

/// Client secret management errors (legacy `errors.add` messages).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretError {
    /// `limit_secrets` (:117-121).
    Limit,
    /// `prevent_last_key_deletion` (:107-115).
    LastSecret,
    NotFound,
}

impl SecretError {
    pub fn message(&self) -> String {
        match self {
            SecretError::Limit => format!("Only {MAX_SECRETS} client secrets are allowed per application."),
            SecretError::LastSecret => "You cannot delete the only secret. Generate a new secret first.".into(),
            SecretError::NotFound => "Not Found".into(),
        }
    }
}

/// An OAuth client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthClient {
    pub client: ClientRef,
    /// The client id (`key`), unique case-insensitively.
    pub client_id: String,
    pub name: String,
    /// The homepage (`url`).
    pub url: String,
    pub owner_id: u64,
    /// `application_callback_urls`, in id order. The first is the default
    /// `callback_url`.
    pub callback_urls: Vec<CallbackUrl>,
    pub secrets: Vec<ClientSecret>,
    pub suspended: bool,
    /// `spammy?`: such apps are answered with 404.
    pub spammy: bool,
    /// `device_flow_enabled` column.
    pub device_flow_enabled: bool,
    /// `user_token_expiration_enabled?`: tokens expire after 8 hours and come
    /// with a refresh token.
    pub user_token_expiration_enabled: bool,
    /// `gitvault_owned?`.
    pub gitvault_owned: bool,
    /// `Apps::Privileged.capable?(:can_auto_approve_oauth_authorization)`.
    pub auto_approve: bool,
    /// The scopes pre-registered for auto-approved apps (`application.scopes`).
    pub registered_scopes: Vec<String>,
    /// `oauth_fragment_exempt?` (OAuth apps only).
    pub fragment_exempt: bool,
    /// `domain` (`set_domain`, oauth_application.rb:802-817), such as the
    /// Gist host for the seeded Gist app.
    pub domain: Option<String>,
}

impl OAuthClient {
    pub fn is_github_app(&self) -> bool {
        self.client.kind == ClientKind::GitVaultApp
    }

    /// `callback_url`: the first registered URL.
    pub fn callback_url(&self) -> Option<&str> {
        self.callback_urls.first().map(|c| c.url.as_str())
    }

    /// `can_send_callback_requests?` for GitVault Apps: has a callback URL.
    pub fn can_send_callback_requests(&self) -> bool {
        !self.callback_urls.is_empty()
    }

    /// `validate_client_secret`: constant-time against every stored hash.
    /// Returns the matching secret's id.
    pub fn match_secret(&self, plaintext: Option<&str>) -> Option<u64> {
        let plaintext = plaintext.filter(|p| !p.trim().is_empty())?;
        let hash = hash_secret(plaintext);
        let mut found = None;
        for s in &self.secrets {
            if gitvault_auth::ct_eq(s.secret_hash.as_bytes(), hash.as_bytes()) {
                found = Some(s.id);
            }
        }
        found
    }

    /// `generate_client_secret` with `limit_secrets`.
    pub fn generate_secret(&mut self, id: u64, creator_id: u64, now: u64) -> Result<NewSecret, SecretError> {
        if self.secrets.len() >= MAX_SECRETS {
            return Err(SecretError::Limit);
        }
        let plaintext = random::hex(SECRET_HEX_BYTES);
        let record = ClientSecret {
            id,
            secret_hash: hash_secret(&plaintext),
            secret_last_eight: gitvault_auth::format::last_eight(&plaintext),
            creator_id,
            created_at: now,
            accessed_at: None,
        };
        self.secrets.push(record.clone());
        Ok(NewSecret { plaintext, record })
    }

    /// Destroys a secret, refusing to remove the last one.
    pub fn remove_secret(&mut self, id: u64) -> Result<(), SecretError> {
        let idx = self.secrets.iter().position(|s| s.id == id).ok_or(SecretError::NotFound)?;
        if self.secrets.len() == 1 {
            return Err(SecretError::LastSecret);
        }
        self.secrets.remove(idx);
        Ok(())
    }

    /// `OauthApplicationClientSecret.access`: records use at most once a week.
    pub fn touch_secret(&mut self, id: u64, now: u64) {
        if let Some(s) = self.secrets.iter_mut().find(|s| s.id == id) {
            if s.accessed_at.is_none_or(|a| a <= now.saturating_sub(SECRET_ACCESS_THROTTLING_SECS)) {
                s.accessed_at = Some(now);
            }
        }
    }

    /// Callback URL validation on save. Returns the legacy error messages.
    pub fn validate_callback_urls(&self) -> Vec<String> {
        validate_callback_urls(self.client.kind, &self.callback_urls)
    }
}

/// Callback URL rules on save: presence, the GitVault App limit,
/// case-insensitive uniqueness, no 4-byte characters and
/// `IntegrationUrlValidator` (strict for GitVault Apps and strict-strategy
/// URLs: no reserved query keys, no fragment).
pub fn validate_callback_urls(kind: ClientKind, urls: &[CallbackUrl]) -> Vec<String> {
    let mut errors = Vec::new();
    if urls.is_empty() {
        errors.push("callback_url can't be blank".to_owned());
    }
    if kind == ClientKind::GitVaultApp && urls.len() > MAX_APPLICATION_CALLBACK_URLS {
        errors.push(format!("has too many callback urls (maximum is {MAX_APPLICATION_CALLBACK_URLS})"));
    }
    let mut seen: Vec<String> = Vec::new();
    for cb in urls {
        let folded = cb.url.to_lowercase();
        if seen.contains(&folded) {
            errors.push("url has already been taken".to_owned());
        }
        seen.push(folded);
        if cb.url.chars().any(|c| c.len_utf8() == 4) {
            errors.push("url doesn't accept 4-byte Unicode".to_owned());
            continue;
        }
        let strict = kind == ClientKind::GitVaultApp || cb.strategy == MatchingStrategy::Strict;
        if cb.url.trim().is_empty() || !redirect::valid_callback_url(&cb.url, strict) {
            errors.push(format!("url {INVALID_URL_MESSAGE}"));
        }
    }
    errors
}

/// Client id formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientIdType {
    V1,
    V2,
}

fn all_hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn all_lower_alnum_ci(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `client_id_type`: OAuth app v1 is 20 hex characters, v2 is `Ov2` and 17
/// alphanumerics; GitVault App v1 is `Iv1.` and 16 hex characters, v2 is
/// `Iv2` and 17 alphanumerics. All case-insensitive.
pub fn client_id_type(kind: ClientKind, s: &str) -> Option<ClientIdType> {
    let starts = |p: &str| s.len() >= p.len() && s[..p.len()].eq_ignore_ascii_case(p);
    match kind {
        ClientKind::OAuthApp => {
            if s.len() == 20 && all_hex(s) {
                Some(ClientIdType::V1)
            } else if s.len() == 20 && s.is_ascii() && starts("Ov2") && all_lower_alnum_ci(&s[3..]) {
                Some(ClientIdType::V2)
            } else {
                None
            }
        }
        ClientKind::GitVaultApp => {
            if s.len() == 20 && s.is_ascii() && starts("Iv1.") && all_hex(&s[4..]) {
                Some(ClientIdType::V1)
            } else if s.len() == 20 && s.is_ascii() && starts("Iv2") && all_lower_alnum_ci(&s[3..]) {
                Some(ClientIdType::V2)
            } else {
                None
            }
        }
    }
}

/// `OauthAccess::ClientId.client_id?` over both models.
pub fn is_client_id(s: &str) -> bool {
    client_id_type(ClientKind::OAuthApp, s).is_some() || client_id_type(ClientKind::GitVaultApp, s).is_some()
}

/// `generate_random_key`. `location` is the three-character
/// `opaque_generated_location_specifier` of the deployment (v2 only).
pub fn generate_client_id(kind: ClientKind, ty: ClientIdType, location: &str) -> String {
    match (kind, ty) {
        (ClientKind::OAuthApp, ClientIdType::V1) => random::hex(10),
        (ClientKind::OAuthApp, ClientIdType::V2) => format!("Ov2{location}{}", random::alphanumeric(14)),
        (ClientKind::GitVaultApp, ClientIdType::V1) => format!("Iv1.{}", random::hex(8)),
        (ClientKind::GitVaultApp, ClientIdType::V2) => format!("Iv2{location}{}", random::alphanumeric(14)),
    }
}

/// `opaque_generated_location_specifier`: the sum of the characters of the
/// SHA-256 hex digest of `deployed_to`, in base 36, left-padded with `0` to
/// three characters.
pub fn location_specifier(deployed_to: &str) -> String {
    let digest = Sha256::digest(deployed_to.as_bytes());
    let hexed: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let mut n: u64 = hexed.bytes().map(u64::from).sum();
    let mut digits = Vec::new();
    while n > 0 {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    digits.reverse();
    let s = String::from_utf8(digits).expect("ascii");
    format!("{s:0>3}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> OAuthClient {
        OAuthClient {
            client: ClientRef { kind: ClientKind::OAuthApp, id: 1 },
            client_id: "0123456789abcdef0123".into(),
            name: "app".into(),
            url: "https://a.com".into(),
            owner_id: 1,
            callback_urls: CallbackUrl::with_legacy_defaults(&["https://a.com/cb"]),
            secrets: vec![],
            suspended: false,
            spammy: false,
            device_flow_enabled: true,
            user_token_expiration_enabled: false,
            gitvault_owned: false,
            auto_approve: false,
            registered_scopes: vec![],
            fragment_exempt: false,
            domain: None,
        }
    }

    #[test]
    fn secrets_lifecycle() {
        let mut c = client();
        let s1 = c.generate_secret(1, 7, 100).unwrap();
        assert_eq!(s1.plaintext.len(), 40);
        assert!(all_hex(&s1.plaintext));
        assert_eq!(s1.record.secret_last_eight, s1.plaintext[32..]);
        assert!(!format!("{s1:?}").contains(&s1.plaintext));
        assert_eq!(c.match_secret(Some(&s1.plaintext)), Some(1));
        assert_eq!(c.match_secret(Some("nope")), None);
        assert_eq!(c.match_secret(Some("")), None);
        assert_eq!(c.match_secret(None), None);
        assert_eq!(c.remove_secret(1), Err(SecretError::LastSecret));
        for i in 2..=5 {
            c.generate_secret(i, 7, 100).unwrap();
        }
        assert_eq!(c.generate_secret(6, 7, 100).unwrap_err(), SecretError::Limit);
        assert_eq!(SecretError::Limit.message(), "Only 5 client secrets are allowed per application.");
        c.remove_secret(1).unwrap();
        assert_eq!(c.match_secret(Some(&s1.plaintext)), None);
        c.touch_secret(2, 1000);
        assert_eq!(c.secrets[0].accessed_at, Some(1000));
        c.touch_secret(2, 2000);
        assert_eq!(c.secrets[0].accessed_at, Some(1000));
    }

    #[test]
    fn client_ids() {
        assert_eq!(client_id_type(ClientKind::OAuthApp, "0123456789ABCDEF0123"), Some(ClientIdType::V1));
        assert_eq!(client_id_type(ClientKind::OAuthApp, "Ov23li0123456789abcd"), Some(ClientIdType::V2));
        assert_eq!(client_id_type(ClientKind::GitVaultApp, "Iv1.0123456789abcdef"), Some(ClientIdType::V1));
        assert_eq!(client_id_type(ClientKind::GitVaultApp, "Iv23li0123456789abcd"), Some(ClientIdType::V2));
        assert_eq!(client_id_type(ClientKind::OAuthApp, "Iv1.0123456789abcdef"), None);
        for (k, t) in [
            (ClientKind::OAuthApp, ClientIdType::V1),
            (ClientKind::OAuthApp, ClientIdType::V2),
            (ClientKind::GitVaultApp, ClientIdType::V1),
            (ClientKind::GitVaultApp, ClientIdType::V2),
        ] {
            let id = generate_client_id(k, t, &location_specifier("production"));
            assert_eq!(client_id_type(k, &id), Some(t), "{id}");
        }
        assert_eq!(location_specifier("x").len(), 3);
    }

    #[test]
    fn callback_validation() {
        let ok = CallbackUrl::with_legacy_defaults(&["https://a.com/cb"]);
        assert!(validate_callback_urls(ClientKind::OAuthApp, &ok).is_empty());
        let dup = CallbackUrl::with_legacy_defaults(&["https://a.com/cb", "https://A.com/cb"]);
        assert_eq!(validate_callback_urls(ClientKind::OAuthApp, &dup), vec!["url has already been taken"]);
        let frag = CallbackUrl::with_legacy_defaults(&["https://a.com/cb#x"]);
        assert!(validate_callback_urls(ClientKind::OAuthApp, &frag).is_empty());
        assert_eq!(validate_callback_urls(ClientKind::GitVaultApp, &frag), vec!["url must be a valid URL"]);
        let many: Vec<String> = (0..11).map(|i| format!("https://a.com/{i}")).collect();
        let many = CallbackUrl::with_legacy_defaults(&many);
        assert_eq!(validate_callback_urls(ClientKind::GitVaultApp, &many), vec!["has too many callback urls (maximum is 10)"]);
        assert_eq!(validate_callback_urls(ClientKind::OAuthApp, &[]), vec!["callback_url can't be blank"]);
    }
}
