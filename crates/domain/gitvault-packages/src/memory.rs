//! In-memory adapters for tests and development.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::auth::{Credential, Principal};
use gitvault_core::error::StorageError;
use sha2::{Digest, Sha256};

use crate::access::{CredentialAccess, OwnerRelation, PackageRole};
use crate::ecosystem::PackageType;
use crate::lifecycle::{Change, PackageEvent};
use crate::package::{Package, PackageVersion};
use crate::ports::{
    BlobStore, OwnerInfo, Owners, PackageCredentials, PackageRoles, PackageStore, PublishRequest, RegistryError,
    RegistryProtocol,
};
use crate::{OwnerId, PackageId, RepoId, UserId, VersionId};

fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, StorageError> {
    m.lock().map_err(|_| StorageError::Unavailable)
}

#[derive(Default)]
struct Tables {
    packages: HashMap<PackageId, Package>,
    versions: HashMap<VersionId, PackageVersion>,
    outbox: Vec<PackageEvent>,
    fail_next: Option<StorageError>,
}

/// [`PackageStore`] over hash maps, with an outbox to inspect.
#[derive(Default)]
pub struct MemPackages {
    t: Mutex<Tables>,
}

impl MemPackages {
    /// Events committed so far.
    pub fn outbox(&self) -> Vec<PackageEvent> {
        self.t.lock().map(|t| t.outbox.clone()).unwrap_or_default()
    }

    /// Makes the next `commit` fail with `err`.
    pub fn fail_next(&self, err: StorageError) {
        if let Ok(mut t) = self.t.lock() {
            t.fail_next = Some(err);
        }
    }

    pub fn package(&self, id: PackageId) -> Option<Package> {
        self.t.lock().ok().and_then(|t| t.packages.get(&id).cloned())
    }

    pub fn version(&self, id: VersionId) -> Option<PackageVersion> {
        self.t.lock().ok().and_then(|t| t.versions.get(&id).cloned())
    }
}

impl PackageStore for MemPackages {
    async fn get(&self, id: PackageId) -> Result<Option<Package>, StorageError> {
        Ok(lock(&self.t)?.packages.get(&id).cloned())
    }

    async fn find(&self, owner: OwnerId, package_type: PackageType, name: &str) -> Result<Option<Package>, StorageError> {
        let t = lock(&self.t)?;
        let mut hits: Vec<&Package> = t
            .packages
            .values()
            .filter(|p| p.owner == owner && p.package_type == package_type && p.name == name)
            .collect();
        hits.sort_by_key(|p| p.id);
        Ok(hits.first().map(|p| (*p).clone()))
    }

    async fn list(&self, owner: OwnerId, package_type: PackageType) -> Result<Vec<Package>, StorageError> {
        let t = lock(&self.t)?;
        let mut out: Vec<Package> =
            t.packages.values().filter(|p| p.owner == owner && p.package_type == package_type).cloned().collect();
        out.sort_by_key(|p| (p.created_at, p.id));
        Ok(out)
    }

    async fn deleted_by_original_name(&self, owner: OwnerId, package_type: PackageType, name: &str) -> Result<Vec<Package>, StorageError> {
        let t = lock(&self.t)?;
        let mut out: Vec<Package> = t
            .packages
            .values()
            .filter(|p| p.owner == owner && p.package_type == package_type && p.original_name.as_deref() == Some(name))
            .cloned()
            .collect();
        out.sort_by_key(|p| p.id);
        Ok(out)
    }

    async fn versions(&self, package: PackageId) -> Result<Vec<PackageVersion>, StorageError> {
        let t = lock(&self.t)?;
        let mut out: Vec<PackageVersion> = t.versions.values().filter(|v| v.package == package).cloned().collect();
        out.sort_by_key(|v| v.id);
        Ok(out)
    }

    async fn commit(&self, change: Change) -> Result<(), StorageError> {
        let mut t = lock(&self.t)?;
        if let Some(e) = t.fail_next.take() {
            return Err(e);
        }
        if let Some(p) = change.package {
            t.packages.insert(p.id, p);
        }
        for v in change.versions {
            t.versions.insert(v.id, v);
        }
        t.outbox.extend(change.events);
        Ok(())
    }

    async fn put_package(&self, package: Package) -> Result<(), StorageError> {
        lock(&self.t)?.packages.insert(package.id, package);
        Ok(())
    }

    async fn put_version(&self, version: PackageVersion) -> Result<(), StorageError> {
        lock(&self.t)?.versions.insert(version.id, version);
        Ok(())
    }
}

/// [`Owners`] over maps.
#[derive(Default)]
pub struct MemOwners {
    pub owners: Mutex<HashMap<OwnerId, OwnerInfo>>,
    /// (organization, user) -> relation. A user is always the owner of their
    /// own namespace.
    pub relations: Mutex<HashMap<(OwnerId, UserId), OwnerRelation>>,
}

impl MemOwners {
    pub fn insert(&self, info: OwnerInfo) {
        self.owners.lock().unwrap().insert(info.id, info);
    }

    pub fn relate(&self, owner: OwnerId, user: UserId, relation: OwnerRelation) {
        self.relations.lock().unwrap().insert((owner, user), relation);
    }
}

impl Owners for MemOwners {
    async fn owner(&self, id: OwnerId) -> Result<Option<OwnerInfo>, StorageError> {
        Ok(lock(&self.owners)?.get(&id).cloned())
    }

    async fn relation(&self, owner: OwnerId, user: UserId) -> Result<OwnerRelation, StorageError> {
        if owner.0 == user.0 {
            return Ok(OwnerRelation::Owner);
        }
        Ok(lock(&self.relations)?.get(&(owner, user)).copied().unwrap_or(OwnerRelation::Outside))
    }
}

/// [`PackageRoles`] over a map.
#[derive(Default)]
pub struct MemRoles {
    pub roles: Mutex<HashMap<(PackageId, UserId), PackageRole>>,
}

impl MemRoles {
    pub fn grant(&self, package: PackageId, user: UserId, role: PackageRole) {
        self.roles.lock().unwrap().insert((package, user), role);
    }
}

impl PackageRoles for MemRoles {
    async fn role(&self, package: PackageId, user: UserId) -> Result<Option<PackageRole>, StorageError> {
        Ok(lock(&self.roles)?.get(&(package, user)).copied())
    }
}

/// [`PackageCredentials`] from tables: token users by user id, installations
/// by installation id. Unknown narrowing credentials permit nothing.
#[derive(Default)]
pub struct MemCredentials {
    pub tokens: Mutex<HashMap<u64, CredentialAccess>>,
    pub installations: Mutex<HashMap<u64, CredentialAccess>>,
    /// Repositories each installation can reach; absent means all.
    pub installation_repos: Mutex<HashMap<u64, Vec<RepoId>>>,
}

impl MemCredentials {
    /// What token principals of `user` may do.
    pub fn set_token(&self, user: u64, access: CredentialAccess) {
        self.tokens.lock().unwrap().insert(user, access);
    }

    pub fn set_installation(&self, installation: u64, access: CredentialAccess) {
        self.installations.lock().unwrap().insert(installation, access);
    }
}

impl PackageCredentials for MemCredentials {
    fn credential(&self, principal: &Principal, repo: Option<RepoId>) -> CredentialAccess {
        match principal {
            Principal::Anonymous => CredentialAccess::NONE,
            Principal::Actor { credential: Credential::Full, .. } => CredentialAccess::FULL,
            Principal::Actor { id, credential: Credential::Grant(_) } => {
                self.tokens.lock().ok().and_then(|t| t.get(id).copied()).unwrap_or(CredentialAccess::NONE)
            }
            Principal::Installation { installation_id, .. } => {
                if let (Some(repo), Ok(sel)) = (repo, self.installation_repos.lock()) {
                    if sel.get(installation_id).is_some_and(|r| !r.contains(&repo)) {
                        return CredentialAccess::NONE;
                    }
                }
                self.installations
                    .lock()
                    .ok()
                    .and_then(|t| t.get(installation_id).copied())
                    .unwrap_or(CredentialAccess::NONE)
            }
        }
    }
}

/// The sha256 hex digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// [`BlobStore`] in memory.
#[derive(Default)]
pub struct MemBlobs {
    blobs: Mutex<HashMap<String, Vec<u8>>>,
}

impl BlobStore for MemBlobs {
    async fn put(&self, bytes: Vec<u8>) -> Result<String, StorageError> {
        let digest = sha256_hex(&bytes);
        lock(&self.blobs)?.insert(digest.clone(), bytes);
        Ok(digest)
    }

    async fn get(&self, sha256: &str) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(lock(&self.blobs)?.get(sha256).cloned())
    }

    async fn exists(&self, sha256: &str) -> Result<bool, StorageError> {
        Ok(lock(&self.blobs)?.contains_key(sha256))
    }

    async fn delete(&self, sha256: &str) -> Result<bool, StorageError> {
        Ok(lock(&self.blobs)?.remove(sha256).is_some())
    }
}

/// A [`RegistryProtocol`] that refuses everything: the protocols are not
/// ported.
pub struct UnsupportedRegistry(pub PackageType);

impl RegistryProtocol for UnsupportedRegistry {
    fn ecosystem(&self) -> PackageType {
        self.0
    }

    async fn publish(&self, _: PublishRequest) -> Result<PackageVersion, RegistryError> {
        Err(RegistryError::Unsupported(self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::fixtures::{package, version};
    use crate::package::AccessModel;
    use std::sync::Arc;

    #[tokio::test]
    async fn store_commit_is_atomic_and_records_events() {
        let s = MemPackages::default();
        let p = package(1, AccessModel::Repository);
        s.put_package(p.clone()).await.unwrap();
        s.put_version(version(1, 1, "1.0.0")).await.unwrap();
        assert_eq!(s.find(OwnerId(1), PackageType::Npm, "pkg1").await.unwrap().unwrap().id, PackageId(1));
        let ctx = crate::lifecycle::Ctx { actor: None, now: crate::UnixTime(5), public: false, token: "t".into() };
        let change = crate::lifecycle::delete_package(&p, &s.versions(PackageId(1)).await.unwrap(), &ctx).unwrap();
        s.fail_next(StorageError::Unavailable);
        assert!(s.commit(change.clone()).await.is_err());
        assert!(s.outbox().is_empty());
        s.commit(change).await.unwrap();
        assert_eq!(s.outbox().len(), 2);
        assert!(s.find(OwnerId(1), PackageType::Npm, "pkg1").await.unwrap().is_none());
        assert_eq!(s.deleted_by_original_name(OwnerId(1), PackageType::Npm, "pkg1").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn blobs_are_content_addressed() {
        let b = MemBlobs::default();
        let d = b.put(b"abc".to_vec()).await.unwrap();
        assert_eq!(d, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(b.exists(&d).await.unwrap());
        assert!(b.delete(&d).await.unwrap());
        assert_eq!(b.get(&d).await.unwrap(), None);
    }

    #[test]
    fn credentials_fail_closed() {
        #[derive(Debug)]
        struct G;
        impl gitvault_core::auth::CredentialGrant for G {
            fn kind(&self) -> gitvault_core::auth::CredentialKind {
                gitvault_core::auth::CredentialKind::PersonalAccessToken
            }
            fn permits(&self, _: gitvault_core::auth::Action, _: &gitvault_core::auth::RepoFacts) -> bool {
                true
            }
        }
        let c = MemCredentials::default();
        let tok = Principal::with_grant(7, Arc::new(G));
        assert_eq!(c.credential(&tok, None), CredentialAccess::NONE);
        c.set_token(7, CredentialAccess::from_scopes(["read:packages"]));
        assert!(c.credential(&tok, None).read);
        assert_eq!(c.credential(&Principal::actor(7), None), CredentialAccess::FULL);
        assert_eq!(c.credential(&Principal::Anonymous, None), CredentialAccess::NONE);
    }

    #[tokio::test]
    async fn unsupported_registry() {
        let r = UnsupportedRegistry(PackageType::Npm);
        let req = PublishRequest {
            owner: OwnerId(1),
            package_type: PackageType::Npm,
            name: "x".into(),
            version: "1".into(),
            repository: None,
            actor: UserId(1),
            files: vec![],
        };
        assert_eq!(r.publish(req).await, Err(RegistryError::Unsupported(PackageType::Npm)));
    }
}
