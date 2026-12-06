//! Account-level abilities for SSO, SCIM and credential authorization
//! endpoints.
//!
//! Legacy roles: `:org_scim_reader` and `:manage_org_users`
//! (organization owners; classic scopes `admin:org`, or `read:org` for
//! reads; GitVault Apps with the organization members permission),
//! `:read_enterprise_scim`/`:write_enterprise_scim` (enterprise owners with
//! `admin:enterprise`, or `scim:enterprise`), and
//! `:v4_organization_administration_reader` for credential authorizations.
//!
//! The user half is decided here from organization and enterprise roles.
//! Whether a narrowing credential carries the account permission is the
//! [`AccountGrantPolicy`] port: `gitvault_core::auth::CredentialGrant` only
//! answers repository actions (a required change).

use std::collections::HashSet;
use std::sync::Mutex;

use gitvault_core::auth::{Credential, Principal};

use crate::ids::{BusinessId, OrgId, UserId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccountPermission {
    OrgScimRead,
    OrgScimWrite,
    EnterpriseScimRead,
    EnterpriseScimWrite,
    OrgAdministrationRead,
    OrgAdministrationWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Account {
    Org(OrgId),
    Business(BusinessId),
}

/// Whether a token or installation carries an account permission.
pub trait AccountGrantPolicy: Send + Sync {
    fn permits(&self, principal: &Principal, permission: AccountPermission, account: Account) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Allowed; `actor` is the acting user (an installation's bot).
    Allowed { actor: UserId },
    /// A narrowing credential of a user who would be allowed, or an
    /// installation without the permission: 403 with this message.
    Forbidden(&'static str),
    /// Everyone else: the resource is hidden.
    NotFound,
}

/// `control_access` with `allow_integrations: true,
/// allow_user_via_granular_actor: true`.
pub fn decide<P: AccountGrantPolicy + ?Sized>(
    principal: &Principal,
    user_allowed: impl Fn(UserId) -> bool,
    policy: &P,
    permission: AccountPermission,
    account: Account,
) -> Access {
    match principal {
        Principal::Anonymous => Access::NotFound,
        Principal::Actor { id, credential: Credential::Full } => {
            if user_allowed(UserId(*id)) {
                Access::Allowed { actor: UserId(*id) }
            } else {
                Access::NotFound
            }
        }
        Principal::Actor { id, credential: Credential::Grant(g) } => {
            if !user_allowed(UserId(*id)) {
                Access::NotFound
            } else if policy.permits(principal, permission, account) {
                Access::Allowed { actor: UserId(*id) }
            } else {
                Access::Forbidden(g.0.kind().forbidden_message())
            }
        }
        Principal::Installation { bot_id, grant, .. } => {
            if policy.permits(principal, permission, account) {
                Access::Allowed { actor: UserId(*bot_id) }
            } else {
                Access::Forbidden(grant.0.kind().forbidden_message())
            }
        }
    }
}

/// Who a grant entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holder {
    /// Any narrowing token of this user.
    User(UserId),
    Installation(u64),
}

/// Grants set by tests.
#[derive(Default)]
pub struct MemAccountGrants {
    grants: Mutex<HashSet<(Holder, AccountPermission, Account)>>,
}

impl MemAccountGrants {
    pub fn grant(&self, holder: Holder, permission: AccountPermission, account: Account) {
        self.grants.lock().unwrap().insert((holder, permission, account));
    }
}

impl AccountGrantPolicy for MemAccountGrants {
    fn permits(&self, principal: &Principal, permission: AccountPermission, account: Account) -> bool {
        let holder = match principal {
            Principal::Actor { id, .. } => Holder::User(UserId(*id)),
            Principal::Installation { installation_id, .. } => Holder::Installation(*installation_id),
            Principal::Anonymous => return false,
        };
        self.grants.lock().unwrap().contains(&(holder, permission, account))
    }
}
