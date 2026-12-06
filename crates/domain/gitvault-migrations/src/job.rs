//! `MigrationExportToArchiveJob#perform` (`app/jobs/migration_export_to_archive_job.rb`):
//! `exporting!`, lock the repositories when asked (`ExportPreparer`), export,
//! store the archive, `exported!`; any failure is `failed!`.

use crate::error::MigrationError;
use crate::export::{export, ExportSettings};
use crate::migration::Migration;
use crate::ports::{ArchiveStorage, ExportSource, MigrationRepos, MigrationStore};
use crate::state::MigrationEvent;

/// The archive name (`gitvault-migration-<guid>.tar.gz`).
pub fn archive_name(m: &Migration) -> String {
    format!("{}.tar.gz", m.guid)
}

/// Runs the export of a pending migration and returns it in its final state.
pub async fn run_export<St, Rp, Src, Ar>(
    store: &St,
    repos: &Rp,
    source: &Src,
    archives: &Ar,
    settings: &ExportSettings,
    mut migration: Migration,
    now: i64,
) -> Result<Migration, MigrationError>
where
    St: MigrationStore,
    Rp: MigrationRepos,
    Src: ExportSource,
    Ar: ArchiveStorage,
{
    migration.fire(MigrationEvent::Exporting, now)?;
    store.update(&migration).await?;

    let attempt = async {
        if migration.options.lock_repositories {
            for id in &migration.repository_ids {
                repos.lock_for_migration(*id).await?;
            }
        }
        let result = export(source, &migration, settings, migration.creator_id).await?;
        let file = archives.store(&migration, &archive_name(&migration), result.archive, migration.creator_id).await?;
        Ok::<_, MigrationError>(file)
    }
    .await;

    match attempt {
        Ok(file) => {
            migration.file = Some(file);
            migration.fire(MigrationEvent::Exported, now)?;
            store.update(&migration).await?;
            Ok(migration)
        }
        Err(e) => {
            migration.fire(MigrationEvent::Failed, now)?;
            store.update(&migration).await?;
            Err(e)
        }
    }
}
