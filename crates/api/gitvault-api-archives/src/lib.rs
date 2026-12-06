//! Archive downloads, readme and license endpoints.
//!
//! Ported from `app/api/repository_contents.rb`:
//! - repos/download-tarball-archive and repos/download-zipball-archive
//!   (`:342-363`, `codeload` at `:419`, `branch_to_archive` at `:441`): a 302
//!   to codeload, signed with a short-lived token when the repository is not
//!   public (`ArchiveCommand#codeload_url`, `archive_command.rb:95`);
//! - repos/get-readme and repos/get-readme-in-directory (`:17-71`);
//! - licenses/get-for-repo (`:73-100`, `license_content_hash` in
//!   `app/api/serializer/licenses_dependency.rb:40`).
//!
//! Codeload is a separate service in legacy and is not in the source tree.
//! [`codeload_routes`] is a local stand-in that serves the `legacy.tar.gz`
//! and `legacy.zip` URLs the redirect points at, building the archive with
//! `git archive` ([`git::GitArchiver`]) under the names
//! `LegacyArchiveCommand` computes.
//!
//! API paths are the legacy internal ones (`/repositories/{id}/...`). Mount
//! with `.merge(gitvault_api_archives::routes::<B>().with_state(backend))`;
//! mount [`codeload_routes`] on the codeload host.

pub mod archive;
pub mod git;
mod handlers;
pub mod memory;
pub mod preferred;

use std::future::Future;
use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_api::git_objects::ObjectsBackend;
use gitvault_core::auth::Principal;
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::Oid;

use archive::ArchiveFormat;

/// Builds archives and names them. Implemented by [`git::GitArchiver`].
pub trait ArchiveGenerator: Send + Sync {
    /// `git archive --format=<format> --prefix=<prefix>/ <commit>`.
    fn archive<'a>(
        &'a self,
        repo: RepoId,
        format: ArchiveFormat,
        prefix: &'a str,
        commit: &'a Oid,
    ) -> impl Future<Output = Result<Vec<u8>, GitError>> + Send + 'a;

    /// `recent_tag_name` (`legacy_archive_command.rb:32`): the nearest tag
    /// description, `None` when there is none.
    fn describe<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a str,
        abbrev: usize,
    ) -> impl Future<Output = Result<Option<String>, GitError>> + Send + 'a;
}

/// What a signed archive token was issued to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenGrant {
    /// The caller the token acts for; codeload re-checks its read access.
    pub principal: Principal,
    /// `data: { installation_id: }` for a bot with an installation
    /// (`archive_command.rb:102`).
    pub installation_id: Option<u64>,
}

/// `User#signed_auth_token` / `GitVault::Authentication::SignedAuthToken`
/// (`packages/apps/app/models/user/remote_authentication_dependency.rb:120`).
pub trait ArchiveTokens: Send + Sync {
    /// A token for `scope`, valid until `expires_at` (Unix seconds).
    fn issue<'a>(
        &'a self,
        grant: TokenGrant,
        scope: &'a str,
        expires_at: i64,
    ) -> impl Future<Output = Result<String, StorageError>> + Send + 'a;

    /// The grant behind a token, when it is valid for `scope` at `now`.
    fn verify<'a>(
        &'a self,
        token: &'a str,
        scope: &'a str,
        now: i64,
    ) -> impl Future<Output = Result<Option<TokenGrant>, StorageError>> + Send + 'a;
}

/// Repository facts these endpoints need beyond `RepoDirectory`.
pub trait RepoCatalog: Send + Sync {
    /// `Repository#public?`.
    fn is_public(&self, repo: RepoId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Codeload addresses repositories by `owner/name`
    /// (`name_with_owner_for_archive`, `repository.rb:1189`).
    fn find_by_name<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> impl Future<Output = Result<Option<RepoInfo>, StorageError>> + Send + 'a;

    /// `Repository#branch_rename_for(old_name:)`: the branch's new name.
    fn branch_rename<'a>(
        &'a self,
        repo: RepoId,
        old_name: &'a str,
    ) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;

    /// `User#spammy?` for the caller (`archive_command.rb:97`).
    fn is_spammy(&self, user_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// A license as `license_hash` shows it (`licenses_dependency.rb:13-24`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct License {
    pub key: String,
    pub name: String,
    pub spdx_id: String,
    /// `pseudo_license?` (`other`, `no-license`): no `url`.
    pub pseudo_license: bool,
    pub node_id: String,
}

/// `repository_licenses` and `RepositoryLicense.detect_license`.
pub trait LicenseStore: Send + Sync {
    /// `Repository#license`: the license detected on the default branch.
    fn repository_license(&self, repo: RepoId) -> impl Future<Output = Result<Option<License>, StorageError>> + Send + '_;

    /// `License.find(RepositoryLicense.detect_license(repo, ref))`.
    fn detect<'a>(
        &'a self,
        repo: RepoId,
        git_ref: &'a str,
    ) -> impl Future<Output = Result<Option<License>, StorageError>> + Send + 'a;
}

/// `format_readme` (`BlobMarkupHelper`): the markup pipeline. Returns HTML.
pub trait MarkupRenderer: Send + Sync {
    fn render<'a>(&'a self, path: &'a str, data: &'a [u8]) -> impl Future<Output = String> + Send + 'a;
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct ArchiveSettings {
    /// `GitVault.urls.codeload_url` (`lib/github/url_builder.rb:43`).
    pub codeload_base: String,
    /// `GitVault.private_mode_enabled?`: every authenticated link is signed.
    pub private_mode: bool,
}

impl Default for ArchiveSettings {
    fn default() -> Self {
        Self { codeload_base: "https://codeload.gitvault.com".into(), private_mode: false }
    }
}

/// What the handlers need: the object-reading API backend and the ports.
pub trait ArchivesBackend: Send + Sync + 'static {
    type Api: ObjectsBackend;
    type Archiver: ArchiveGenerator;
    type Tokens: ArchiveTokens;
    type Repos: RepoCatalog;
    type Licenses: LicenseStore;
    type Markup: MarkupRenderer;

    fn api(&self) -> &Self::Api;
    fn archiver(&self) -> &Self::Archiver;
    fn tokens(&self) -> &Self::Tokens;
    fn repos(&self) -> &Self::Repos;
    fn licenses(&self) -> &Self::Licenses;
    fn markup(&self) -> &Self::Markup;
    fn settings(&self) -> &ArchiveSettings;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The API routes. Legacy operation ids in comments.
pub fn routes<B: ArchivesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // repos/download-tarball-archive (`tarball(?:/(.*))?`)
        .route("/repositories/{id}/tarball", get(tarball_default::<B>))
        .route("/repositories/{id}/tarball/", get(tarball_default::<B>))
        .route("/repositories/{id}/tarball/{*rev}", get(tarball::<B>))
        // repos/download-zipball-archive
        .route("/repositories/{id}/zipball", get(zipball_default::<B>))
        .route("/repositories/{id}/zipball/", get(zipball_default::<B>))
        .route("/repositories/{id}/zipball/{*rev}", get(zipball::<B>))
        // repos/get-readme, repos/get-readme-in-directory
        .route("/repositories/{id}/readme", get(readme_root::<B>))
        .route("/repositories/{id}/readme/", get(readme_root::<B>))
        .route("/repositories/{id}/readme/{*dir}", get(readme_dir::<B>))
        // licenses/get-for-repo
        .route("/repositories/{id}/license", get(license::<B>))
}

/// The local codeload endpoints the archive links point at.
pub fn codeload_routes<B: ArchivesBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        .route("/{owner}/{name}/legacy.tar.gz/{*commitish}", get(codeload_tar::<B>))
        .route("/{owner}/{name}/legacy.zip/{*commitish}", get(codeload_zip::<B>))
}
