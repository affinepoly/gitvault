//! Errors (fundamental 04). Each variant carries the legacy status and
//! message so the API layer renders it unchanged. Citations are
//! `app/api/packages.rb` unless noted.

use gitvault_core::error::StorageError;
use gitvault_core::ErrorKind;

/// `PUBLIC_VERSION_DELETE_LIMIT` (registry/package_download_stats_service.rb:8).
pub const PUBLIC_VERSION_DELETE_LIMIT: u64 = 5000;

/// `Registry::Package::PUBLIC_PACKAGE_DELETE_ERR_MSG` (registry/package.rb:247).
pub const PUBLIC_PACKAGE_DELETE_ERR_MSG: &str = "Publicly visible packages with a version with more than 5000 downloads cannot be deleted. Contact GitVault support for further assistance.";

/// `Registry::PackageVersion::PUBLIC_PACKAGE_VERSION_DELETE_ERR_MSG` (registry/package_version.rb:264).
pub const PUBLIC_PACKAGE_VERSION_DELETE_ERR_MSG: &str = "Publicly visible package versions with more than 5000 downloads cannot be deleted. Contact GitVault support for further assistance.";

/// What a migration lock refuses (four distinct legacy messages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationOp {
    DeletePackage,
    RestorePackage,
    DeleteVersion,
    RestoreVersion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageError {
    /// Enterprise server without the registry (461, 543, ...).
    RegistryDisabled,
    /// `PackageRegistryHelper.allow_access_to_actor?` refused a spammy
    /// owner's namespace (465).
    OwnerHidden,
    /// 506-508.
    InvalidPackageType,
    /// `string_param!` (1494-1503).
    MissingParam(&'static str),
    /// `string_visibility_param!` (1517-1519).
    InvalidVisibility,
    /// 1012-1014.
    InvalidState,
    /// 607-611.
    PaginationTooDeep,
    PackageNotFound,
    VersionNotFound,
    /// `set_forbidden_message` + denied `control_access`: 403 with the
    /// endpoint's message.
    Forbidden(&'static str),
    /// Public package with a version above the download limit (799-802, 836-839).
    PublicPackageDeleteBlocked,
    /// Public version above the download limit (1288-1291, 1354-1357).
    PublicVersionDeleteBlocked,
    /// v1: the only version cannot be deleted (1258-1260).
    LastVersion,
    /// Container: the only tagged version cannot be deleted (1335-1339).
    LastTaggedVersion,
    MigrationInProgress(MigrationOp),
    /// 873-875, 956-958.
    MultipleDeletedMatches,
    /// 887-889, 928-931.
    ActivePackageExists,
    /// Registry `AlreadyExistsError` on restore: 409 for a package
    /// (982-985), 400 for a version (1473-1476).
    ActiveVersionExists { package_restore: bool },
    /// v1 `restore!` past 30 days raises `PackageDeletionError`, which the
    /// endpoint does not rescue (922-932): a 500.
    RestoreWindowExpired,
    /// v1 version `restore!` with a live version of the same name raises
    /// `PackageVersionConflictError`, not rescued (1417-1427): a 500.
    VersionConflict,
    /// v1: restoring a version of a deleted package (1423-1426).
    PackageDeleted,
    /// The store failed.
    Storage(StorageError),
}

impl PackageError {
    pub fn status(&self) -> u16 {
        match self {
            Self::RegistryDisabled | Self::OwnerHidden | Self::PackageNotFound | Self::VersionNotFound => 404,
            Self::InvalidPackageType | Self::MissingParam(_) | Self::InvalidVisibility | Self::InvalidState => 422,
            Self::PackageDeleted => 422,
            Self::PaginationTooDeep
            | Self::PublicPackageDeleteBlocked
            | Self::PublicVersionDeleteBlocked
            | Self::LastVersion
            | Self::LastTaggedVersion => 400,
            Self::Forbidden(_) | Self::MigrationInProgress(_) => 403,
            Self::MultipleDeletedMatches | Self::ActivePackageExists => 409,
            Self::ActiveVersionExists { package_restore: true } => 409,
            Self::ActiveVersionExists { package_restore: false } => 400,
            Self::RestoreWindowExpired | Self::VersionConflict => 500,
            Self::Storage(StorageError::Unavailable | StorageError::Deadlock) => 503,
            Self::Storage(_) => 500,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::RegistryDisabled => {
                "GitVault Packages has not been enabled. Contact your Enterprise Administrator to enable GitVault Packages.".into()
            }
            Self::OwnerHidden => "Not Found".into(),
            Self::InvalidPackageType => "The package_type parameter is invalid.".into(),
            Self::MissingParam(key) => format!("The {key} parameter is required."),
            Self::InvalidVisibility => crate::visibility::InvalidVisibility::MESSAGE.into(),
            Self::InvalidState => "The state parameter is invalid.".into(),
            Self::PaginationTooDeep => "The per_page and page parameters are invalid. The value of per_page multipled by page cannot be greater than 10000.".into(),
            Self::PackageNotFound => "Package not found.".into(),
            Self::VersionNotFound => "Package version not found.".into(),
            Self::Forbidden(m) => (*m).into(),
            Self::PublicPackageDeleteBlocked => PUBLIC_PACKAGE_DELETE_ERR_MSG.into(),
            Self::PublicVersionDeleteBlocked => PUBLIC_PACKAGE_VERSION_DELETE_ERR_MSG.into(),
            Self::LastVersion => "You cannot delete the last version of a package. You must delete the package instead.".into(),
            Self::LastTaggedVersion => {
                "You cannot delete the last tagged version of a package. You must delete the package instead.".into()
            }
            Self::MigrationInProgress(op) => match op {
                MigrationOp::DeletePackage => "This package cannot be deleted due to an ongoing migration. Please try again later",
                MigrationOp::RestorePackage => "This package cannot be restored due to an ongoing migration. Please try again later",
                MigrationOp::DeleteVersion => "This version cannot be deleted due to an ongoing migration. Please try again later",
                MigrationOp::RestoreVersion => "This version cannot be restored due to an ongoing migration. Please try again later",
            }
            .into(),
            Self::MultipleDeletedMatches => {
                "Multiple deleted packages match given name, specify a package by providing a restore token".into()
            }
            Self::ActivePackageExists => "An active package already exists with given name.".into(),
            Self::ActiveVersionExists { .. } => "Active package version already exists with given name.".into(),
            Self::PackageDeleted => "Restore not allowed at the moment, please try after some time.".into(),
            Self::RestoreWindowExpired | Self::VersionConflict => "Server Error".into(),
            Self::Storage(StorageError::Unavailable | StorageError::Deadlock) => "Server Error".into(),
            Self::Storage(_) => "Internal server error.".into(),
        }
    }

    pub fn kind(&self) -> ErrorKind {
        match self.status() {
            404 => ErrorKind::NotFound,
            409 => ErrorKind::Conflict,
            503 => ErrorKind::Retryable,
            500 => ErrorKind::Internal,
            _ => ErrorKind::Client,
        }
    }
}

impl From<StorageError> for PackageError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_embed_the_limit() {
        assert!(PUBLIC_PACKAGE_DELETE_ERR_MSG.contains(&PUBLIC_VERSION_DELETE_LIMIT.to_string()));
        assert!(PUBLIC_PACKAGE_VERSION_DELETE_ERR_MSG.contains(&PUBLIC_VERSION_DELETE_LIMIT.to_string()));
    }

    #[test]
    fn statuses_and_kinds() {
        assert_eq!(PackageError::MissingParam("package").message(), "The package parameter is required.");
        assert_eq!(PackageError::ActiveVersionExists { package_restore: true }.status(), 409);
        assert_eq!(PackageError::ActiveVersionExists { package_restore: false }.status(), 400);
        assert_eq!(PackageError::PackageNotFound.kind(), ErrorKind::NotFound);
        assert_eq!(PackageError::Storage(StorageError::Unavailable).kind(), ErrorKind::Retryable);
        assert_eq!(PackageError::RestoreWindowExpired.kind(), ErrorKind::Internal);
    }
}
