//! `gitvault-api-sso`: SAML credential authorizations and enterprise self
//! removal. Its identity stores are shared with scim.
//!
//! Wiring: organizations are the core `AnyOrgs`; users ([`UserNames`])
//! are the core accounts with accounts' profile names; credential facts
//! ([`TokenFacts`]) are the core token store; audit events go to the
//! group's one audit log. The SAML providers, identities and authorizations
//! (`crate::stores::AnySso`: in memory, or MySQL), the plan facts (`MemFacts`) and unaffiliated enterprise
//! members are in memory here.
//!
//! Account permissions of narrowing credentials (`AccountGrantPolicy`,
//! shared with scim): [`ScopeGrants`], the core account scopes. SAML
//! credential authorizations are `authorized_org_credentials_reader` /
//! `_writer` (`read:org` / `admin:org`, `organization_administration`),
//! organization SCIM `org_scim_reader` / `manage_org_users` (`admin:org` or
//! `repo`, `members`). Enterprise permissions are refused (enterprise
//! accounts and scopes are not modelled).

use gitvault_api::stores::AnyOrgs;
use std::future::{ready, Future};
use std::sync::Arc;

use axum::Router;

use gitvault_sso::access::{Account as SsoAccount, AccountGrantPolicy, AccountPermission};
use gitvault_sso::credential::{CredentialFacts, CredentialRef};
use gitvault_sso::memory::MemFacts;
use gitvault_sso::store::{CredentialDirectory, Directory};
use gitvault_api_sso::memory::MemEnterpriseMembers;
use gitvault_api_sso::{SsoBackend, SsoSettings};
use gitvault_api_accounts::AccountDetails;
use gitvault_audit::MemAuditLog;
use gitvault_auth::format::TokenKind;
use gitvault_auth::token::TokenAccess;
use gitvault_core::auth::{account, AccountFacts, Principal};
use gitvault_core::StorageError;
use gitvault_orgs::UserId;

use super::accounts::Details;
use super::users::CoreUsers;
use crate::state::{Core, Full};

/// SSO state shared by sso and scim.
pub struct Stores {
    /// In memory, or the legacy SAML tables (`crate::state::Full::with_persistence`).
    pub sso: crate::stores::AnySso,
    pub facts: MemFacts,
    pub names: UserNames,
    pub credentials: TokenFacts,
    pub members: MemEnterpriseMembers,
    pub policy: ScopeGrants,
    pub settings: SsoSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores) -> Self {
        Self {
            sso: crate::stores::AnySso::default(),
            facts: MemFacts::default(),
            names: UserNames { users: accounts.users.store.clone(), details: accounts.details.clone() },
            credentials: TokenFacts(core.clone()),
            members: MemEnterpriseMembers::default(),
            policy: ScopeGrants,
            settings: SsoSettings::default(),
        }
    }
}

/// The SSO `Directory`: the core accounts, with accounts' profile names.
pub struct UserNames {
    pub users: CoreUsers,
    pub details: Details,
}

impl Directory for UserNames {
    fn login(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        ready(Ok(self.users.user_now(user.0).map(|u| u.login)))
    }

    fn display_name(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        let name = self.users.user_now(user.0).map(|u| {
            self.details.profile(user.0).and_then(|p| p.name).filter(|n| !n.is_empty()).unwrap_or(u.login)
        });
        ready(Ok(name))
    }

    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send + 'a {
        ready(Ok(self.users.by_login_now(login).map(|u| UserId(u.id.0))))
    }
}

/// Facts about authorized credentials: OAuth accesses are the core token
/// store's rows. SSH keys and JTIs have no facts here.
pub struct TokenFacts(Arc<Core>);

impl CredentialDirectory for TokenFacts {
    fn facts<'a>(&'a self, credential: &'a CredentialRef) -> impl Future<Output = Result<CredentialFacts, StorageError>> + Send + 'a {
        let facts = match credential {
            CredentialRef::OauthAccess(id) => match self.0.tokens.store().get(*id) {
                Some(t) => CredentialFacts {
                    accessed_at: t.accessed_at.map(|s| s as i64),
                    token_last_eight: Some(t.token_last_eight.clone()),
                    scopes: match &t.access {
                        TokenAccess::Scopes(s) => Some(s.clone()),
                        TokenAccess::FineGrained(_) => None,
                    },
                    expires_at: t.expires_at.map(|s| s as i64),
                    personal_access_token: matches!(t.kind, TokenKind::ClassicPat | TokenKind::FineGrained),
                    ..CredentialFacts::default()
                },
                None => CredentialFacts::default(),
            },
            CredentialRef::PublicKey(_) | CredentialRef::Jti(_) => CredentialFacts::default(),
        };
        ready(Ok(facts))
    }
}

/// The core account scopes as sso's and scim's account grant policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScopeGrants;

impl AccountGrantPolicy for ScopeGrants {
    fn permits(&self, principal: &Principal, permission: AccountPermission, account: SsoAccount) -> bool {
        let SsoAccount::Org(org) = account else { return false };
        let scope = match permission {
            AccountPermission::OrgScimRead => &account::ORG_SCIM_READER,
            AccountPermission::OrgScimWrite => &account::MANAGE_ORG_USERS,
            AccountPermission::OrgAdministrationRead => &account::READ_ORG_CREDENTIALS,
            AccountPermission::OrgAdministrationWrite => &account::WRITE_ORG_CREDENTIALS,
            AccountPermission::EnterpriseScimRead | AccountPermission::EnterpriseScimWrite => return false,
        };
        principal.has_account_scope(scope, &AccountFacts { id: org.0, is_org: true })
    }
}

impl SsoBackend for Full {
    type Api = Full;
    type Orgs = AnyOrgs;
    type Sso = crate::stores::AnySso;
    type Facts = MemFacts;
    type Directory = UserNames;
    type Credentials = TokenFacts;
    type Members = MemEnterpriseMembers;
    type Policy = ScopeGrants;
    type Audit = MemAuditLog;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn sso(&self) -> &crate::stores::AnySso {
        &self.people.sso.sso
    }
    fn facts(&self) -> &MemFacts {
        &self.people.sso.facts
    }
    fn directory(&self) -> &UserNames {
        &self.people.sso.names
    }
    fn credentials(&self) -> &TokenFacts {
        &self.people.sso.credentials
    }
    fn members(&self) -> &MemEnterpriseMembers {
        &self.people.sso.members
    }
    fn policy(&self) -> &ScopeGrants {
        &self.people.sso.policy
    }
    fn audit(&self) -> &MemAuditLog {
        &self.people.audit_log
    }
    fn settings(&self) -> &SsoSettings {
        &self.people.sso.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_sso::routes::<Full>()
}
