//! The stored token record and the fine-grained grant data model.
//!
//! Legacy sources:
//! - `OauthAccess` columns `hashed_token`, `token_last_eight`, `scopes`,
//!   `expires_at`, `accessed_at`:
//!   `packages/oauth_access_tokens/app/models/oauth_access.rb:29-47`.
//! - `expired?` (`oauth_access.rb:1149-1171`) and `token_refreshable?`
//!   (`:735-740`): only refreshable tokens expire; classic PATs and tokens with
//!   `offline_access` are refreshable.
//! - `revoke_personal_access_token!` (`oauth_access.rb:804-818`): revoking a
//!   classic PAT sets `expires_at` to now.
//! - Last-used throttling, one week: `oauth_access.rb:1017-1091` and
//!   `packages/programmatic_access/app/models/concerns/last_accessible.rb:8-27`.
//! - Fine-grained grants: `UserProgrammaticAccess` (`user_programmatic_access.rb`,
//!   `expires_at` at :76, grants per target at :281-357),
//!   `ProgrammaticAccessGrant::RepositorySelection` and `::AccessLevel`
//!   (`packages/programmatic_access/app/models/programmatic_access_grant/`).

use std::collections::BTreeMap;

use crate::format::TokenKind;
use crate::scopes;

/// `ACCESS_THROTTLING = 1.week`: `accessed_at` is written at most once a week.
pub const ACCESS_THROTTLING_SECS: u64 = 7 * 24 * 60 * 60;

/// `ProgrammaticAccessGrant::RepositorySelection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepositorySelection {
    None,
    Subset,
    All,
}

/// A fine-grained permission level (`:read`, `:write`, `:admin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PermissionLevel {
    Read,
    Write,
    Admin,
}

/// The kind of account a grant targets (`UserProgrammaticAccessGrant` or
/// `OrganizationProgrammaticAccessGrant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    User(u64),
    Organization(u64),
}

/// One grant: what the token may do on one resource owner's resources.
/// `ProgrammaticAccessGrant::AccessLevel` (permissions, repository_ids,
/// repository_selection).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub target: Target,
    pub repository_selection: RepositorySelection,
    /// Used only when `repository_selection` is `Subset`.
    pub repository_ids: Vec<u64>,
    /// Permission name (such as `contents`, `metadata`, `members`) to level.
    pub permissions: BTreeMap<String, PermissionLevel>,
}

impl Grant {
    /// Whether this grant covers the repository. Ownership of the repository
    /// by `target` is the caller's to check.
    pub fn covers_repository(&self, repo_id: u64) -> bool {
        match self.repository_selection {
            RepositorySelection::All => true,
            RepositorySelection::None => false,
            RepositorySelection::Subset => self.repository_ids.contains(&repo_id),
        }
    }

    /// Whether the grant gives at least `level` on `permission`.
    pub fn allows(&self, permission: &str, level: PermissionLevel) -> bool {
        self.permissions.get(permission).is_some_and(|l| *l >= level)
    }
}

/// Fine-grained access: grants per target (`UserProgrammaticAccess#grant_for`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FineGrantedAccess {
    pub grants: Vec<Grant>,
}

impl FineGrantedAccess {
    pub fn grant_for(&self, target: Target) -> Option<&Grant> {
        self.grants.iter().find(|g| g.target == target)
    }
}

/// What a token may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenAccess {
    /// Classic OAuth scopes, as stored (`OauthAccess#scopes`).
    Scopes(Vec<String>),
    /// Fine-grained grants.
    FineGrained(FineGrantedAccess),
}

/// A stored token. Holds only the hash and the last eight characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredToken {
    pub id: u64,
    /// The user the token acts as.
    pub actor_id: u64,
    pub kind: TokenKind,
    /// `AccessTokens.hash_token` of the raw token.
    pub hashed_token: String,
    pub token_last_eight: String,
    pub access: TokenAccess,
    /// Unix seconds. `None` never expires.
    pub expires_at: Option<u64>,
    /// Unix seconds of the last recorded use (throttled).
    pub accessed_at: Option<u64>,
    pub created_at: u64,
    /// For OAuth app and user-to-server tokens: the application has
    /// `user_token_expiration_enabled?`. Ignored for other kinds.
    pub app_token_expiration_enabled: bool,
}

impl StoredToken {
    /// `OauthAccess#token_refreshable?`.
    pub fn refreshable(&self) -> bool {
        match (&self.kind, &self.access) {
            (TokenKind::FineGrained, _) => true,
            (TokenKind::ClassicPat, _) => true,
            (_, TokenAccess::Scopes(s)) if s.iter().any(|x| x == scopes::OFFLINE_ACCESS) => true,
            _ => self.app_token_expiration_enabled,
        }
    }

    /// `OauthAccess#expired?`: a token without `expires_at`, or one that is not
    /// refreshable, never expires; otherwise it is expired once `expires_at`
    /// is not in the future.
    pub fn expired(&self, now: u64) -> bool {
        match self.expires_at {
            None => false,
            Some(_) if !self.refreshable() => false,
            Some(exp) => exp <= now,
        }
    }

    /// `bumped_within_throttling_period?`.
    pub fn bumped_within_throttling_period(&self, now: u64) -> bool {
        self.accessed_at
            .is_some_and(|t| t > now.saturating_sub(ACCESS_THROTTLING_SECS))
    }

    /// Scopes, for classic tokens.
    pub fn scopes(&self) -> Option<&[String]> {
        match &self.access {
            TokenAccess::Scopes(s) => Some(s),
            TokenAccess::FineGrained(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(kind: TokenKind, scopes: &[&str], exp: Option<u64>) -> StoredToken {
        StoredToken {
            id: 1,
            actor_id: 2,
            kind,
            hashed_token: String::new(),
            token_last_eight: String::new(),
            access: TokenAccess::Scopes(scopes.iter().map(|s| s.to_string()).collect()),
            expires_at: exp,
            accessed_at: None,
            created_at: 0,
            app_token_expiration_enabled: false,
        }
    }

    #[test]
    fn expiry_follows_legacy() {
        assert!(tok(TokenKind::ClassicPat, &[], Some(100)).expired(100));
        assert!(!tok(TokenKind::ClassicPat, &[], Some(101)).expired(100));
        assert!(!tok(TokenKind::ClassicPat, &[], None).expired(100));
        // OAuth app token without offline_access is not refreshable: never expires.
        assert!(!tok(TokenKind::OAuth, &[], Some(1)).expired(100));
        assert!(tok(TokenKind::OAuth, &["offline_access"], Some(1)).expired(100));
    }

    #[test]
    fn throttling() {
        let mut t = tok(TokenKind::ClassicPat, &[], None);
        assert!(!t.bumped_within_throttling_period(1_000_000));
        t.accessed_at = Some(1_000_000 - ACCESS_THROTTLING_SECS + 1);
        assert!(t.bumped_within_throttling_period(1_000_000));
        t.accessed_at = Some(1_000_000 - ACCESS_THROTTLING_SECS);
        assert!(!t.bumped_within_throttling_period(1_000_000));
    }

    #[test]
    fn grants() {
        let g = Grant {
            target: Target::Organization(9),
            repository_selection: RepositorySelection::Subset,
            repository_ids: vec![42],
            permissions: [("contents".to_string(), PermissionLevel::Write)].into(),
        };
        assert!(g.covers_repository(42));
        assert!(!g.covers_repository(43));
        assert!(g.allows("contents", PermissionLevel::Read));
        assert!(!g.allows("contents", PermissionLevel::Admin));
        let a = FineGrantedAccess { grants: vec![g] };
        assert!(a.grant_for(Target::Organization(9)).is_some());
        assert!(a.grant_for(Target::User(9)).is_none());
    }
}
