//! Migration errors: the classes of `lib/github/migrator/errors.rb` this
//! crate raises, with their legacy messages.

use gitvault_core::error::StorageError;

use crate::state::NoTransitionAllowed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MigrationError {
    /// `EmptyMigration`: no resources to export.
    EmptyMigration,
    /// `UnsupportedArchive`: no `schema.json`.
    UnsupportedArchive,
    /// `UnsupportedSchemaVersion`.
    UnsupportedSchemaVersion(String),
    /// `GuidCollision`.
    GuidCollision(String),
    /// `SecurityException` / a malformed tarball.
    InvalidArchive,
    /// `ExportFailure`.
    ExportFailure(String),
    /// `UnrecognizableUrlError` from the URL translator.
    UnrecognizableUrl(String),
    /// `FailedMapping`.
    FailedMapping(String),
    /// `CannotMapToMissingTarget`.
    CannotMapToMissingTarget(String),
    /// `CannotRenameToExistingModel`.
    CannotRenameToExistingModel(String),
    /// `ArgumentError, "missing argument: target_url"` (`mapping_input.rb`).
    MissingTargetUrl,
    /// `Workflow::NoTransitionAllowed`.
    NoTransition(NoTransitionAllowed),
    Storage(String),
}

impl MigrationError {
    pub fn message(&self) -> String {
        match self {
            Self::EmptyMigration => "Cannot process empty migration".into(),
            Self::UnsupportedArchive => {
                "schema.json does not exist in the archive and the schema could not be determined.".into()
            }
            Self::UnsupportedSchemaVersion(_) => {
                "gh-migrator does not support this migration archive schema version.".into()
            }
            Self::GuidCollision(guid) => format!("{guid} is already in use and cannot be used for a new import."),
            Self::InvalidArchive => {
                "InvalidArchive: Archive contained invalid data and could not be processed".into()
            }
            Self::ExportFailure(m)
            | Self::UnrecognizableUrl(m)
            | Self::FailedMapping(m)
            | Self::CannotMapToMissingTarget(m)
            | Self::CannotRenameToExistingModel(m)
            | Self::Storage(m) => m.clone(),
            Self::MissingTargetUrl => "missing argument: target_url".into(),
            Self::NoTransition(e) => e.to_string(),
        }
    }

    /// `MapWarning` errors: the mapping is rejected but the batch goes on
    /// (`api.rb` `process_mapping`).
    pub fn is_map_warning(&self) -> bool {
        matches!(self, Self::FailedMapping(_) | Self::CannotMapToMissingTarget(_) | Self::CannotRenameToExistingModel(_))
    }
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for MigrationError {}

impl From<StorageError> for MigrationError {
    fn from(e: StorageError) -> Self {
        Self::Storage(format!("{e:?}"))
    }
}

impl From<NoTransitionAllowed> for MigrationError {
    fn from(e: NoTransitionAllowed) -> Self {
        Self::NoTransition(e)
    }
}
