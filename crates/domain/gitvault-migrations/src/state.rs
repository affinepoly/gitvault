//! The migration state machine: `workflow :state` in
//! `packages/import_export/app/models/migration.rb:51-131`.
//!
//! The `workflow` gem attaches each `event` to the state declared just above
//! it, so `event :unlock` (`migration.rb:113`) belongs to `imported`. The
//! test-only `authz_test` state is not ported.

/// A migration state, with the integer stored in `migrations.state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MigrationState {
    Pending,
    Exporting,
    Exported,
    Failed,
    FailedImport,
    Waiting,
    ArchiveUploaded,
    ExportArchiveUploaded,
    Preparing,
    Conflicts,
    Mapping,
    Ready,
    Importing,
    Imported,
    Unlocked,
}

/// A workflow event (`migration.exporting!`, `migration.failed!`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MigrationEvent {
    Failed,
    Exporting,
    BeginPrepare,
    BeginMap,
    BeginImport,
    Exported,
    UploadArchive,
    RetryExport,
    RetryImport,
    Prepare,
    NoConflictsDetected,
    ConflictsDetected,
    EnqueueMap,
    ResolveConflicts,
    Import,
    CompleteImport,
    FailedImport,
    Unlock,
}

/// `Workflow::NoTransitionAllowed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoTransitionAllowed {
    pub from: MigrationState,
    pub event: MigrationEvent,
}

impl std::fmt::Display for NoTransitionAllowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "There is no event {} defined for the {} state", self.event.name(), self.from.name())
    }
}

impl std::error::Error for NoTransitionAllowed {}

impl MigrationState {
    pub const ALL: [MigrationState; 15] = [
        Self::Pending,
        Self::Exporting,
        Self::Exported,
        Self::Failed,
        Self::FailedImport,
        Self::Waiting,
        Self::ArchiveUploaded,
        Self::ExportArchiveUploaded,
        Self::Preparing,
        Self::Conflicts,
        Self::Mapping,
        Self::Ready,
        Self::Importing,
        Self::Imported,
        Self::Unlocked,
    ];

    /// `current_state.name`, as `migration_hash[:state]` shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Exporting => "exporting",
            Self::Exported => "exported",
            Self::Failed => "failed",
            Self::FailedImport => "failed_import",
            Self::Waiting => "waiting",
            Self::ArchiveUploaded => "archive_uploaded",
            Self::ExportArchiveUploaded => "export_archive_uploaded",
            Self::Preparing => "preparing",
            Self::Conflicts => "conflicts",
            Self::Mapping => "mapping",
            Self::Ready => "ready",
            Self::Importing => "importing",
            Self::Imported => "imported",
            Self::Unlocked => "unlocked",
        }
    }

    /// The stored integer.
    pub fn value(self) -> u8 {
        match self {
            Self::Pending => 0,
            Self::Exporting => 1,
            Self::Exported => 2,
            Self::Failed => 3,
            Self::FailedImport => 10,
            Self::Waiting => 40,
            Self::ArchiveUploaded => 50,
            Self::ExportArchiveUploaded => 51,
            Self::Preparing => 60,
            Self::Conflicts => 70,
            Self::Mapping => 75,
            Self::Ready => 80,
            Self::Importing => 90,
            Self::Imported => 100,
            Self::Unlocked => 110,
        }
    }

    pub fn from_value(v: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.value() == v)
    }

    /// The state an event leads to, or `NoTransitionAllowed`.
    pub fn transition(self, event: MigrationEvent) -> Result<MigrationState, NoTransitionAllowed> {
        use MigrationEvent as E;
        use MigrationState as S;
        let to = match (self, event) {
            (S::Pending, E::Failed) => S::Failed,
            (S::Pending, E::Exporting) => S::Exporting,
            (S::Pending, E::BeginPrepare) => S::Preparing,
            (S::Pending, E::BeginMap) => S::Mapping,
            (S::Pending, E::BeginImport) => S::Importing,
            (S::Pending, E::Exported) => S::Exported,

            (S::Exporting, E::Exporting) => S::Exporting,
            (S::Exporting, E::UploadArchive) => S::ExportArchiveUploaded,
            (S::Exporting, E::Exported) => S::Exported,
            (S::Exporting, E::Failed) => S::Failed,

            (S::Failed, E::RetryExport) => S::Exporting,
            (S::FailedImport, E::RetryImport) => S::Pending,
            (S::Waiting, E::UploadArchive) => S::ArchiveUploaded,

            (S::ArchiveUploaded, E::UploadArchive) => S::ArchiveUploaded,
            (S::ArchiveUploaded, E::Prepare) => S::Pending,

            (S::ExportArchiveUploaded, E::Exported) => S::Exported,
            (S::ExportArchiveUploaded, E::Failed) => S::Failed,

            (S::Preparing, E::NoConflictsDetected) => S::Ready,
            (S::Preparing, E::ConflictsDetected) => S::Conflicts,
            (S::Preparing, E::Failed) => S::Failed,
            (S::Preparing, E::Prepare) => S::Pending,

            (S::Conflicts, E::EnqueueMap) => S::Pending,

            (S::Mapping, E::ConflictsDetected) => S::Conflicts,
            (S::Mapping, E::ResolveConflicts) => S::Ready,
            (S::Mapping, E::Failed) => S::Failed,

            (S::Ready, E::Import) => S::Pending,
            (S::Ready, E::ConflictsDetected) => S::Conflicts,
            (S::Ready, E::ResolveConflicts) => S::Ready,
            (S::Ready, E::EnqueueMap) => S::Pending,

            (S::Importing, E::Import) => S::Pending,
            (S::Importing, E::CompleteImport) => S::Imported,
            (S::Importing, E::FailedImport) => S::FailedImport,

            (S::Imported, E::Unlock) => S::Unlocked,
            (from, event) => return Err(NoTransitionAllowed { from, event }),
        };
        Ok(to)
    }

    /// `migration.conflicts?` / `failed?` (checked before an archive upload,
    /// `app/api/migrations.rb:183`).
    pub fn blocks_archive_upload(self) -> bool {
        matches!(self, Self::Conflicts | Self::Failed)
    }
}

impl MigrationEvent {
    pub fn name(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Exporting => "exporting",
            Self::BeginPrepare => "begin_prepare",
            Self::BeginMap => "begin_map",
            Self::BeginImport => "begin_import",
            Self::Exported => "exported",
            Self::UploadArchive => "upload_archive",
            Self::RetryExport => "retry_export",
            Self::RetryImport => "retry_import",
            Self::Prepare => "prepare",
            Self::NoConflictsDetected => "no_conflicts_detected",
            Self::ConflictsDetected => "conflicts_detected",
            Self::EnqueueMap => "enqueue_map",
            Self::ResolveConflicts => "resolve_conflicts",
            Self::Import => "import",
            Self::CompleteImport => "complete_import",
            Self::FailedImport => "failed_import",
            Self::Unlock => "unlock",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MigrationEvent as E;
    use MigrationState as S;

    #[test]
    fn export_happy_path() {
        let s = S::Pending.transition(E::Exporting).unwrap();
        assert_eq!(s, S::Exporting);
        assert_eq!(s.transition(E::Exporting).unwrap(), S::Exporting);
        assert_eq!(s.transition(E::Exported).unwrap(), S::Exported);
    }

    #[test]
    fn exported_is_final() {
        for e in [E::Failed, E::Exporting, E::Exported, E::RetryExport, E::Unlock] {
            assert!(S::Exported.transition(e).is_err());
        }
    }

    #[test]
    fn failed_can_only_retry_export() {
        assert_eq!(S::Failed.transition(E::RetryExport).unwrap(), S::Exporting);
        let err = S::Failed.transition(E::Exported).unwrap_err();
        assert_eq!(err.to_string(), "There is no event exported defined for the failed state");
    }

    #[test]
    fn unlock_belongs_to_imported() {
        assert_eq!(S::Imported.transition(E::Unlock).unwrap(), S::Unlocked);
        assert!(S::Ready.transition(E::Unlock).is_err());
    }

    #[test]
    fn values_round_trip() {
        for s in S::ALL {
            assert_eq!(S::from_value(s.value()), Some(s));
        }
        assert_eq!(S::from_value(4), None);
        assert_eq!(S::ExportArchiveUploaded.name(), "export_archive_uploaded");
    }

    #[test]
    fn upload_blocked_states() {
        assert!(S::Conflicts.blocks_archive_upload());
        assert!(S::Failed.blocks_archive_upload());
        assert!(!S::Exporting.blocks_archive_upload());
    }
}
