//! SSO sessions (legacy `external_identity_session.rb`, table
//! `external_identity_sessions`): a user session that has completed SAML
//! for one identity, until `expires_at`.

use crate::ids::{IdentityId, SessionId, UserSessionId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalIdentitySession {
    pub id: SessionId,
    pub user_session_id: UserSessionId,
    pub external_identity_id: IdentityId,
    /// Unix seconds.
    pub expires_at: i64,
    pub created_at: i64,
}

impl ExternalIdentitySession {
    /// `scope :active` (`expires_at > now`).
    pub fn is_active(&self, now: i64) -> bool {
        self.expires_at > now
    }
}
