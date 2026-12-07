//! The `TokenStore` port and an in-memory adapter.
//!
//! Tokens are looked up by their hash (`OauthAccess.find_by(hashed_token:)`).
//! The store never sees a raw token.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::format::{ct_eq, TokenKind};
use crate::token::{StoredToken, ACCESS_THROTTLING_SECS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The backing store could not answer. Authentication fails closed.
    Unavailable,
    /// A token with this hash already exists.
    Conflict,
}

/// Persistence for tokens. Synchronous because `Authenticator` is.
pub trait TokenStore: Send + Sync {
    /// The token whose `hashed_token` equals `hashed`, if any.
    fn find_by_hash(&self, hashed: &str) -> Result<Option<StoredToken>, StoreError>;

    fn insert(&self, token: StoredToken) -> Result<(), StoreError>;

    /// Revokes the token with this hash. Classic PATs keep their record with
    /// `expires_at = now` (`revoke_personal_access_token!`); other kinds are
    /// destroyed, as the legacy revocation jobs do. Returns whether a token
    /// was found.
    fn revoke_by_hash(&self, hashed: &str, now: u64) -> Result<bool, StoreError>;

    /// Records a use (`OauthAccess#bump!`): writes `accessed_at = now` only if
    /// it is unset or older than the throttling period.
    fn bump(&self, id: u64, now: u64) -> Result<(), StoreError>;

    /// Revokes every token acting as `actor` (password reset), with the
    /// semantics of [`TokenStore::revoke_by_hash`] per token.
    ///
    /// # Parameters:
    /// - `actor`: the user id.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// How many tokens were revoked.
    ///
    /// # Errors
    /// `Unavailable` by default: a store that cannot revoke by user makes
    /// the caller fail closed (a reset is refused rather than leaving
    /// tokens alive).
    fn revoke_all_for_actor(&self, _actor: u64, _now: u64) -> Result<u64, StoreError> {
        Err(StoreError::Unavailable)
    }
}

/// In-memory `TokenStore` for tests.
#[derive(Default)]
pub struct MemTokenStore {
    by_hash: Mutex<HashMap<String, StoredToken>>,
}

impl MemTokenStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of a token by id (tests).
    pub fn get(&self, id: u64) -> Option<StoredToken> {
        self.by_hash.lock().unwrap().values().find(|t| t.id == id).cloned()
    }
}

impl TokenStore for MemTokenStore {
    fn find_by_hash(&self, hashed: &str) -> Result<Option<StoredToken>, StoreError> {
        let map = self.by_hash.lock().map_err(|_| StoreError::Unavailable)?;
        // The map lookup plays the role of the indexed column; the final
        // comparison is constant time.
        Ok(map
            .get(hashed)
            .filter(|t| ct_eq(t.hashed_token.as_bytes(), hashed.as_bytes()))
            .cloned())
    }

    fn insert(&self, token: StoredToken) -> Result<(), StoreError> {
        let mut map = self.by_hash.lock().map_err(|_| StoreError::Unavailable)?;
        if map.contains_key(&token.hashed_token) {
            return Err(StoreError::Conflict);
        }
        map.insert(token.hashed_token.clone(), token);
        Ok(())
    }

    fn revoke_by_hash(&self, hashed: &str, now: u64) -> Result<bool, StoreError> {
        let mut map = self.by_hash.lock().map_err(|_| StoreError::Unavailable)?;
        let Some(t) = map.get_mut(hashed) else { return Ok(false) };
        if t.kind == TokenKind::ClassicPat {
            t.expires_at = Some(now);
        } else {
            map.remove(hashed);
        }
        Ok(true)
    }

    fn revoke_all_for_actor(&self, actor: u64, now: u64) -> Result<u64, StoreError> {
        let mut map = self.by_hash.lock().map_err(|_| StoreError::Unavailable)?;
        let mut n = 0;
        map.retain(|_, t| {
            if t.actor_id != actor || t.expired(now) {
                return true;
            }
            n += 1;
            if t.kind == TokenKind::ClassicPat {
                t.expires_at = Some(now);
                true
            } else {
                false
            }
        });
        Ok(n)
    }

    fn bump(&self, id: u64, now: u64) -> Result<(), StoreError> {
        let mut map = self.by_hash.lock().map_err(|_| StoreError::Unavailable)?;
        if let Some(t) = map.values_mut().find(|t| t.id == id) {
            let threshold = now.saturating_sub(ACCESS_THROTTLING_SECS);
            if t.accessed_at.is_none_or(|a| a < threshold) {
                t.accessed_at = Some(now);
            }
        }
        Ok(())
    }
}
