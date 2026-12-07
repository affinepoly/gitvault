//! The browser side of SAML and OIDC sign-in: the request state that ties
//! an identity provider's answer to the browser that asked for it, the
//! SAML assertion replay cache, and the OIDC `state` and `nonce` checks.
//!
//! - SAML (`/orgs/{org}/saml/initiate` → IdP → `.../saml/consume`):
//!   [`SsoLogin::begin_saml`] issues a `RelayState`, an AuthnRequest id and
//!   a browser cookie; the server keeps only their hashes, for 65 minutes
//!   (legacy). [`SsoLogin::finish_saml`] takes the request once (a
//!   `RelayState` is single use), requires the same browser cookie,
//!   requires the assertion's `InResponseTo` to be that request's id
//!   (IdP-initiated assertions only where explicitly allowed), refuses
//!   expired assertions, and records the assertion id until its
//!   `NotOnOrAfter` so it can never be replayed.
//! - OIDC (`/enterprises/{slug}/oidc/initiate` → IdP →
//!   `POST /auth/oidc/callback`): [`SsoLogin::begin_oidc`] issues `state`,
//!   `nonce`, a PKCE verifier and a browser cookie; [`SsoLogin::finish_oidc`]
//!   takes the request by `state` once, requires the browser cookie, and
//!   requires the verified ID token's `nonce` to match.
//!
//! Verifying the SAML signature and the ID token's signature is the job of
//! the verifier ports ([`crate::assertion`]); this module never trusts an
//! assertion it did not get from one.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;
use gitvault_signin::secret::SecretToken;

use crate::assertion::VerifiedAssertion;
use crate::ids::ProviderTarget;

/// Which protocol a pending request belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SsoProtocol {
    /// SAML 2.0 (HTTP-Redirect request, HTTP-POST answer).
    Saml,
    /// OpenID Connect (authorization code with PKCE).
    Oidc,
}

/// A sign-in request waiting for the identity provider. Only hashes of
/// the browser-held values are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSsoRequest {
    /// The protocol of the request.
    pub protocol: SsoProtocol,
    /// Hash of the `RelayState` (SAML) or `state` (OIDC).
    pub state_hash: String,
    /// Hash of the browser cookie set when the request started.
    pub browser_hash: String,
    /// The SAML AuthnRequest id (`InResponseTo` must equal it).
    pub request_id: Option<String>,
    /// Hash of the OIDC `nonce`.
    pub nonce_hash: Option<String>,
    /// The OIDC PKCE verifier, sent with the code exchange.
    pub code_verifier: Option<String>,
    /// The organization or enterprise provider.
    pub target: ProviderTarget,
    /// A validated local path.
    pub return_to: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
}

/// Request state and the replay cache.
pub trait LoginStateStore: Send + Sync {
    /// Stores a pending request.
    ///
    /// # Parameters:
    /// - `request`: the request.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn put_request(&self, request: PendingSsoRequest) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Removes and returns the request with this state hash, atomically:
    /// of two concurrent callers, at most one gets it.
    ///
    /// # Parameters:
    /// - `state_hash`: hash of the `RelayState` or `state`.
    ///
    /// # Returns
    /// The request, if it existed.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn take_request(&self, state_hash: &str) -> impl Future<Output = Result<Option<PendingSsoRequest>, StorageError>> + Send;

    /// Records an assertion id until `until`, unless already recorded.
    ///
    /// # Parameters:
    /// - `key`: hash of the issuer and assertion id (44 characters).
    /// - `until`: Unix seconds; the entry may be dropped afterwards.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `true` the first time; `false` for a replay.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn claim_assertion(&self, key: &str, until: i64, now: i64) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// [`LoginStateStore`] in memory (one mutex, so every method is atomic).
#[derive(Default)]
pub struct MemLoginStateStore {
    inner: Mutex<(HashMap<String, PendingSsoRequest>, HashMap<String, i64>)>,
}

impl LoginStateStore for MemLoginStateStore {
    async fn put_request(&self, request: PendingSsoRequest) -> Result<(), StorageError> {
        let mut g = self.inner.lock().map_err(|_| StorageError::Unavailable)?;
        g.0.insert(request.state_hash.clone(), request);
        Ok(())
    }

    async fn take_request(&self, state_hash: &str) -> Result<Option<PendingSsoRequest>, StorageError> {
        Ok(self.inner.lock().map_err(|_| StorageError::Unavailable)?.0.remove(state_hash))
    }

    async fn claim_assertion(&self, key: &str, until: i64, now: i64) -> Result<bool, StorageError> {
        let mut g = self.inner.lock().map_err(|_| StorageError::Unavailable)?;
        g.1.retain(|_, u| *u > now);
        if g.1.contains_key(key) {
            return Ok(false);
        }
        g.1.insert(key.to_owned(), until);
        Ok(true)
    }
}

/// What the browser gets when a SAML sign-in starts.
#[derive(Clone, PartialEq, Eq)]
pub struct SamlStart {
    /// Sent to the IdP as `RelayState`.
    pub relay_state: String,
    /// The AuthnRequest `ID`.
    pub request_id: String,
    /// Set as a cookie on the browser (`SameSite=None`: the IdP posts back
    /// cross-site).
    pub browser_cookie: String,
}

/// What the browser gets when an OIDC sign-in starts.
#[derive(Clone, PartialEq, Eq)]
pub struct OidcStart {
    /// Sent to the IdP as `state`.
    pub state: String,
    /// Sent to the IdP as `nonce`; the ID token must echo it.
    pub nonce: String,
    /// The S256 PKCE challenge for the authorization request.
    pub code_challenge: String,
    /// Set as a cookie on the browser.
    pub browser_cookie: String,
}

impl std::fmt::Debug for SamlStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SamlStart").field("request_id", &self.request_id).finish_non_exhaustive()
    }
}

impl std::fmt::Debug for OidcStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OidcStart { .. }")
    }
}

/// A finished SSO sign-in, before identity linking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsoFinished {
    /// The provider that answered.
    pub target: ProviderTarget,
    /// Where to go next (a validated local path).
    pub return_to: Option<String>,
    /// When the SSO session ends: `SessionNotOnOrAfter`, else one day
    /// (legacy).
    pub session_expires_at: i64,
    /// The OIDC PKCE verifier, for the code exchange.
    pub code_verifier: Option<String>,
}

/// Why an SSO answer was refused. The user sees one message
/// ("Unsuccessful SAML authentication." or its OIDC equivalent); the
/// variants are for logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SsoLoginError {
    /// No pending request for this state (unknown, used, or never issued).
    UnknownState,
    /// The request expired.
    Expired,
    /// Another browser than the one that started the request.
    WrongBrowser,
    /// `InResponseTo` missing or not this request's id.
    WrongRequest,
    /// The answer belongs to another provider or protocol.
    WrongTarget,
    /// The assertion's validity window has ended.
    StaleAssertion,
    /// This assertion was already used.
    Replayed,
    /// The ID token's nonce does not match.
    WrongNonce,
}

/// Starts and finishes SSO sign-ins.
pub struct SsoLogin<S> {
    /// The request state and replay cache.
    pub store: S,
    /// How long a started request waits for the IdP (legacy 65 minutes).
    pub request_ttl_secs: i64,
    /// SSO session length when the IdP sends none (legacy one day).
    pub default_session_secs: i64,
}

impl<S: LoginStateStore> SsoLogin<S> {
    /// A service with the legacy lifetimes.
    ///
    /// # Parameters:
    /// - `store`: the request state and replay cache.
    ///
    /// # Returns
    /// The service.
    pub fn new(store: S) -> Self {
        Self { store, request_ttl_secs: 65 * 60, default_session_secs: 86_400 }
    }

    /// Starts a SAML sign-in.
    ///
    /// # Parameters:
    /// - `target`: the organization or enterprise provider.
    /// - `return_to`: a validated local path.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The `RelayState`, request id and browser cookie.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn begin_saml(&self, target: ProviderTarget, return_to: Option<String>, now: i64) -> Result<SamlStart, StorageError> {
        let relay = SecretToken::generate();
        let browser = SecretToken::generate();
        // An XML ID must not start with a digit.
        let request_id = format!("_{}", SecretToken::generate().raw);
        self.store
            .put_request(PendingSsoRequest {
                protocol: SsoProtocol::Saml,
                state_hash: relay.hashed,
                browser_hash: browser.hashed,
                request_id: Some(request_id.clone()),
                nonce_hash: None,
                code_verifier: None,
                target,
                return_to,
                expires_at: now + self.request_ttl_secs,
            })
            .await?;
        Ok(SamlStart { relay_state: relay.raw, request_id, browser_cookie: browser.raw })
    }

    /// Takes the pending request for a state and checks browser, target,
    /// protocol and expiry.
    async fn take(
        &self,
        state: &str,
        browser_cookie: &str,
        target: Option<ProviderTarget>,
        protocol: SsoProtocol,
        now: i64,
    ) -> Result<Result<PendingSsoRequest, SsoLoginError>, StorageError> {
        let Some(req) = self.store.take_request(&SecretToken::hash_of(state)).await? else {
            return Ok(Err(SsoLoginError::UnknownState));
        };
        if now >= req.expires_at {
            return Ok(Err(SsoLoginError::Expired));
        }
        if !SecretToken::ct_eq(req.browser_hash.as_bytes(), SecretToken::hash_of(browser_cookie).as_bytes()) {
            return Ok(Err(SsoLoginError::WrongBrowser));
        }
        if target.is_some_and(|t| t != req.target) || req.protocol != protocol {
            return Ok(Err(SsoLoginError::WrongTarget));
        }
        Ok(Ok(req))
    }

    /// Finishes a SAML sign-in with an assertion the verifier accepted.
    ///
    /// # Parameters:
    /// - `target`: the provider the assertion was posted to.
    /// - `relay_state`: the posted `RelayState`.
    /// - `browser_cookie`: the browser cookie from [`SamlStart`].
    /// - `assertion`: the verified assertion.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// Where to go and when the SSO session ends, or why the answer was
    /// refused. The request is used up either way.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn finish_saml(
        &self,
        target: ProviderTarget,
        relay_state: &str,
        browser_cookie: &str,
        assertion: &VerifiedAssertion,
        now: i64,
    ) -> Result<Result<SsoFinished, SsoLoginError>, StorageError> {
        let req = match self.take(relay_state, browser_cookie, Some(target), SsoProtocol::Saml, now).await? {
            Ok(r) => r,
            Err(e) => return Ok(Err(e)),
        };
        if assertion.in_response_to.is_none() || assertion.in_response_to != req.request_id {
            return Ok(Err(SsoLoginError::WrongRequest));
        }
        if now >= assertion.not_on_or_after {
            return Ok(Err(SsoLoginError::StaleAssertion));
        }
        let key = SecretToken::hash_of(&format!("{}\u{0}{}", assertion.issuer, assertion.assertion_id));
        if !self.store.claim_assertion(&key, assertion.not_on_or_after, now).await? {
            return Ok(Err(SsoLoginError::Replayed));
        }
        Ok(Ok(SsoFinished {
            target,
            return_to: req.return_to,
            session_expires_at: assertion.session_expires_at.filter(|t| *t > now).unwrap_or(now + self.default_session_secs),
            code_verifier: None,
        }))
    }

    /// Starts an OIDC sign-in.
    ///
    /// # Parameters:
    /// - `target`: the enterprise provider.
    /// - `return_to`: a validated local path.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `state`, `nonce`, the PKCE challenge and the browser cookie.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn begin_oidc(&self, target: ProviderTarget, return_to: Option<String>, now: i64) -> Result<OidcStart, StorageError> {
        let state = SecretToken::generate();
        let nonce = SecretToken::generate();
        let browser = SecretToken::generate();
        let verifier = SecretToken::generate().raw;
        let code_challenge = SecretToken::s256(&verifier);
        self.store
            .put_request(PendingSsoRequest {
                protocol: SsoProtocol::Oidc,
                state_hash: state.hashed,
                browser_hash: browser.hashed,
                request_id: None,
                nonce_hash: Some(nonce.hashed),
                code_verifier: Some(verifier),
                target,
                return_to,
                expires_at: now + self.request_ttl_secs,
            })
            .await?;
        Ok(OidcStart { state: state.raw, nonce: nonce.raw, code_challenge, browser_cookie: browser.raw })
    }

    /// Takes the pending OIDC request for a callback's `state` (once: a
    /// `state` is single use), from the browser that started it. The
    /// callback is global (`/auth/oidc/callback`), so the request names
    /// the provider.
    ///
    /// # Parameters:
    /// - `state`: the returned `state`.
    /// - `browser_cookie`: the browser cookie from [`OidcStart`].
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The request (provider, PKCE verifier, return path), or why the
    /// callback was refused.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn take_oidc(&self, state: &str, browser_cookie: &str, now: i64) -> Result<Result<OidcPending, SsoLoginError>, StorageError> {
        let req = match self.take(state, browser_cookie, None, SsoProtocol::Oidc, now).await? {
            Ok(r) => r,
            Err(e) => return Ok(Err(e)),
        };
        let (Some(code_verifier), Some(nonce_hash)) = (req.code_verifier, req.nonce_hash) else {
            return Ok(Err(SsoLoginError::UnknownState));
        };
        Ok(Ok(OidcPending { target: req.target, return_to: req.return_to, code_verifier, nonce_hash }))
    }

    /// Finishes an OIDC sign-in after the ID token's signature, issuer,
    /// audience and expiry were verified.
    ///
    /// # Parameters:
    /// - `pending`: the request from [`Self::take_oidc`].
    /// - `token_nonce`: the verified ID token's `nonce` claim.
    /// - `session_expires_at`: when the SSO session ends (Unix seconds).
    ///
    /// # Returns
    /// Where to go and the session end, or [`SsoLoginError::WrongNonce`].
    pub fn finish_oidc(&self, pending: OidcPending, token_nonce: Option<&str>, session_expires_at: i64) -> Result<SsoFinished, SsoLoginError> {
        let nonce_ok =
            token_nonce.is_some_and(|n| SecretToken::ct_eq(SecretToken::hash_of(n).as_bytes(), pending.nonce_hash.as_bytes()));
        if !nonce_ok {
            return Err(SsoLoginError::WrongNonce);
        }
        Ok(SsoFinished {
            target: pending.target,
            return_to: pending.return_to,
            session_expires_at,
            code_verifier: Some(pending.code_verifier),
        })
    }
}

/// An OIDC request taken for its callback.
#[derive(Clone, PartialEq, Eq)]
pub struct OidcPending {
    /// The enterprise provider that was asked.
    pub target: ProviderTarget,
    /// A validated local path.
    pub return_to: Option<String>,
    /// The PKCE verifier, for the code exchange.
    pub code_verifier: String,
    nonce_hash: String,
}

impl std::fmt::Debug for OidcPending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcPending").field("target", &self.target).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{BusinessId, OrgId};
    use crate::user_data::UserData;

    const ORG: ProviderTarget = ProviderTarget::Org(OrgId(5));
    const T: i64 = 1_700_000_000;

    fn assertion(start: &SamlStart, id: &str) -> VerifiedAssertion {
        VerifiedAssertion {
            name_id: "octo@idp".into(),
            name_id_format: None,
            attributes: UserData::default(),
            session_expires_at: None,
            assertion_id: id.into(),
            issuer: "https://idp.example".into(),
            in_response_to: Some(start.request_id.clone()),
            not_on_or_after: T + 300,
        }
    }

    #[tokio::test]
    async fn saml_answer_is_bound_to_browser_request_and_used_once() {
        let s = SsoLogin::new(MemLoginStateStore::default());
        let start = s.begin_saml(ORG, Some("/orgs/x".into()), T).await.unwrap();
        let a = assertion(&start, "_a1");
        let ok = s.finish_saml(ORG, &start.relay_state, &start.browser_cookie, &a, T + 10).await.unwrap().unwrap();
        assert_eq!(ok.return_to.as_deref(), Some("/orgs/x"));
        assert_eq!(ok.session_expires_at, T + 10 + 86_400);
        // The RelayState is single use.
        let again = s.finish_saml(ORG, &start.relay_state, &start.browser_cookie, &a, T + 11).await.unwrap();
        assert_eq!(again, Err(SsoLoginError::UnknownState));
    }

    #[tokio::test]
    async fn saml_refusals() {
        let s = SsoLogin::new(MemLoginStateStore::default());
        let start = s.begin_saml(ORG, None, T).await.unwrap();
        let a = assertion(&start, "_a1");
        assert_eq!(s.finish_saml(ORG, &start.relay_state, "other-browser", &a, T).await.unwrap(), Err(SsoLoginError::WrongBrowser));

        let start = s.begin_saml(ORG, None, T).await.unwrap();
        let mut unsolicited = assertion(&start, "_a2");
        unsolicited.in_response_to = None;
        assert_eq!(
            s.finish_saml(ORG, &start.relay_state, &start.browser_cookie, &unsolicited, T).await.unwrap(),
            Err(SsoLoginError::WrongRequest)
        );

        let start = s.begin_saml(ORG, None, T).await.unwrap();
        let other = ProviderTarget::Business(BusinessId(5));
        assert_eq!(
            s.finish_saml(other, &start.relay_state, &start.browser_cookie, &assertion(&start, "_a3"), T).await.unwrap(),
            Err(SsoLoginError::WrongTarget)
        );

        let start = s.begin_saml(ORG, None, T).await.unwrap();
        assert_eq!(
            s.finish_saml(ORG, &start.relay_state, &start.browser_cookie, &assertion(&start, "_a4"), T + 301).await.unwrap(),
            Err(SsoLoginError::StaleAssertion)
        );

        let start = s.begin_saml(ORG, None, T).await.unwrap();
        assert_eq!(
            s.finish_saml(ORG, &start.relay_state, &start.browser_cookie, &assertion(&start, "_a5"), T + 65 * 60).await.unwrap(),
            Err(SsoLoginError::Expired)
        );
    }

    #[tokio::test]
    async fn saml_assertions_cannot_be_replayed() {
        let s = SsoLogin::new(MemLoginStateStore::default());
        let first = s.begin_saml(ORG, None, T).await.unwrap();
        let a = assertion(&first, "_same");
        assert!(s.finish_saml(ORG, &first.relay_state, &first.browser_cookie, &a, T).await.unwrap().is_ok());
        // The same assertion presented with a fresh request.
        let second = s.begin_saml(ORG, None, T).await.unwrap();
        let mut replay = a.clone();
        replay.in_response_to = Some(second.request_id.clone());
        assert_eq!(
            s.finish_saml(ORG, &second.relay_state, &second.browser_cookie, &replay, T + 1).await.unwrap(),
            Err(SsoLoginError::Replayed)
        );
    }

    #[tokio::test]
    async fn oidc_state_and_nonce() {
        let biz = ProviderTarget::Business(BusinessId(9));
        let s = SsoLogin::new(MemLoginStateStore::default());
        let start = s.begin_oidc(biz, None, T).await.unwrap();
        assert_eq!(start.code_challenge.len(), 43);
        let pending = s.take_oidc(&start.state, &start.browser_cookie, T).await.unwrap().unwrap();
        assert_eq!(pending.target, biz);
        assert_eq!(SecretToken::s256(&pending.code_verifier), start.code_challenge);
        let ok = s.finish_oidc(pending, Some(&start.nonce), T + 60).unwrap();
        assert_eq!(ok.session_expires_at, T + 60);
        assert_eq!(s.take_oidc(&start.state, &start.browser_cookie, T).await.unwrap(), Err(SsoLoginError::UnknownState));
        let start = s.begin_oidc(biz, None, T).await.unwrap();
        let pending = s.take_oidc(&start.state, &start.browser_cookie, T).await.unwrap().unwrap();
        assert_eq!(s.finish_oidc(pending.clone(), Some("forged"), T), Err(SsoLoginError::WrongNonce));
        assert_eq!(s.finish_oidc(pending, None, T), Err(SsoLoginError::WrongNonce));
        let start = s.begin_oidc(biz, None, T).await.unwrap();
        assert_eq!(s.take_oidc("guessed", &start.browser_cookie, T).await.unwrap(), Err(SsoLoginError::UnknownState));
        assert_eq!(s.take_oidc(&start.state, "other", T).await.unwrap(), Err(SsoLoginError::WrongBrowser));
        // A SAML relay state is not an OIDC state.
        let saml = s.begin_saml(biz, None, T).await.unwrap();
        assert_eq!(s.take_oidc(&saml.relay_state, &saml.browser_cookie, T).await.unwrap(), Err(SsoLoginError::WrongTarget));
    }
}
