//! Ports. Adapters live elsewhere; [`crate::memory`] has in-memory ones.

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Repository;

use crate::export::facts::*;
use crate::import::resource::MigratableResource;
use crate::migration::{Migration, MigrationFile, NewMigration, Owner};
use crate::tar::Entry;

type R<T> = Result<T, StorageError>;

/// `migrations`, `migration_repositories` and `migration_files`.
pub trait MigrationStore: Send + Sync {
    /// Assigns the id; state `pending` (`migration_coordinator.rb:93-107`).
    fn insert(&self, new: NewMigration) -> impl Future<Output = R<Migration>> + Send + '_;
    /// `Migration.for_owner(owner).find_by(id:)`.
    fn get(&self, owner_id: u64, id: u64) -> impl Future<Output = R<Option<Migration>>> + Send + '_;
    fn get_by_guid<'a>(&'a self, guid: &'a str) -> impl Future<Output = R<Option<Migration>>> + Send + 'a;
    /// `Migration.for_owner(owner).newest`.
    fn list_for_owner(&self, owner_id: u64) -> impl Future<Output = R<Vec<Migration>>> + Send + '_;
    /// Saves state, file and timestamps.
    fn update<'a>(&'a self, m: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a;
}

/// Repository lookups and the migration lock
/// (`Repository#lock_for_migration`, `locked_on_migration?`,
/// `unlock_excluding_descendants!`).
pub trait MigrationRepos: Send + Sync {
    fn get(&self, id: RepoId) -> impl Future<Output = R<Option<Repository>>> + Send + '_;
    fn find_for_owner<'a>(&'a self, owner_id: u64, name: &'a str) -> impl Future<Output = R<Option<Repository>>> + Send + 'a;
    fn find_by_name_with_owner<'a>(&'a self, nwo: &'a str) -> impl Future<Output = R<Option<Repository>>> + Send + 'a;
    fn lock_for_migration(&self, id: RepoId) -> impl Future<Output = R<()>> + Send + '_;
    fn locked_on_migration(&self, id: RepoId) -> impl Future<Output = R<bool>> + Send + '_;
    fn unlock_excluding_descendants(&self, id: RepoId) -> impl Future<Output = R<()>> + Send + '_;
}

/// Archive blobs (`MigrationFile` with `Storage::Uploadable`).
pub trait ArchiveStorage: Send + Sync {
    /// Stores an export archive and returns its file row.
    fn store<'a>(&'a self, migration: &'a Migration, name: &'a str, bytes: Vec<u8>, uploader_id: u64)
        -> impl Future<Output = R<MigrationFile>> + Send + 'a;
    /// `file.download`: counts the download.
    fn record_download<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<()>> + Send + 'a;
    /// `file.download_url(actor:)`: a short-lived signed URL.
    fn download_url<'a>(&'a self, file: &'a MigrationFile, actor_id: u64) -> impl Future<Output = R<String>> + Send + 'a;
    /// `Migration#destroy_file` (`MigrationDestroyFileJob`).
    fn destroy<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<()>> + Send + 'a;
    fn read<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<Option<Vec<u8>>>> + Send + 'a;
}

/// Background jobs.
pub trait MigrationJobs: Send + Sync {
    /// `MigrationExportToArchiveJob.perform_later(migration)`.
    fn enqueue_export<'a>(&'a self, migration: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a;
    /// `MigrationDestroyFileJob.enqueue(migration)`.
    fn enqueue_destroy_file<'a>(&'a self, migration: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a;
}

/// The read port of the exporter: the models of one export, as facts.
pub trait ExportSource: Send + Sync {
    fn user(&self, id: u64) -> impl Future<Output = R<Option<UserFacts>>> + Send + '_;
    fn organization(&self, id: u64) -> impl Future<Output = R<Option<OrganizationFacts>>> + Send + '_;
    fn repository(&self, id: RepoId) -> impl Future<Output = R<Option<RepositoryFacts>>> + Send + '_;
    /// Every team of the organization.
    fn teams(&self, org_id: u64) -> impl Future<Output = R<Vec<TeamFacts>>> + Send + '_;
    fn protected_branches(&self, repo: RepoId) -> impl Future<Output = R<Vec<ProtectedBranchFacts>>> + Send + '_;
    fn milestones(&self, repo: RepoId) -> impl Future<Output = R<Vec<MilestoneFacts>>> + Send + '_;
    /// Issues that do not back a pull request, by id.
    fn issues(&self, repo: RepoId) -> impl Future<Output = R<Vec<IssueFacts>>> + Send + '_;
    fn pull_requests(&self, repo: RepoId) -> impl Future<Output = R<Vec<PullRequestFacts>>> + Send + '_;
    fn reviews(&self, repo: RepoId) -> impl Future<Output = R<Vec<ReviewFacts>>> + Send + '_;
    /// Comments on issues and pull requests.
    fn issue_comments(&self, repo: RepoId) -> impl Future<Output = R<Vec<IssueCommentFacts>>> + Send + '_;
    fn releases(&self, repo: RepoId) -> impl Future<Output = R<Vec<ReleaseFacts>>> + Send + '_;
    /// `UserAsset` attachments on the repository's issues, pull requests,
    /// comments and reviews.
    fn attachments(&self, repo: RepoId) -> impl Future<Output = R<Vec<AttachmentFacts>>> + Send + '_;
    /// The files of the bare repository (`wiki` for `<name>.wiki.git`),
    /// relative to its directory. `RepositoryArchiver#save`.
    fn git_files(&self, repo: RepoId, wiki: bool) -> impl Future<Output = R<Vec<Entry>>> + Send + '_;
    /// Asset bytes by guid (attachments and release assets). `None` when the
    /// download fails; legacy logs and goes on.
    fn asset<'a>(&'a self, guid: &'a str) -> impl Future<Output = R<Option<Vec<u8>>>> + Send + 'a;
    /// `actor_can_admin?` on the migration owner.
    fn can_admin<'a>(&'a self, actor_id: u64, owner: &'a Owner) -> impl Future<Output = R<bool>> + Send + 'a;
}

/// What the import of a prepared, conflict-free migration does: create the
/// models (`GitVault::Migrator::Importer` and the per-model importers). Only
/// the port is defined here.
pub trait ImportExecutor: Send + Sync {
    fn import<'a>(
        &'a self,
        guid: &'a str,
        resources: &'a [MigratableResource],
        archive: &'a [Entry],
    ) -> impl Future<Output = Result<ImportOutcome, crate::error::MigrationError>> + Send + 'a;
}

/// The result of an import run (`MigrationReporter.migrator_result`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    pub imported: usize,
    pub failed: usize,
}
