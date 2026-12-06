//! SSH authentication keys and deploy keys (`PublicKey`,
//! `packages/authentication/app/models/public_key.rb`).

use crate::UnixTime;

/// `VALID_UNVERIFY_REASONS` (public_key.rb:130-152).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnverifyReason {
    NewHire,
    Stale,
    TokenScan,
    TokenScanRevokedByUserInPrivateRepo,
    SiteAdmin,
}

/// `DEFAULT_UNVERIFICATION_REASON`.
pub const DEFAULT_UNVERIFICATION_REASON: &str = "legacy key automatically unverified";

impl UnverifyReason {
    pub fn key(self) -> &'static str {
        match self {
            UnverifyReason::NewHire => "new_hire",
            UnverifyReason::Stale => "stale",
            UnverifyReason::TokenScan => "token_scan",
            UnverifyReason::TokenScanRevokedByUserInPrivateRepo => "token_scan_revoked_by_user_in_private_repo",
            UnverifyReason::SiteAdmin => "site_admin",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        [Self::NewHire, Self::Stale, Self::TokenScan, Self::TokenScanRevokedByUserInPrivateRepo, Self::SiteAdmin]
            .into_iter()
            .find(|r| r.key() == s)
    }

    /// `unverification_explanation`; `host_name` fills the site-admin text.
    pub fn explanation(self, host_name: &str) -> String {
        match self {
            UnverifyReason::NewHire => "unverified upon becoming a GitVault employee".into(),
            UnverifyReason::Stale => "unverified due to lack of use".into(),
            UnverifyReason::TokenScan => "unverified automatically (private key found in a public repository)".into(),
            UnverifyReason::TokenScanRevokedByUserInPrivateRepo => {
                "unverified by a user (private key found in a private repository)".into()
            }
            UnverifyReason::SiteAdmin => format!("unverified by {host_name} administrator"),
        }
    }
}

/// `unverification_explanation(reason)` for a stored reason string.
pub fn unverification_explanation(reason: Option<&str>, host_name: &str) -> String {
    reason
        .and_then(UnverifyReason::from_key)
        .map_or_else(|| DEFAULT_UNVERIFICATION_REASON.to_owned(), |r| r.explanation(host_name))
}

/// `VALID_DESTROY_REASONS` (public_key.rb:154-168).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestroyReason {
    Stale,
    RemovedByUser,
    RemovedByStaff,
    UserDeprovisioned,
    EnterpriseAdmin,
}

impl DestroyReason {
    pub fn explanation(self) -> &'static str {
        match self {
            DestroyReason::Stale => "unverified due to lack of use",
            DestroyReason::RemovedByUser => "Deleted by the user",
            DestroyReason::RemovedByStaff => "Deleted by GitVault",
            DestroyReason::UserDeprovisioned => "Deleted due to user deprovisioning",
            DestroyReason::EnterpriseAdmin => "Deleted by enterprise administrator",
        }
    }
}

/// `created_by` (`validates_inclusion_of :created_by, in: %w(user oauth_access unknown)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatedBy {
    User,
    OauthAccess,
    Unknown,
}

/// Who owns the key: a user, or a repository (deploy key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOwner {
    User(u64),
    Repository(u64),
}

/// A `public_keys` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub id: u64,
    pub owner: KeyOwner,
    /// The stored title; see [`PublicKey::title`].
    pub title: Option<String>,
    /// `<algo> <base64>`.
    pub key: String,
    /// Base64 SHA-256 without padding or prefix.
    pub fingerprint_sha256: String,
    pub verified_at: Option<UnixTime>,
    pub verifier_id: Option<u64>,
    pub creator_id: Option<u64>,
    pub created_by: CreatedBy,
    pub oauth_authorization_id: Option<u64>,
    pub unverification_reason: Option<String>,
    pub read_only: bool,
    /// Last used (`accessed_at`).
    pub accessed_at: Option<UnixTime>,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
}

/// `ACCESS_THROTTLING` (public_key.rb:670): one write per week.
pub const ACCESS_THROTTLING_SECS: i64 = 7 * 24 * 60 * 60;
/// `RECENTNESS`.
pub const RECENTNESS_SECS: i64 = 7 * 24 * 60 * 60;

impl PublicKey {
    pub fn user_id(&self) -> Option<u64> {
        match self.owner {
            KeyOwner::User(u) => Some(u),
            KeyOwner::Repository(_) => None,
        }
    }

    pub fn repository_id(&self) -> Option<u64> {
        match self.owner {
            KeyOwner::Repository(r) => Some(r),
            KeyOwner::User(_) => None,
        }
    }

    /// `title`: a blank title shows the first 26 characters of the key.
    pub fn title(&self) -> String {
        crate::validate::display_title(self.title.as_deref(), &self.key)
    }

    /// `fingerprint`: `SHA256:<base64>`.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", self.fingerprint_sha256)
    }

    pub fn verified(&self) -> bool {
        self.verified_at.is_some()
    }

    /// `readable_by?`: verified, or the actor owns it.
    pub fn readable_by(&self, actor: Option<u64>) -> bool {
        self.verified() || (actor.is_some() && self.user_id() == actor)
    }

    /// `verify(verifier)`: an unverified key becomes verified now.
    pub fn verify(&mut self, verifier: u64, now: UnixTime) {
        if self.created_by == CreatedBy::Unknown {
            self.created_by = CreatedBy::User;
        }
        if !self.verified() {
            self.unverification_reason = None;
            self.creator_id.get_or_insert(verifier);
            self.verifier_id = Some(verifier);
            self.verified_at = Some(now);
        }
    }

    /// `unverify(reason)`.
    pub fn unverify(&mut self, reason: UnverifyReason) {
        self.verifier_id = None;
        self.verified_at = None;
        self.unverification_reason = Some(reason.key().to_owned());
    }

    /// `recent?`.
    pub fn recent(&self, now: UnixTime) -> bool {
        self.accessed_at.is_some_and(|a| a > now - RECENTNESS_SECS)
    }
}

/// `accessed_within_throttling_period?`: a key used in the last week is not
/// written again (`access!`, public_key.rb:700-716).
pub fn accessed_within_throttling_period(accessed_at: Option<UnixTime>, now: UnixTime) -> bool {
    accessed_at.is_some_and(|a| a > now - ACCESS_THROTTLING_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_and_access() {
        let mut k = PublicKey {
            id: 1,
            owner: KeyOwner::User(7),
            title: None,
            key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMq".into(),
            fingerprint_sha256: "abc".into(),
            verified_at: None,
            verifier_id: None,
            creator_id: None,
            created_by: CreatedBy::Unknown,
            oauth_authorization_id: None,
            unverification_reason: Some("stale".into()),
            read_only: false,
            accessed_at: None,
            created_at: 0,
            updated_at: 0,
        };
        assert!(!k.readable_by(Some(8)));
        assert!(k.readable_by(Some(7)));
        k.verify(7, 100);
        assert!(k.verified() && k.unverification_reason.is_none() && k.created_by == CreatedBy::User);
        assert_eq!(k.fingerprint(), "SHA256:abc");
        assert_eq!(k.title(), "ssh-ed25519 AAAAC3NzaC1lZD");
        k.unverify(UnverifyReason::TokenScan);
        assert_eq!(
            unverification_explanation(k.unverification_reason.as_deref(), "gitvault.com"),
            "unverified automatically (private key found in a public repository)"
        );
        assert_eq!(unverification_explanation(None, "x"), DEFAULT_UNVERIFICATION_REASON);
        assert!(accessed_within_throttling_period(Some(1000), 1000 + ACCESS_THROTTLING_SECS - 1));
        assert!(!accessed_within_throttling_period(Some(1000), 1000 + ACCESS_THROTTLING_SECS));
        assert!(!accessed_within_throttling_period(None, 0));
    }
}
