//! Organization and user migration endpoints, ported from
//! `app/api/migrations.rb`; the JSON is `migration_hash`
//! (`app/api/serializer/migrations_dependency.rb`). The model, the start
//! rules, the state machine and the export itself are in
//! `gitvault-migrations`; the export runs in a job ([`MigrationJobs`]).
//!
//! Paths are the legacy internal ones: `/organizations/{organization_id}/migrations...`
//! and `/user/migrations...`. The public `/orgs/{org}/migrations` is the
//! rewrite layer's job; the `url` fields use the public paths, as legacy.
//!
//! The deprecated source import API (`app/api/porter.rb`, "import from
//! another VCS", sunset 2024-04-12) is still routed in legacy, but behind
//! `import_export_deprecate_source_imports_api` (default on) every route
//! answers 404 with the deprecation message; [`routes`] serves exactly that
//! (see [`MigrationSettings::porter_available`]).
//!
//! Mount with `.merge(gitvault_api_migrations::routes::<B>().with_state(backend))`.

mod body;
mod handlers;
pub mod json;
pub mod memory;

/// The domain crate, for embedders that name its store types.
pub use gitvault_migrations;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{delete, get, put};
use axum::Router;

use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;
use gitvault_migrations::ports::{ArchiveStorage, MigrationJobs, MigrationRepos, MigrationStore};
use gitvault_migrations::Owner;
use gitvault_repos::model::Repository;

/// The 403 message every denied migration request gets
/// (`set_forbidden_message` in the `before` filter, `migrations.rb:9`).
pub const FORBIDDEN_MESSAGE: &str = "Authorization failed. Please visit https://docs.gitvault.com/migrations/using-ghe-migrator/exporting-migration-data-from-gitvaultcom for more information.";

/// `porter.rb:19`.
pub const SOURCE_IMPORTS_DEPRECATED: &str =
    "This endpoint has been deprecated. To import a repository, please use the GitVault Importer tool at https://gitvault.com/new/import.";
/// `Api::Porter::MAINTENANCE_MODE_MESSAGE`.
pub const PORTER_MAINTENANCE_MESSAGE: &str = "Import API is currently in maintenance mode. Please try again later.";

/// Deployment settings.
#[derive(Clone, Debug, Default)]
pub struct MigrationSettings {
    /// `GitVault.enterprise?`.
    pub enterprise: bool,
    /// `GitVault.migrations_blob_storage_type.present?`.
    pub blob_storage_configured: bool,
    /// The `restrict_repo_fields_in_migration_resource` changeset: the
    /// backend's `repository_json` should then be `simple_repository_hash`.
    pub restrict_repo_fields: bool,
    /// `GitVault.porter_available?`; when false the source import routes
    /// are a plain 404.
    pub porter_available: bool,
    /// `GitVault.porter_maintenance_mode?`.
    pub porter_maintenance_mode: bool,
}

/// What the migration endpoints need.
pub trait MigrationsBackend: Send + Sync + 'static {
    /// Authentication and the deployment config.
    type Api: gitvault_api::Backend;
    type Store: MigrationStore;
    type Repos: MigrationRepos;
    type Archives: ArchiveStorage;
    type Jobs: MigrationJobs;

    fn api(&self) -> &Self::Api;
    fn store(&self) -> &Self::Store;
    fn repos(&self) -> &Self::Repos;
    fn archives(&self) -> &Self::Archives;
    fn jobs(&self) -> &Self::Jobs;
    fn settings(&self) -> &MigrationSettings;

    /// `find_org!`: an organization by id.
    fn organization(&self, id: u64) -> impl Future<Output = Result<Option<Owner>, StorageError>> + Send + '_;
    /// A user account by id (the current user as owner).
    fn user(&self, id: u64) -> impl Future<Output = Result<Option<Owner>, StorageError>> + Send + '_;

    /// `control_access :migration_export, resource: owner`
    /// (`user_exporter`: the user itself with `repo` and `user` scopes;
    /// `octoshift_exporter`: org admins with `admin:org` and `repo`).
    fn may_export(&self, principal: &Principal, owner: &Owner) -> bool;
    /// `control_access :write_migration` (`org_admin`).
    fn may_write_migration(&self, principal: &Principal, org: &Owner) -> bool;
    /// `control_access :migration_repo_unlock, repo:` (`repo_administration_writer`).
    fn may_unlock_repo(&self, principal: &Principal, repo: &Repository) -> bool;

    /// `user_hash(owner)` as JSON text.
    fn owner_json(&self, owner: &Owner) -> String;
    /// `repository_hash(repo)` (or `simple_repository_hash`) as JSON text.
    fn repository_json(&self, repo: &Repository) -> String;
    /// `SimpleUUID::UUID.new.to_guid`.
    fn new_guid(&self) -> String;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: MigrationsBackend>() -> Router<Arc<B>> {
    export_routes::<B>().merge(source_import_routes::<B>())
}

/// The migration (export) routes alone, without the source import routes.
pub fn export_routes<B: MigrationsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // migrations/start-for-org, migrations/list-for-org
        .route("/organizations/{organization_id}/migrations", get(org_list::<B>).post(org_start::<B>))
        // migrations/get-status-for-org
        .route("/organizations/{organization_id}/migrations/{migration_id}", get(org_get::<B>))
        // migrations/list-repos-for-org
        .route("/organizations/{organization_id}/migrations/{migration_id}/repositories", get(org_repos::<B>))
        // migrations/download-archive-for-org, internal PATCH, migrations/delete-archive-for-org
        .route(
            "/organizations/{organization_id}/migrations/{migration_id}/archive",
            get(org_archive::<B>).patch(org_archive_update::<B>).delete(org_archive_delete::<B>),
        )
        // migrations/unlock-repo-for-org
        .route("/organizations/{organization_id}/migrations/{migration_id}/repos/{repo}/lock", delete(org_unlock::<B>))
        // migrations/start-for-authenticated-user, migrations/list-for-authenticated-user
        .route("/user/migrations", get(user_list::<B>).post(user_start::<B>))
        // migrations/get-status-for-authenticated-user
        .route("/user/migrations/{migration_id}", get(user_get::<B>))
        // migrations/list-repos-for-authenticated-user
        .route("/user/migrations/{migration_id}/repositories", get(user_repos::<B>))
        // migrations/get-archive-for-authenticated-user, migrations/delete-archive-for-authenticated-user
        .route("/user/migrations/{migration_id}/archive", get(user_archive::<B>).delete(user_archive_delete::<B>))
        // migrations/unlock-repo-for-authenticated-user
        .route("/user/migrations/{migration_id}/repos/{repo}/lock", delete(user_unlock::<B>))
}

/// The deprecated source import routes (`porter.rb`) alone.
pub fn source_import_routes<B: MigrationsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // Deprecated source imports (porter.rb): start/update/cancel/status,
        // commit authors, map author, LFS preference, large files.
        .route(
            "/repositories/{id}/import",
            put(source_import::<B>).get(source_import::<B>).patch(source_import::<B>).delete(source_import::<B>),
        )
        .route("/repositories/{id}/import/authors", get(source_import::<B>))
        .route("/repositories/{id}/import/authors/{author_id}", axum::routing::patch(source_import::<B>))
        .route("/repositories/{id}/import/lfs", axum::routing::patch(source_import::<B>))
        .route("/repositories/{id}/import/large_files", get(source_import::<B>))
}
