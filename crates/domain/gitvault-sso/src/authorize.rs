//! Authorizing a token for an SSO organization (legacy
//! `Organization::CredentialAuthorization.generate_request`, a signed token
//! valid one hour, and `CredentialAuthorization.grant` after SSO).
//!
//! [`SealedAuthorizationRequests`] seals the request with the deployment's
//! keyring codec (AES-256-GCM): the actor is bound as additional data, so a
//! request only opens for the user it was made for, and it carries its
//! expiry. The `X-GitVault-SSO` header URL carries it to the SSO page;
//! after a successful sign-in, [`CredentialGrant::grant`] records the
//! authorization.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gitvault_secrets::{SecretCodec, SecretField};
use serde_json::{json, Value};

use crate::credential::{CredentialAuthorization, CredentialRef};
use crate::error::SsoError;
use crate::ids::{CredentialAuthorizationId, OrgId, ProviderTarget, UserId};
use crate::store::{AuthorizationRequests, SsoStore};

/// The column name bound into sealed requests.
const FIELD: &str = "sso.authorization_requests";
/// Legacy validity: one hour.
pub const REQUEST_TTL_SECS: i64 = 3600;

/// A request that opened for its actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedRequest {
    /// The organization the token is to be authorized for.
    pub org: OrgId,
    /// The token or key.
    pub credential: CredentialRef,
}

/// Seals and opens authorization requests.
pub struct SealedAuthorizationRequests<'a, C: ?Sized> {
    /// The keyring codec.
    pub codec: &'a C,
}

impl<C: SecretCodec + ?Sized> SealedAuthorizationRequests<'_, C> {
    fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }

    /// Seals a request.
    ///
    /// # Parameters:
    /// - `org`: the organization.
    /// - `credential`: the token or key.
    /// - `actor`: its owner.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The URL-safe request, or `None` when sealing fails.
    pub fn seal(&self, org: OrgId, credential: &CredentialRef, actor: UserId, now: i64) -> Option<String> {
        let (kind, id) = match credential {
            CredentialRef::OauthAccess(id) => ("OauthAccess", json!(id)),
            CredentialRef::PublicKey(id) => ("PublicKey", json!(id)),
            CredentialRef::Jti(j) => ("JTI", json!(j)),
        };
        let body = json!({ "o": org.0, "k": kind, "i": id, "e": now + REQUEST_TTL_SECS }).to_string();
        let sealed = self.codec.encode(SecretField::new(FIELD, &actor.0.to_string()), &body).ok()?;
        Some(URL_SAFE_NO_PAD.encode(sealed))
    }

    /// Opens a request for the signed-in user.
    ///
    /// # Parameters:
    /// - `token`: the `authorization_request` value.
    /// - `actor`: the signed-in user (another user's request does not
    ///   open).
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The request, or `None` when invalid, someone else's or expired.
    pub fn open(&self, token: &str, actor: UserId, now: i64) -> Option<OpenedRequest> {
        let raw = URL_SAFE_NO_PAD.decode(token.trim()).ok()?;
        let body = self.codec.decode(SecretField::new(FIELD, &actor.0.to_string()), &raw).ok()?;
        let v: Value = serde_json::from_str(&body).ok()?;
        if v.get("e")?.as_i64()? <= now {
            return None;
        }
        let credential = match v.get("k")?.as_str()? {
            "OauthAccess" => CredentialRef::OauthAccess(v.get("i")?.as_u64()?),
            "PublicKey" => CredentialRef::PublicKey(v.get("i")?.as_u64()?),
            "JTI" => CredentialRef::Jti(v.get("i")?.as_str()?.to_owned()),
            _ => return None,
        };
        Some(OpenedRequest { org: OrgId(v.get("o")?.as_u64()?), credential })
    }
}

impl<C: SecretCodec + ?Sized + Sync> AuthorizationRequests for SealedAuthorizationRequests<'_, C> {
    fn generate(&self, org: OrgId, _target: ProviderTarget, credential: &CredentialRef, actor: UserId) -> String {
        self.seal(org, credential, actor, Self::now()).unwrap_or_default()
    }
}

/// Records credential authorizations.
pub struct CredentialGrant;

impl CredentialGrant {
    /// Authorizes a credential for an organization, unless an active
    /// authorization exists (legacy `CredentialAuthorization.grant`).
    ///
    /// # Parameters:
    /// - `store`: the identity store.
    /// - `org`: the organization.
    /// - `credential`: the token or key.
    /// - `actor`: its owner.
    /// - `is_application`: an app token rather than a personal one.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The active authorization.
    ///
    /// # Errors
    /// When the store fails.
    pub async fn grant<S: SsoStore>(
        store: &S,
        org: OrgId,
        credential: &CredentialRef,
        actor: UserId,
        is_application: bool,
        now: i64,
    ) -> Result<CredentialAuthorization, SsoError> {
        let existing = store.authorizations_for_credential(credential).await?;
        if let Some(a) = existing.into_iter().find(|a| a.org == org && a.actor == actor && a.is_active()) {
            return Ok(a);
        }
        Ok(store
            .insert_credential_authorization(CredentialAuthorization {
                id: CredentialAuthorizationId(0),
                org,
                credential: credential.clone(),
                actor,
                is_application,
                token_last_eight: None,
                fingerprint_sha256: None,
                expires_at: None,
                created_at: now,
                updated_at: now,
                revoked_at: None,
                revoked_by: None,
            })
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_secrets::AeadCodec;

    #[test]
    fn requests_open_only_for_their_actor_and_in_time() {
        let r = SealedAuthorizationRequests { codec: &AeadCodec::ephemeral() };
        let token = r.seal(OrgId(4), &CredentialRef::OauthAccess(9), UserId(1), 100).unwrap();
        assert_eq!(
            r.open(&token, UserId(1), 200),
            Some(OpenedRequest { org: OrgId(4), credential: CredentialRef::OauthAccess(9) })
        );
        assert_eq!(r.open(&token, UserId(2), 200), None, "another user's request");
        assert_eq!(r.open(&token, UserId(1), 100 + REQUEST_TTL_SECS), None, "expired");
        assert_eq!(r.open("garbage", UserId(1), 200), None);
    }
}
