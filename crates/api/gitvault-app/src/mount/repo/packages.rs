//! `gitvault-api-packages`: list, get, delete and restore packages and
//! versions for the authenticated user, a user, or an organization.
//!
//! Owners are the core accounts (organization ownership from the ability
//! store's org roles). A token's packages access ([`ScopedAccess`]) is the
//! core account scopes: `read:packages`, `write:packages` (which implies
//! read) and `read:packages` with `delete:packages` on classic tokens
//! (`packages_*_v2` roles, `roles.rb:428-458`), and the `packages`
//! permission on the package owner (the repository's owner, else the
//! signed-in user) for fine-grained tokens and installations. Nothing
//! publishes packages yet (registries are not served).

use std::future::{ready, Future};
use std::sync::Arc;

use gitvault_packages::access::{CredentialAccess, OwnerRelation};
use gitvault_packages::memory::{MemPackages, MemRoles};
use gitvault_packages::ports::{OwnerInfo, Owners, PackageCredentials};
use gitvault_packages::visibility::OwnerPackageSettings;
use gitvault_packages::{OwnerId, RepoId, UnixTime, UserId};
use gitvault_api_packages::{PackagesBackend, PackagesLookups, PackagesSettings};
use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_core::auth::{account, AccountFacts, Principal, RepoFactsSource};
use gitvault_core::error::StorageError;
use gitvault_repos::store::AccountLookup;

use crate::state::{Core, Full};

pub struct Stores {
    pub store: MemPackages,
    pub owners: CoreOwners,
    pub roles: MemRoles,
    pub settings: PackagesSettings,
    pub credentials: ScopedAccess,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            store: MemPackages::default(),
            owners: CoreOwners(core.clone()),
            roles: MemRoles::default(),
            settings: PackagesSettings::hosted(core.config.web_base.clone()),
            credentials: ScopedAccess(core.clone()),
        }
    }
}

/// Package owners from the core accounts.
pub struct CoreOwners(Arc<Core>);

impl Owners for CoreOwners {
    fn owner(&self, id: OwnerId) -> impl Future<Output = Result<Option<OwnerInfo>, StorageError>> + Send + '_ {
        let info = self.0.accounts.by_id(id.0).map(|a| OwnerInfo {
            id,
            login: a.login.clone(),
            settings: OwnerPackageSettings {
                is_organization: a.is_org(),
                members_can_publish_public: false,
                members_can_publish_internal: false,
                enterprise_managed: false,
                org_public_creation_enabled: true,
                inherit_access_setting: None,
            },
            spammy: false,
        });
        ready(Ok(info))
    }

    fn relation(&self, owner: OwnerId, user: UserId) -> impl Future<Output = Result<OwnerRelation, StorageError>> + Send + '_ {
        let rel = if owner.0 == user.0 {
            Ok(OwnerRelation::Owner)
        } else {
            match self.0.abilities.org_role(user.0, owner.0) {
                Ok(Some(OrgRole::Owner)) => Ok(OwnerRelation::Owner),
                Ok(Some(OrgRole::Member)) => Ok(OwnerRelation::Member),
                Ok(None) => Ok(OwnerRelation::Outside),
                Err(e) => Err(StorageError::Other(format!("ability store: {}", e.0))),
            }
        };
        ready(rel)
    }
}

/// Full access for sessions; tokens and installations by account scope
/// (see the module docs).
pub struct ScopedAccess(pub Arc<Core>);

impl PackageCredentials for ScopedAccess {
    fn credential(&self, principal: &Principal, repo: Option<RepoId>) -> CredentialAccess {
        if principal.grant().is_none() {
            return match principal {
                Principal::Actor { .. } => CredentialAccess::FULL,
                _ => CredentialAccess::NONE,
            };
        }
        let owner = match repo {
            Some(r) => self.0.authz.facts.facts(r).map(|f| AccountFacts { id: f.owner_id, is_org: f.owner_is_org }),
            None => principal.person_id().map(|id| AccountFacts { id, is_org: false }),
        };
        let Some(owner) = owner else { return CredentialAccess::NONE };
        let has = |scope| principal.has_account_scope(scope, &owner);
        CredentialAccess {
            read: has(&account::READ_PACKAGES),
            write: has(&account::WRITE_PACKAGES),
            delete: has(&account::DELETE_PACKAGES),
        }
    }
}

impl PackagesLookups for Full {
    fn simple_user(&self, owner: OwnerId) -> Option<String> {
        let v = crate::mount::people::simple_user_json(self, owner.0);
        (!v.is_null()).then(|| v.to_string())
    }
    fn simple_repository(&self, repo: RepoId) -> Option<String> {
        super::simple_repository_json(self, repo)
    }
    /// Licenses are not detected yet.
    fn repository_license(&self, _repo: RepoId) -> Option<String> {
        None
    }
    /// No installation store is mounted yet.
    fn installation_target(&self, _installation_id: u64) -> Option<OwnerId> {
        None
    }
}

impl PackagesBackend for Full {
    type Api = Full;
    type Store = MemPackages;
    type Owners = CoreOwners;
    type Roles = MemRoles;
    type Credentials = ScopedAccess;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn store(&self) -> &MemPackages {
        &self.repo.packages.store
    }
    fn owners(&self) -> &CoreOwners {
        &self.repo.packages.owners
    }
    fn roles(&self) -> &MemRoles {
        &self.repo.packages.roles
    }
    fn credentials(&self) -> &ScopedAccess {
        &self.repo.packages.credentials
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn settings(&self) -> &PackagesSettings {
        &self.repo.packages.settings
    }
    fn now(&self) -> UnixTime {
        UnixTime(Full::now(self))
    }
    fn new_token(&self) -> String {
        super::new_uuid(self)
    }
}
