//! Ports. Synchronous, like `gitvault_auth::TokenStore`, so the service can
//! keep the authentication token store in step without an async boundary.

use gitvault_core::StorageError;

use crate::client::{ClientRef, OAuthClient};
use crate::model::{DeviceGrant, OAuthAccess, OAuthAuthorization, RefreshTokenRecord};

/// Persistence for clients, accesses, authorizations, refresh tokens and
/// device grants (legacy tables `oauth_applications`,
/// `oauth_application_client_secrets`, `application_callback_urls`,
/// `oauth_accesses`, `oauth_authorizations`, `refresh_tokens`,
/// `device_authorization_grants`).
pub trait OAuthStore: Send + Sync {
    fn next_id(&self) -> u64;

    /// Case-insensitive lookup by client id (`find_by(key:)`, unique
    /// case-insensitively), over OAuth apps and GitVault Apps.
    fn client_by_client_id(&self, client_id: &str) -> Result<Option<OAuthClient>, StorageError>;
    fn client(&self, r: ClientRef) -> Result<Option<OAuthClient>, StorageError>;
    /// Insert or replace. `Conflict` if another client has the client id.
    fn save_client(&self, client: OAuthClient) -> Result<(), StorageError>;

    fn insert_access(&self, access: OAuthAccess) -> Result<(), StorageError>;
    fn access(&self, id: u64) -> Result<Option<OAuthAccess>, StorageError>;
    fn update_access(&self, access: OAuthAccess) -> Result<(), StorageError>;
    fn delete_access(&self, id: u64) -> Result<(), StorageError>;
    /// Atomically finds the access of `client` with this code hash and
    /// clears its code (`access_for_code`: "we invalidate the code as soon
    /// as possible", provider.rb:60-67). A second caller gets `None`.
    fn take_code(&self, client: ClientRef, code_hash: &str) -> Result<Option<OAuthAccess>, StorageError>;
    fn access_by_token_hash(&self, hashed: &str) -> Result<Option<OAuthAccess>, StorageError>;
    fn accesses_for_authorization(&self, authorization_id: u64) -> Result<Vec<OAuthAccess>, StorageError>;

    fn authorization_for(&self, user_id: u64, client: ClientRef) -> Result<Option<OAuthAuthorization>, StorageError>;
    fn authorization(&self, id: u64) -> Result<Option<OAuthAuthorization>, StorageError>;
    /// Every authorization a user granted (password reset revokes them).
    /// The default fails closed.
    fn authorizations_for_user(&self, _user_id: u64) -> Result<Vec<OAuthAuthorization>, StorageError> {
        Err(StorageError::Unavailable)
    }
    fn save_authorization(&self, a: OAuthAuthorization) -> Result<(), StorageError>;
    fn delete_authorization(&self, id: u64) -> Result<(), StorageError>;

    fn refresh_by_hash(&self, hashed: &str) -> Result<Option<RefreshTokenRecord>, StorageError>;
    fn refresh_for_access(&self, access_id: u64) -> Result<Option<RefreshTokenRecord>, StorageError>;
    /// Insert or replace the refresh token of an access (`has_one`).
    fn put_refresh(&self, r: RefreshTokenRecord) -> Result<(), StorageError>;
    /// Compare-and-swap rotation (`RefreshToken#redeem` under `with_lock`):
    /// only succeeds if the stored hash is still `expected`.
    fn rotate_refresh(&self, id: u64, expected: &str, new_hash: &str, new_expires_at: u64) -> Result<bool, StorageError>;
    fn delete_refresh_for_access(&self, access_id: u64) -> Result<(), StorageError>;

    /// `Conflict` if the user code is taken (case-insensitive uniqueness).
    fn insert_device_grant(&self, g: DeviceGrant) -> Result<(), StorageError>;
    fn device_grant_by_hash(&self, client: ClientRef, hashed: &str) -> Result<Option<DeviceGrant>, StorageError>;
    fn device_grant_by_user_code(&self, user_code: &str) -> Result<Option<DeviceGrant>, StorageError>;
    fn update_device_grant(&self, g: DeviceGrant) -> Result<(), StorageError>;
}

/// The Redis-backed limiters the flows use.
pub trait RateLimits: Send + Sync {
    /// `IncrementalBackoffRateLimiter.check(key, interval:)`
    /// (`packages/apps/app/models/incremental_backoff_rate_limiter.rb:204-213`):
    /// reads the stored interval (0 if absent), stores `current + interval`
    /// with that many seconds to live, and is at the limit when the stored
    /// value was not 0. Returns `(at_limit, new_interval)`. Fails open.
    fn backoff_check(&self, key: &str, interval: u64, now: u64) -> (bool, u64);
    /// `rate_limit_increment(key, max_tries:, ttl:)`: counts a try and
    /// returns whether the key is at its limit.
    fn increment(&self, key: &str, max: u64, ttl: u64, now: u64) -> bool;
    /// `rate_limit_check(..., stealthy: true)`: at the limit without counting.
    fn at_limit(&self, key: &str, max: u64, now: u64) -> bool;
    /// `remove_rate_limit_key`.
    fn clear(&self, key: &str);
}

/// What the flows need to know about users.
pub trait Users: Send + Sync {
    /// `display_login`, for the `login` parameter of the authorize request.
    fn login(&self, user_id: u64) -> Option<String>;
    /// `user.can_authenticate_via_oauth?` (not suspended, not spammy...).
    fn can_authenticate_via_oauth(&self, user_id: u64) -> bool;
}
