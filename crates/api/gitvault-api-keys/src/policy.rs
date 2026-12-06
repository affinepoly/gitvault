//! Credential narrowing for the user key endpoints.
//!
//! The roles behind `control_access` (`config/access_control/users_access.rb:117-317`,
//! `roles.rb:2026-2135`): classic tokens need a `*:public_key`, `*:gpg_key`
//! or `*:ssh_signing_key` scope; fine-grained tokens need the user-level
//! `keys`, `gpg_keys` or `git_signing_ssh_public_keys` permission
//! (`programmatic_access.yaml:31140-31570`). Server-to-server access is
//! disabled for all of them.
//!
//! `CredentialGrant` only answers repository questions, so the default policy
//! reads the token from the auth middleware's `AuthOutcome`. A narrowing
//! principal without that outcome is refused (fail closed).

use gitvault_auth::scopes::satisfies_any;
use gitvault_auth::token::{PermissionLevel, Target};
use gitvault_auth::TokenInfo;
use gitvault_core::auth::{CredentialKind, Principal};

/// Which key collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Ssh,
    Gpg,
    SshSigning,
}

/// The role level the endpoint requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// `*_lister` / `*_reader`.
    Read,
    /// `*_writer` (add).
    Write,
    /// `*_admin` (remove).
    Admin,
}

impl KeyKind {
    fn scope_family(self) -> &'static str {
        match self {
            KeyKind::Ssh => "public_key",
            KeyKind::Gpg => "gpg_key",
            KeyKind::SshSigning => "ssh_signing_key",
        }
    }

    /// The fine-grained permission.
    pub fn permission(self) -> &'static str {
        match self {
            KeyKind::Ssh => "keys",
            KeyKind::Gpg => "gpg_keys",
            KeyKind::SshSigning => "git_signing_ssh_public_keys",
        }
    }

    /// The `X-Accepted-OAuth-Scopes` for the level: the role's scope and the
    /// scopes that imply it.
    pub fn accepted_scopes(self, need: Need) -> Vec<&'static str> {
        let all: [&'static str; 3] = match self {
            KeyKind::Ssh => ["admin:public_key", "write:public_key", "read:public_key"],
            KeyKind::Gpg => ["admin:gpg_key", "write:gpg_key", "read:gpg_key"],
            KeyKind::SshSigning => ["admin:ssh_signing_key", "write:ssh_signing_key", "read:ssh_signing_key"],
        };
        match need {
            Need::Read => all.to_vec(),
            Need::Write => all[..2].to_vec(),
            Need::Admin => all[..1].to_vec(),
        }
    }

    fn required_scope(self, need: Need) -> String {
        let level = match need {
            Need::Read => "read",
            Need::Write => "write",
            Need::Admin => "admin",
        };
        format!("{level}:{}", self.scope_family())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialDecision {
    Allow,
    /// Missing scope: a 404 (no forbidden message is set).
    NotFound,
    /// A 403 with the message.
    Forbidden(&'static str),
}

/// The authorization port for user-owned keys.
pub trait KeyCredentialPolicy: Send + Sync {
    /// Whether the caller's credential lets it act at `need` on `owner`'s
    /// keys of `kind`. `owner` is the caller (these endpoints act on the
    /// caller's own keys).
    fn decide(&self, p: &Principal, token: Option<&TokenInfo>, owner: u64, kind: KeyKind, need: Need) -> CredentialDecision;
}

/// Scopes and fine-grained permissions from the authenticated token.
#[derive(Clone, Copy, Debug, Default)]
pub struct TokenPolicy;

impl KeyCredentialPolicy for TokenPolicy {
    fn decide(&self, p: &Principal, token: Option<&TokenInfo>, owner: u64, kind: KeyKind, need: Need) -> CredentialDecision {
        let app = CredentialKind::App.forbidden_message();
        let Some(grant) = p.grant() else {
            return match p {
                Principal::Installation { .. } => CredentialDecision::Forbidden(app),
                _ => CredentialDecision::Allow,
            };
        };
        let kind_msg = grant.kind().forbidden_message();
        if matches!(p, Principal::Installation { .. }) || grant.kind() == CredentialKind::App {
            // Installation-user permissions are not modelled: fail closed.
            return CredentialDecision::Forbidden(app);
        }
        let Some(token) = token.filter(|t| Some(t.actor_id) == p.actor_id()) else {
            return CredentialDecision::Forbidden(kind_msg);
        };
        if let Some(scopes) = &token.scopes {
            return if satisfies_any(scopes, &[kind.required_scope(need).as_str()]) {
                CredentialDecision::Allow
            } else {
                CredentialDecision::NotFound
            };
        }
        let level = match need {
            Need::Read => PermissionLevel::Read,
            Need::Write | Need::Admin => PermissionLevel::Write,
        };
        let allowed = token
            .fine_grained
            .as_ref()
            .and_then(|f| f.grant_for(Target::User(owner)))
            .is_some_and(|g| g.allows(kind.permission(), level));
        if allowed {
            CredentialDecision::Allow
        } else {
            CredentialDecision::Forbidden(kind_msg)
        }
    }
}
