//! Ports. In-memory adapters are in [`crate::memory`].

use std::future::Future;

use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;

use crate::access::{CredentialAccess, OwnerRelation, PackageRole};
use crate::ecosystem::PackageType;
use crate::lifecycle::Change;
use crate::package::{Package, PackageVersion};
use crate::visibility::OwnerPackageSettings;
use crate::{OwnerId, PackageId, RepoId, UserId};

/// Package metadata storage (legacy `registry_packages`, `package_versions`
/// and the registry metadata service's tables).
pub trait PackageStore: Send + Sync {
    fn get(&self, id: PackageId) -> impl Future<Output = Result<Option<Package>, StorageError>> + Send + '_;

    /// The owner's package of this type whose current name is `name`
    /// (`owner.packages.find_by(name:, package_type:)`). Deleted packages
    /// carry `deleted_<token>` names, so this finds live packages unless the
    /// caller asks for a deleted name.
    fn find<'a>(&'a self, owner: OwnerId, package_type: PackageType, name: &'a str) -> impl Future<Output = Result<Option<Package>, StorageError>> + Send + 'a;

    /// Every package of the owner and type, deleted ones included, by
    /// creation time then id.
    fn list(&self, owner: OwnerId, package_type: PackageType) -> impl Future<Output = Result<Vec<Package>, StorageError>> + Send + '_;

    /// The owner's deleted packages of this type whose original name is
    /// `name` (`owner.packages.where(original_name:, package_type:)`).
    fn deleted_by_original_name<'a>(&'a self, owner: OwnerId, package_type: PackageType, name: &'a str) -> impl Future<Output = Result<Vec<Package>, StorageError>> + Send + 'a;

    /// All versions of a package, deleted ones included.
    fn versions(&self, package: PackageId) -> impl Future<Output = Result<Vec<PackageVersion>, StorageError>> + Send + '_;

    /// Writes the change's rows and appends its events to the outbox in one
    /// transaction (fundamental 08).
    fn commit(&self, change: Change) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Inserts or replaces a package (publishing, seeding).
    fn put_package(&self, package: Package) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Inserts or replaces a version (publishing, seeding).
    fn put_version(&self, version: PackageVersion) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// An owner (user or organization) as the packages domain sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerInfo {
    pub id: OwnerId,
    pub login: String,
    pub settings: OwnerPackageSettings,
    /// `owner.spammy?`: the namespace is hidden from everyone but its admins
    /// (`PackageRegistryHelper.allow_access_to_actor?`).
    pub spammy: bool,
}

impl OwnerInfo {
    pub fn is_organization(&self) -> bool {
        self.settings.is_organization
    }
}

/// Owners and memberships (owned by the users and orgs domains).
pub trait Owners: Send + Sync {
    fn owner(&self, id: OwnerId) -> impl Future<Output = Result<Option<OwnerInfo>, StorageError>> + Send + '_;

    /// The user's relation to the owner: the user namespace itself or an
    /// organization owner is [`OwnerRelation::Owner`] (`adminable_by?`).
    fn relation(&self, owner: OwnerId, user: UserId) -> impl Future<Output = Result<OwnerRelation, StorageError>> + Send + '_;
}

/// Package roles granted to users and teams (legacy `user_roles` with
/// `target_type = 'Package'`).
pub trait PackageRoles: Send + Sync {
    /// The highest role the user holds on the package, directly or through
    /// a team.
    fn role(&self, package: PackageId, user: UserId) -> impl Future<Output = Result<Option<PackageRole>, StorageError>> + Send + '_;
}

/// What the request's credential permits on packages.
///
/// The core [`gitvault_core::auth::CredentialGrant`] answers repository
/// actions only, and packages scopes (`read:packages`, `write:packages`,
/// `delete:packages`) and the `packages` app permission are not among them,
/// so this port answers for packages. Implementations read token scopes or
/// the installation's `packages` permission (and, for an installation and a
/// repository, its repository selection). Principals without a narrowing
/// credential are [`CredentialAccess::FULL`]; a principal the
/// implementation does not know is [`CredentialAccess::NONE`].
pub trait PackageCredentials: Send + Sync {
    fn credential(&self, principal: &Principal, repo: Option<RepoId>) -> CredentialAccess;
}

/// Content-addressed storage for package files and container layers
/// (legacy S3/Azure blob storage behind the registries).
pub trait BlobStore: Send + Sync {
    /// Stores bytes under their sha256 hex digest; returns the digest.
    fn put(&self, bytes: Vec<u8>) -> impl Future<Output = Result<String, StorageError>> + Send + '_;
    fn get<'a>(&'a self, sha256: &'a str) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a;
    fn exists<'a>(&'a self, sha256: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    /// Removes a blob no version references any more (`destroy_if_orphaned`).
    fn delete<'a>(&'a self, sha256: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

/// A publish request from a registry protocol front end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishRequest {
    pub owner: OwnerId,
    pub package_type: PackageType,
    pub name: String,
    pub version: String,
    pub repository: Option<RepoId>,
    pub actor: UserId,
    /// sha256 digests of files already in the [`BlobStore`].
    pub files: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// The ecosystem's protocol is not implemented.
    Unsupported(PackageType),
    Rejected(String),
    Storage(StorageError),
}

/// The registry protocol front end of one ecosystem (npm, Maven,
/// RubyGems, NuGet, OCI distribution). Not ported: the protocols parse
/// manifests, enforce ecosystem name grammars and publish through
/// [`PackageStore`] and [`BlobStore`].
pub trait RegistryProtocol: Send + Sync {
    fn ecosystem(&self) -> PackageType;
    fn publish(&self, req: PublishRequest) -> impl Future<Output = Result<PackageVersion, RegistryError>> + Send + '_;
}
