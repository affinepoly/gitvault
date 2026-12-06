//! Stored records: accesses (codes and tokens), authorizations, refresh
//! tokens and device grants. Only hashes of codes, tokens, refresh tokens
//! and device codes are stored.
//!
//! Legacy sources:
//! - `OauthAccess` (`packages/oauth_access_tokens/app/models/oauth_access.rb`):
//!   `CODE_BYTES = 10` / `CODE_PATTERN` (:32-36), `grant` (:511-556),
//!   `redeem` (:597-628), `reset_without_expiry` (:639-678),
//!   `reset_with_expiry` (:686-733), `token_refreshable?` (:735-740),
//!   `DEFAULT_INSTALLATION_TOKEN_EXPIRY = 8.hours` (:51, :795-800).
//!   Legacy stores the code in plaintext; here only its hash is kept.
//! - `OauthAccessTokens::Domain::CODE_EXPIRY = 10.minutes` (`domain.rb:71`).
//! - `OauthAuthorization` and `OauthAccess#update_authorization`
//!   (`oauth_access.rb:1458-1477`): third-party accesses add their scopes to
//!   the authorization.
//! - `RefreshToken` (`packages/apps/app/models/refresh_token.rb`): `ghr_`,
//!   70 random alphanumerics and a 6-character Base62 CRC32 checksum,
//!   `DEFAULT_EXPIRY = MAX_EXPIRY = 6.months` (:7-23, :86-100, :210-225).
//! - `DeviceAuthorizationGrant` (`packages/apps/app/models/device_authorization_grant.rb`):
//!   `DEVICE_CODE_BYTES = 20`, `USER_CODE_BYTES = 4`, `USER_CODE_PATTERN`,
//!   `INTERVAL = 5`, `EXPIRATION_WINDOW = 15.minutes`, `GRANT_TYPE`
//!   (:5-22, :62-129).

use base64::Engine;
use sha2::{Digest, Sha256};

use gitvault_auth::format::{self, TokenKind};

use crate::client::ClientRef;
use crate::random;

/// `CODE_EXPIRY = 10.minutes`.
pub const CODE_EXPIRY_SECS: u64 = 600;
/// `CODE_BYTES`: `SecureRandom.hex(10)`.
pub const CODE_BYTES: usize = 10;
/// `DEFAULT_INSTALLATION_TOKEN_EXPIRY = 8.hours`: lifetime of an expiring
/// user token.
pub const USER_TOKEN_EXPIRY_SECS: u64 = 8 * 3600;
/// `RefreshToken::DEFAULT_EXPIRY = 6.months` (ActiveSupport months are
/// 30.436875 days).
pub const REFRESH_TOKEN_EXPIRY_SECS: u64 = 15_778_476;
/// `RefreshToken::TOKEN_PREFIX`.
pub const REFRESH_TOKEN_PREFIX: &str = "ghr_";
/// `RefreshToken::TOKEN_BYTES`.
pub const REFRESH_TOKEN_BYTES: usize = 70;
/// `RefreshToken::GRANT_TYPE`.
pub const REFRESH_GRANT_TYPE: &str = "refresh_token";
/// `DeviceAuthorizationGrant::GRANT_TYPE`.
pub const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The OAuth token exchange grant (`OauthAccessTokens.domain.token_exchange.grant_type`).
pub const TOKEN_EXCHANGE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
/// `DEVICE_CODE_BYTES`: `SecureRandom.hex(20)`.
pub const DEVICE_CODE_BYTES: usize = 20;
/// `USER_CODE_BYTES`: `SecureRandom.hex(4).upcase.insert(4, "-")`.
pub const USER_CODE_BYTES: usize = 4;
/// `INTERVAL`: minimum seconds between polls.
pub const DEVICE_INTERVAL_SECS: u64 = 5;
/// `EXPIRATION_WINDOW = 15.minutes`.
pub const DEVICE_EXPIRY_SECS: u64 = 900;

/// Base64 SHA-256, the form every secret here is stored in
/// (`DeviceAuthorizationGrant.hash_for`, `RefreshToken.hash_token`,
/// `AccessTokens.hash_token`).
pub fn hash(value: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(value.as_bytes()))
}

/// `OauthAccess.random_code`: 20 lowercase hex characters.
pub fn generate_code() -> String {
    random::hex(CODE_BYTES)
}

/// `CODE_PATTERN = /\A[a-f0-9]{20}\z/`.
pub fn valid_code_format(code: &str) -> bool {
    code.len() == 20 && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A generated refresh token: plaintext (shown once) and hash.
pub fn generate_refresh_token() -> (String, String) {
    let random = random::alphanumeric(REFRESH_TOKEN_BYTES);
    let token = format!("{REFRESH_TOKEN_PREFIX}{random}{}", format::oauth_checksum(&random));
    let hashed = hash(&token);
    (token, hashed)
}

/// `TOKEN_PATTERN_GR1 = /\Aghr_[a-zA-Z0-9]{76}\z/i`.
pub fn refresh_token_new_format(token: &str) -> bool {
    token.len() == 80
        && token.is_ascii()
        && token[..4].eq_ignore_ascii_case(REFRESH_TOKEN_PREFIX)
        && token[4..].bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `RefreshToken.valid_checksum?`.
pub fn refresh_token_valid_checksum(token: &str) -> bool {
    if token.len() < 7 || !token.is_ascii() {
        return false;
    }
    let provided = &token[token.len() - 6..];
    let body = token.split_once('_').map_or(token, |(_, b)| b);
    if body.len() <= 6 {
        return false;
    }
    let body = &body[..body.len() - 6];
    gitvault_auth::ct_eq(format::oauth_checksum(body).as_bytes(), provided.as_bytes())
}

/// `generate_device_code`: 40 hex characters.
pub fn generate_device_code() -> String {
    random::hex(DEVICE_CODE_BYTES)
}

/// `initialize_user_code`: `XXXX-XXXX` in upper-case hex.
pub fn generate_user_code() -> String {
    let h = random::hex(USER_CODE_BYTES).to_uppercase();
    format!("{}-{}", &h[..4], &h[4..])
}

/// `USER_CODE_PATTERN = /\A[A-Z0-9]{4}\-[A-Z0-9]{4}\z/`.
pub fn valid_user_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 9
        && b[4] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The token kind an app's user tokens have: `ghu_` for GitVault Apps,
/// `gho_` for OAuth apps.
pub fn token_kind(github_app: bool) -> TokenKind {
    if github_app {
        TokenKind::UserToServer
    } else {
        TokenKind::OAuth
    }
}

/// `OauthAccess`: one grant to one client for one user. It carries a code
/// until redeemed and a token once redeemed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthAccess {
    pub id: u64,
    pub client: ClientRef,
    pub user_id: u64,
    pub authorization_id: u64,
    pub scopes: Vec<String>,
    pub requested_scopes: Vec<String>,
    /// Hash of the temporary code; cleared on first lookup.
    pub code_hash: Option<String>,
    /// `requested_redirect_uri`: the redirect URI given at authorization,
    /// compared at the exchange.
    pub requested_redirect_uri: Option<String>,
    /// PKCE S256 challenge.
    pub code_challenge: Option<String>,
    pub hashed_token: Option<String>,
    pub token_last_eight: Option<String>,
    /// Unix seconds. Set only for refreshable tokens.
    pub expires_at: Option<u64>,
    /// The scoped installation of a scoped user-to-server token.
    pub installation_id: Option<u64>,
    /// Granted through the device flow (`access.device_authorization_grant`
    /// present): its refresh tokens are redeemable without a client secret
    /// (oauth_access_token_request.rb:259-268).
    pub via_device: bool,
    pub created_at: u64,
    pub updated_at: u64,
}

impl OAuthAccess {
    /// `token_refreshable?` for app tokens: `offline_access` was granted or
    /// the app expires user tokens.
    pub fn refreshable(&self, app_expires_tokens: bool) -> bool {
        self.scopes.iter().any(|s| s == gitvault_auth::scopes::OFFLINE_ACCESS) || app_expires_tokens
    }

    /// `access_level.join(",")`: the `scope` field of a token response.
    pub fn scope_string(&self) -> String {
        gitvault_auth::scopes::access_level_from(&self.scopes).join(",")
    }

    /// The code was issued more than `CODE_EXPIRY` ago.
    pub fn code_expired(&self, now: u64) -> bool {
        self.created_at < now.saturating_sub(CODE_EXPIRY_SECS)
    }

    /// Active for the application token API (`with_active_token`): has a
    /// token that has not expired.
    pub fn active(&self, app_expires_tokens: bool, now: u64) -> bool {
        self.hashed_token.is_some()
            && match self.expires_at {
                Some(exp) if self.refreshable(app_expires_tokens) => exp > now,
                _ => true,
            }
    }
}

/// `OauthAuthorization`: the user's standing consent for one client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthAuthorization {
    pub id: u64,
    pub client: ClientRef,
    pub user_id: u64,
    pub scopes: Vec<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// `RefreshToken`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshTokenRecord {
    pub id: u64,
    pub access_id: u64,
    pub hashed_token: String,
    pub expires_at: u64,
}

impl RefreshTokenRecord {
    /// `expired?`: `Time.now > expires_at`.
    pub fn expired(&self, now: u64) -> bool {
        now > self.expires_at
    }
}

/// `DeviceAuthorizationGrant`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceGrant {
    pub id: u64,
    pub client: ClientRef,
    pub hashed_device_code: String,
    pub device_code_last_eight: String,
    /// Cleared once the user approves or denies.
    pub user_code: Option<String>,
    pub scopes: Option<Vec<String>>,
    pub ip: String,
    pub expires_at: u64,
    /// The access created when the user approved (`claimed?`).
    pub access_id: Option<u64>,
    pub access_denied: bool,
    pub created_at: u64,
}

impl DeviceGrant {
    /// `expires_in`: whole seconds left.
    pub fn expires_in(&self, now: u64) -> i64 {
        self.expires_at as i64 - now as i64
    }

    /// `expired?`: `expires_in <= 0`.
    pub fn expired(&self, now: u64) -> bool {
        self.expires_in(now) <= 0
    }

    pub fn claimed(&self) -> bool {
        self.access_id.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let c = generate_code();
        assert!(valid_code_format(&c));
        let (t, h) = generate_refresh_token();
        assert_eq!(t.len(), 80);
        assert!(refresh_token_new_format(&t));
        assert!(refresh_token_valid_checksum(&t));
        assert_eq!(h, hash(&t));
        let mut bad = t.clone();
        bad.replace_range(10..11, if &t[10..11] == "a" { "b" } else { "a" });
        assert!(!refresh_token_valid_checksum(&bad));
        let u = generate_user_code();
        assert!(valid_user_code(&u), "{u}");
        assert!(!valid_user_code("abcd-1234"));
        assert_eq!(generate_device_code().len(), 40);
        assert_eq!(hash("abc"), "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
    }
}
