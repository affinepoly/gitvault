//! Migrations (gh-migrator): the `Migration` record and its state machine,
//! organization/user export archives, and the import preparation rules.
//!
//! Ported from `lib/github/migrator/` (serializers, `exporter.rb`,
//! `export_preparer.rb`, `import_preparer.rb`, `import_mapper/`,
//! `conflicts_detector/`, `user_content_rewriter.rb`, `url_translator.rb`,
//! `schema_version.rb`, `tar_utils.rb`), `packages/import_export/app/models/`
//! (`migration.rb`, `migration_file.rb`, `migratable_resource.rb`) and the
//! request rules of `app/api/migrations.rb`.
//!
//! - [`migration`], [`state`]: the record, flags, start validation, workflow.
//! - [`export`]: read port facts, archive records (legacy JSON per model),
//!   collection, serialization and packaging ([`tar`]).
//! - [`import`]: preparing, URL translation, conflicts, mapping (users to
//!   existing users or mannequins), user content rewriting. Running the
//!   import is the [`ports::ImportExecutor`] port.
//! - [`job`]: the export job.
//! - [`ports`], [`memory`]: ports and in-memory adapters.

pub mod error;
pub mod export;
pub mod import;
pub mod job;
pub mod memory;
pub mod migration;
pub mod ports;
pub mod schema;
pub mod state;
pub mod tar;
pub mod urls;

pub use error::MigrationError;
pub use migration::{ExportOptions, Migration, MigrationFile, NewMigration, Owner, OwnerKind, StartError, StartSettings};
pub use state::{MigrationEvent, MigrationState, NoTransitionAllowed};
