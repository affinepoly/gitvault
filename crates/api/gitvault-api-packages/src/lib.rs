//! REST packages endpoints over `gitvault-packages`, ported from
//! `app/api/packages.rb`; JSON from
//! `app/api/serializer/packages_dependency.rb` and the adapters at the end
//! of `packages.rb` (`PackageV1Adapter`, `PackageV2Adapter`,
//! `PackageVersionV1Adapter`, `PackageVersionV2Adapter`).
//!
//! Paths are the legacy internal ones: `/user/packages...` (the
//! authenticated user), `/user/{user_id}/packages...` and
//! `/organizations/{organization_id}/packages...`. Mount with
//! `.merge(gitvault_api_packages::routes::<B>().with_state(backend))`.
//!
//! Legacy routes each request to the repository-backed registry or to the
//! registry metadata service by package type and migration state. Here
//! both live in one store; each package's
//! [`gitvault_packages::package::AccessModel`] picks the rules, and
//! [`PackagesSettings::granular_types`] picks the listing behaviour per
//! type (the legacy v2 listing for migrated types and containers).

mod handlers;
pub mod json;
pub mod memory;
mod query;

/// The domain crate, for embedders that name its store types.
pub use gitvault_packages;

use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_packages::ecosystem::PackageType;
use gitvault_packages::ports::{Owners, PackageCredentials, PackageRoles, PackageStore};
use gitvault_packages::{OwnerId, RepoId, UnixTime};

/// Deployment settings for the packages endpoints.
#[derive(Clone, Debug)]
pub struct PackagesSettings {
    /// False on an enterprise server whose registry is off
    /// (`GitVault.enterprise? && !GitVault.registry_enabled_for_enterprise?`):
    /// every endpoint answers the 404 "GitVault Packages has not been enabled...".
    pub registry_enabled: bool,
    /// Base of `html_url` fields, such as `https://gitvault.com`.
    pub html_base: String,
    /// Types listed through the registry metadata path
    /// (`list_v2_packages`): `container`, plus
    /// `publicly_supported_migrated_types` (npm, NuGet and RubyGems on
    /// the hosted service, Maven behind `packages_maven_registry_v2`).
    pub granular_types: Vec<PackageType>,
}

impl PackagesSettings {
    /// The hosted-service defaults.
    pub fn hosted(html_base: impl Into<String>) -> Self {
        Self {
            registry_enabled: true,
            html_base: html_base.into(),
            granular_types: vec![PackageType::Container, PackageType::Npm, PackageType::Nuget, PackageType::Rubygems],
        }
    }
}

/// Lookups owned by other domains. JSON values are complete objects in the
/// legacy serializer's field order.
pub trait PackagesLookups: Send + Sync {
    /// `simple_user_hash` of the owner.
    fn simple_user(&self, owner: OwnerId) -> Option<String>;
    /// `simple_repository_hash` (serializer/repositories_dependency.rb).
    fn simple_repository(&self, repo: RepoId) -> Option<String>;
    /// The repository's license SPDX id (`repository.license&.spdx_id`),
    /// the license of repository-backed versions.
    fn repository_license(&self, repo: RepoId) -> Option<String>;
    /// The organization or user a GitVault App installation is installed on
    /// (`user.installation.target`): `/user/packages` acts on it for bots
    /// (`package_owner`, packages.rb:1525-1528).
    fn installation_target(&self, installation_id: u64) -> Option<OwnerId>;
}

/// Everything the packages endpoints need.
pub trait PackagesBackend: Send + Sync + 'static {
    /// Authentication, authorization (repository permissions) and the
    /// repository directory.
    type Api: gitvault_api::Backend;
    type Store: PackageStore;
    type Owners: Owners;
    type Roles: PackageRoles;
    type Credentials: PackageCredentials;
    type Lookups: PackagesLookups;

    fn api(&self) -> &Self::Api;
    fn store(&self) -> &Self::Store;
    fn owners(&self) -> &Self::Owners;
    fn roles(&self) -> &Self::Roles;
    fn credentials(&self) -> &Self::Credentials;
    fn lookups(&self) -> &Self::Lookups;
    fn settings(&self) -> &PackagesSettings;
    fn now(&self) -> UnixTime;
    /// A fresh random token for `deleted_<token>` names.
    fn new_token(&self) -> String;
}

/// Route scopes: the authenticated user, a user by id, an organization by id.
pub(crate) const ME: u8 = 0;
pub(crate) const USER: u8 = 1;
pub(crate) const ORG: u8 = 2;

fn scope_routes<B: PackagesBackend, const S: u8>(prefix: &str) -> Router<Arc<B>> {
    use handlers as h;
    let p = |s: &str| format!("{prefix}{s}");
    Router::new()
        // packages/list-packages-for-{authenticated-user,user,organization}
        .route(&p("/packages"), get(h::list::<B, S>))
        // packages/get-package-for-*, packages/delete-package-for-*
        .route(&p("/packages/{package_type}/{package}"), get(h::get::<B, S>).delete(h::delete::<B, S>))
        // packages/restore-package-for-*
        .route(&p("/packages/{package_type}/{package}/restore"), post(h::restore::<B, S>))
        // packages/get-all-package-versions-for-package-owned-by-*
        .route(&p("/packages/{package_type}/{package}/versions"), get(h::versions::<B, S>))
        // packages/get-package-version-for-*, packages/delete-package-version-for-*
        .route(
            &p("/packages/{package_type}/{package}/versions/{version_id}"),
            get(h::get_version::<B, S>).delete(h::delete_version::<B, S>),
        )
        // packages/restore-package-version-for-*
        .route(&p("/packages/{package_type}/{package}/versions/{version_id}/restore"), post(h::restore_version::<B, S>))
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: PackagesBackend>() -> Router<Arc<B>> {
    Router::new()
        .merge(scope_routes::<B, ME>("/user"))
        .merge(scope_routes::<B, USER>("/user/{user_id}"))
        .merge(scope_routes::<B, ORG>("/organizations/{organization_id}"))
}
