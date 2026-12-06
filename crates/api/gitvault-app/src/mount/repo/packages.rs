//! `gitvault-api-packages`: list, get, delete and restore packages and
//! versions for the authenticated user, a user, or an organization.
//!
//! Owners are the core accounts (organization ownership from the ability
//! store's org roles). Packages scopes (`read:packages`, `write:packages`,
//! `delete:packages`) and the apps' `packages` permission are not visible
//! through the core credential port, so every narrowing credential gets no
//! packages access ([`NoNarrowedAccess`]): stricter than legacy, never
//! looser. Nothing publishes packages yet (registries are not served).

use std::future::{ready, Future};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gitvault_api_packages::gitvault_packages::access::{CredentialAccess, OwnerRelation};
use gitvault_api_packages::gitvault_packages::memory::{MemPackages, MemRoles};
use gitvault_api_packages::gitvault_packages::ports::{OwnerInfo, Owners, PackageCredentials};
use gitvault_api_packages::gitvault_packages::visibility::OwnerPackageSettings;
use gitvault_api_packages::gitvault_packages::{OwnerId, RepoId, UnixTime, UserId};
use gitvault_api_packages::{PackagesBackend, PackagesLookups, PackagesSettings};
use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_core::auth::{Credential, Principal};
use gitvault_core::error::StorageError;
use gitvault_repos::store::AccountLookup;

use crate::state::{Core, Full};

pub struct Stores {
    pub store: MemPackages,
    pub owners: CoreOwners,
    pub roles: MemRoles,
    pub settings: PackagesSettings,
    tokens: AtomicU64,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            store: MemPackages::default(),
            owners: CoreOwners(core.clone()),
            roles: MemRoles::default(),
            settings: PackagesSettings::hosted(core.config.web_base.clone()),
            tokens: AtomicU64::new(0),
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

/// Full access for sessions, none for any narrowing credential (see the
/// module docs).
pub struct NoNarrowedAccess;

impl PackageCredentials for NoNarrowedAccess {
    fn credential(&self, principal: &Principal, _repo: Option<RepoId>) -> CredentialAccess {
        match principal {
            Principal::Actor { credential: Credential::Full, .. } => CredentialAccess::FULL,
            _ => CredentialAccess::NONE,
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
    type Credentials = NoNarrowedAccess;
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
    fn credentials(&self) -> &NoNarrowedAccess {
        &NoNarrowedAccess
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
        let n = self.repo.packages.tokens.fetch_add(1, Ordering::SeqCst) + 1;
        let t = Full::now(self) as u64;
        format!("{:08x}-0000-4000-8000-{:012x}", t & 0xffff_ffff, n)
    }
}
