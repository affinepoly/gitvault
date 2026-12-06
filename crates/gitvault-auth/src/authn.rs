//! `gitvault_core::auth::Authenticator` over a `TokenStore`.
//!
//! Legacy flow: `AccessTokens.try_auth` / `access_token_authenticate`
//! (`packages/access_tokens/app/public/access_tokens.rb:136-232`) dispatches on
//! the token pattern, looks the token up by its hash, rejects expired tokens
//! (`OauthAccess#expired?`) and bumps `accessed_at` (`OauthAccess#bump`).
//!
//! Raw tokens are hashed immediately and never logged or stored.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use gitvault_core::auth::{AuthError, Authenticator, Principal};

use crate::format::{self, TokenKind};
use crate::scopes;
use crate::store::TokenStore;
use crate::token::{FineGrantedAccess, TokenAccess};

/// Unix-seconds clock, injectable for tests.
pub trait Clock: Send + Sync {
    fn now(&self) -> u64;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
    }
}

/// A settable clock for tests.
#[derive(Debug, Default)]
pub struct FixedClock(pub AtomicU64);

impl FixedClock {
    pub fn at(secs: u64) -> Self {
        Self(AtomicU64::new(secs))
    }
    pub fn set(&self, secs: u64) {
        self.0.store(secs, Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// What the API layer needs about the authenticating token (response headers,
/// scope checks). Contains no secret material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenInfo {
    pub token_id: u64,
    pub actor_id: u64,
    pub kind: TokenKind,
    /// `OauthAccess#access_level`: known scopes without `offline_access`.
    /// `None` for fine-grained tokens.
    pub scopes: Option<Vec<String>>,
    pub fine_grained: Option<FineGrantedAccess>,
    /// Unix seconds.
    pub expires_at: Option<u64>,
}

impl TokenInfo {
    /// Does this token satisfy one of the endpoint's accepted scopes? Always
    /// true for fine-grained tokens, which are checked by permission instead.
    pub fn has_any_scope(&self, accepted: &[&str]) -> bool {
        match &self.scopes {
            Some(s) => scopes::satisfies_any(s, accepted),
            None => true,
        }
    }
}

pub struct TokenAuthenticator<S, C = SystemClock> {
    store: S,
    clock: C,
}

impl<S: TokenStore> TokenAuthenticator<S, SystemClock> {
    pub fn new(store: S) -> Self {
        Self { store, clock: SystemClock }
    }
}

impl<S: TokenStore, C: Clock> TokenAuthenticator<S, C> {
    pub fn with_clock(store: S, clock: C) -> Self {
        Self { store, clock }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn clock(&self) -> &C {
        &self.clock
    }

    /// Authenticates a raw token and returns its metadata.
    pub fn authenticate_token(&self, raw: &str) -> Result<TokenInfo, AuthError> {
        let kind = format::classify(raw).ok_or(AuthError::BadCredentials)?;
        if !format::valid_checksum(kind, raw) {
            return Err(AuthError::BadCredentials);
        }
        let hashed = format::hash_token(raw);
        // A store failure fails closed (fundamental 07, decision 2).
        let token = self
            .store
            .find_by_hash(&hashed)
            .map_err(|_| AuthError::BadCredentials)?
            .ok_or(AuthError::BadCredentials)?;
        if token.kind != kind {
            return Err(AuthError::BadCredentials);
        }
        let now = self.clock.now();
        if token.expired(now) {
            return Err(AuthError::BadCredentials);
        }
        if !token.bumped_within_throttling_period(now) {
            // Best effort, as the legacy bump job is.
            let _ = self.store.bump(token.id, now);
        }
        let (scopes, fine_grained) = match &token.access {
            TokenAccess::Scopes(s) => (Some(scopes::access_level_from(s)), None),
            TokenAccess::FineGrained(g) => (None, Some(g.clone())),
        };
        Ok(TokenInfo {
            token_id: token.id,
            actor_id: token.actor_id,
            kind,
            scopes,
            fine_grained,
            expires_at: token.expires_at,
        })
    }
}

impl<S: TokenStore, C: Clock> Authenticator for TokenAuthenticator<S, C> {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError> {
        match credential {
            None => Ok(Principal::Anonymous),
            Some(raw) => self
                .authenticate_token(raw)
                .map(|info| Principal::Actor { id: info.actor_id }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::generate_oauth;
    use crate::store::MemTokenStore;
    use crate::token::StoredToken;

    fn setup(exp: Option<u64>) -> (TokenAuthenticator<MemTokenStore, FixedClock>, String) {
        let store = MemTokenStore::new();
        let t = generate_oauth(TokenKind::ClassicPat);
        store
            .insert(StoredToken {
                id: 7,
                actor_id: 99,
                kind: TokenKind::ClassicPat,
                hashed_token: t.hashed.clone(),
                token_last_eight: t.last_eight.clone(),
                access: TokenAccess::Scopes(vec!["repo".into(), "offline_access".into()]),
                expires_at: exp,
                accessed_at: None,
                created_at: 0,
                app_token_expiration_enabled: false,
            })
            .unwrap();
        (TokenAuthenticator::with_clock(store, FixedClock::at(1_000)), t.raw)
    }

    #[test]
    fn authenticates_and_bumps() {
        let (a, raw) = setup(Some(2_000));
        assert_eq!(a.authenticate(Some(&raw)), Ok(Principal::Actor { id: 99 }));
        assert_eq!(a.authenticate(None), Ok(Principal::Anonymous));
        let info = a.authenticate_token(&raw).unwrap();
        assert_eq!(info.scopes, Some(vec!["repo".to_string()]));
        assert!(info.has_any_scope(&["public_repo"]));
        assert_eq!(a.store().get(7).unwrap().accessed_at, Some(1_000));
    }

    #[test]
    fn rejects_expired_revoked_unknown_and_bad_checksum() {
        let (a, raw) = setup(Some(2_000));
        a.clock().set(2_000);
        assert_eq!(a.authenticate(Some(&raw)), Err(AuthError::BadCredentials));
        let (a, raw) = setup(None);
        a.store().revoke_by_hash(&format::hash_token(&raw), 1_000).unwrap();
        assert_eq!(a.authenticate(Some(&raw)), Err(AuthError::BadCredentials));
        assert_eq!(a.authenticate(Some("nope")), Err(AuthError::BadCredentials));
        let other = generate_oauth(TokenKind::ClassicPat).raw;
        assert_eq!(a.authenticate(Some(&other)), Err(AuthError::BadCredentials));
        let mut forged = raw.clone();
        forged.replace_range(39..40, if raw.ends_with('A') { "B" } else { "A" });
        assert_eq!(a.authenticate(Some(&forged)), Err(AuthError::BadCredentials));
    }
}
