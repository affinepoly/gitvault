//! Package and version records, and repository linking.

use crate::ecosystem::{is_docker_base_layer, PackageType};
use crate::name::{self, NameError};
use crate::visibility::Visibility;
use crate::{OwnerId, PackageId, RepoId, UnixTime, UserId, VersionId};

/// Which rule set governs a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessModel {
    /// The repository-backed registry (`Registry::Package`): the package
    /// belongs to a repository (`belongs_to_repository_via_domain required:
    /// true`, registry/package.rb:137), its visibility is the repository's
    /// and every check is a repository check (`packages_access.rb`).
    Repository,
    /// The granular registry (`PackageRegistry::Package`): the package has
    /// its own visibility and package roles. When `inherit_from_repository`
    /// is set ("active sync perms", package_settings_controller.rb:472-494)
    /// the linked repository's collaborators are synced into package roles
    /// (`sync_access_from_repo`, package_registry/package.rb:242).
    Granular { visibility: Visibility, inherit_from_repository: bool },
}

/// A package (`registry_packages` row, or registry metadata package).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub id: PackageId,
    pub owner: OwnerId,
    pub package_type: PackageType,
    /// The current name; `deleted_<token>` while deleted.
    pub name: String,
    /// The name before deletion (legacy `original_name`); `None` when active.
    pub original_name: Option<String>,
    /// The linked repository. Always set for [`AccessModel::Repository`].
    pub repository: Option<RepoId>,
    pub access: AccessModel,
    /// v2 package description (v1 packages have none, `PackageV1Adapter#description`).
    pub description: Option<String>,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
    pub deleted_at: Option<UnixTime>,
    /// A registry migration is running for this package; deletes and
    /// restores are refused (`restrict_delete_restore_on_migration?`,
    /// registry/package.rb:613-615).
    pub migration_in_progress: bool,
}

impl Package {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn is_granular(&self) -> bool {
        matches!(self.access, AccessModel::Granular { .. })
    }

    /// The display name: `original_name` while deleted.
    pub fn display_name(&self) -> &str {
        self.original_name.as_deref().unwrap_or(&self.name)
    }

    /// The package's visibility. For a repository-backed package it is
    /// derived from the repository (`repo_public`).
    pub fn visibility(&self, repo_public: bool) -> Visibility {
        match self.access {
            AccessModel::Repository => Visibility::of_repository(repo_public),
            AccessModel::Granular { visibility, .. } => visibility,
        }
    }

    /// Whether repository roles flow into package access.
    pub fn inherits_repository_access(&self) -> bool {
        match self.access {
            AccessModel::Repository => true,
            AccessModel::Granular { inherit_from_repository, .. } => {
                inherit_from_repository && self.repository.is_some()
            }
        }
    }
}

/// A stored file of a version. Bytes live in the [`crate::ports::BlobStore`]
/// under `sha256`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// A package version (`package_versions` row, or registry metadata version).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageVersion {
    pub id: VersionId,
    pub package: PackageId,
    /// The version string (legacy `version` column; v2 `name`);
    /// `deleted_<token>` while deleted.
    pub name: String,
    pub original_name: Option<String>,
    /// The manifest digest of a v1 Docker image (named `sha256:<digest>` in
    /// the API, packages.rb:1908).
    pub sha256: Option<String>,
    /// v1 `summary` metadata / v2 `description`.
    pub summary: Option<String>,
    /// v2 `license`; v1 versions use the repository license.
    pub license: Option<String>,
    /// Container tags, or the npm dist-tags pointing at this version.
    pub tags: Vec<String>,
    /// Total downloads, already divided by file count as legacy computes
    /// it (`batched_downloads_in_range`, package_version.rb:86-118).
    pub download_count: u64,
    pub files: Vec<PackageFile>,
    pub author: Option<UserId>,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
    pub deleted_at: Option<UnixTime>,
    pub deleted_by: Option<UserId>,
    /// `migration_in_progress?` (package_version.rb:327-329).
    pub migration_in_progress: bool,
}

impl PackageVersion {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// The version name shown in the API: `original_name` while deleted
    /// (`version_name`, packages.rb:1960; v2 `name`, packages.rb:1859).
    pub fn display_name(&self) -> &str {
        if self.is_deleted() {
            self.original_name.as_deref().unwrap_or(&self.name)
        } else {
            &self.name
        }
    }

    pub fn is_base_layer(&self, package_type: PackageType) -> bool {
        is_docker_base_layer(package_type, &self.name, self.original_name.as_deref())
    }

    pub fn storage_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Versions of a package without the Docker base layer
/// (`exclude_docker_base_layer`).
pub fn without_base_layer(package_type: PackageType, versions: &[PackageVersion]) -> impl Iterator<Item = &PackageVersion> {
    versions.iter().filter(move |v| !v.is_base_layer(package_type))
}

/// A repository as the linking rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkTarget {
    pub id: RepoId,
    pub owner: OwnerId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// v1: the owner already has a package of this type and name on another
    /// repository.
    Name(NameError),
    /// v1 packages cannot move between repositories (the repository is
    /// their identity; legacy has no relink path).
    RepositoryPackageImmutable,
    /// v2: only repositories of the package's owner can be linked.
    DifferentOwner,
}

/// Links a package to a repository.
///
/// - Repository-backed: the owner follows the repository (`sync_owner_id`,
///   registry/package.rb:389) and the name must not be taken on another
///   repository (`check_registry_package_name`, 439-449). `existing` is the
///   owner's package with the same type and name, if any.
/// - Granular: the repository must belong to the package's owner (the
///   registry metadata service's rule for `org.opencontainers.image.source`
///   and the settings page); unlinking is `repo = None`.
pub fn link_repository(
    package: &mut Package,
    repo: Option<LinkTarget>,
    existing: Option<&Package>,
    now: UnixTime,
) -> Result<(), LinkError> {
    match package.access {
        AccessModel::Repository => {
            let Some(repo) = repo else { return Err(LinkError::RepositoryPackageImmutable) };
            if package.repository.is_some_and(|r| r != repo.id) {
                return Err(LinkError::RepositoryPackageImmutable);
            }
            if let Some(other) = existing {
                if other.id != package.id && other.repository != Some(repo.id) {
                    return Err(LinkError::Name(NameError::TakenByAnotherRepository));
                }
            }
            name::validate(&package.name).map_err(LinkError::Name)?;
            package.owner = repo.owner;
            package.repository = Some(repo.id);
        }
        AccessModel::Granular { .. } => {
            if let Some(repo) = repo {
                if repo.owner != package.owner {
                    return Err(LinkError::DifferentOwner);
                }
            }
            package.repository = repo.map(|r| r.id);
        }
    }
    package.updated_at = now;
    Ok(())
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn package(id: u64, access: AccessModel) -> Package {
        Package {
            id: PackageId(id),
            owner: OwnerId(1),
            package_type: PackageType::Npm,
            name: format!("pkg{id}"),
            original_name: None,
            repository: Some(RepoId::new(10).unwrap()),
            access,
            description: None,
            created_at: UnixTime(100),
            updated_at: UnixTime(100),
            deleted_at: None,
            migration_in_progress: false,
        }
    }

    pub fn version(id: u64, package: u64, name: &str) -> PackageVersion {
        PackageVersion {
            id: VersionId(id),
            package: PackageId(package),
            name: name.into(),
            original_name: None,
            sha256: None,
            summary: None,
            license: None,
            tags: vec![],
            download_count: 0,
            files: vec![PackageFile { name: "f".into(), size: 10, sha256: format!("{id:064}") }],
            author: Some(UserId(1)),
            created_at: UnixTime(100),
            updated_at: UnixTime(100),
            deleted_at: None,
            deleted_by: None,
            migration_in_progress: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn target(id: u64, owner: u64) -> LinkTarget {
        LinkTarget { id: RepoId::new(id).unwrap(), owner: OwnerId(owner) }
    }

    #[test]
    fn repository_packages_follow_their_repository() {
        let mut p = package(1, AccessModel::Repository);
        p.owner = OwnerId(99);
        link_repository(&mut p, Some(target(10, 5)), None, UnixTime(200)).unwrap();
        assert_eq!(p.owner, OwnerId(5));
        assert_eq!(link_repository(&mut p, Some(target(11, 5)), None, UnixTime(200)), Err(LinkError::RepositoryPackageImmutable));
        assert_eq!(link_repository(&mut p, None, None, UnixTime(200)), Err(LinkError::RepositoryPackageImmutable));

        let mut fresh = package(2, AccessModel::Repository);
        fresh.repository = None;
        let mut other = package(3, AccessModel::Repository);
        other.repository = Some(RepoId::new(12).unwrap());
        assert_eq!(
            link_repository(&mut fresh, Some(target(10, 1)), Some(&other), UnixTime(200)),
            Err(LinkError::Name(NameError::TakenByAnotherRepository))
        );
    }

    #[test]
    fn granular_packages_link_within_owner() {
        let mut p = package(1, AccessModel::Granular { visibility: Visibility::Private, inherit_from_repository: true });
        p.repository = None;
        assert!(!p.inherits_repository_access());
        assert_eq!(link_repository(&mut p, Some(target(10, 2)), None, UnixTime(1)), Err(LinkError::DifferentOwner));
        link_repository(&mut p, Some(target(10, 1)), None, UnixTime(1)).unwrap();
        assert!(p.inherits_repository_access());
        link_repository(&mut p, None, None, UnixTime(2)).unwrap();
        assert_eq!(p.repository, None);
    }

    #[test]
    fn display_names() {
        let mut v = version(1, 1, "deleted_x");
        v.original_name = Some("1.0.0".into());
        assert_eq!(v.display_name(), "deleted_x");
        v.deleted_at = Some(UnixTime(5));
        assert_eq!(v.display_name(), "1.0.0");
    }
}
