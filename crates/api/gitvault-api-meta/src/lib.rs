//! Utility endpoints:
//!
//! - meta/root `GET /` (`app/api/root.rb:6-60`)
//! - emojis/get `GET /emojis` (`root.rb:62-75`)
//! - rate-limit/get `GET /rate_limit` (`root.rb:77-89`,
//!   `app/api/rate_limit_status.rb`, `serializer/rate_limit_dependency.rb`)
//! - meta/get `GET /meta` (`app/api/meta.rb:11-56`)
//! - meta/get-octocat `GET /octocat`, meta/get-zen `GET /zen`
//!   (`app/api/mona_lisa_octocat.rb`)
//! - meta/get-all-versions, meta/get-latest-version, meta/get-version
//!   `GET /versions[/latest|/{version}]` (`app/api/versions.rb`)
//! - gitignore/get-all-templates, gitignore/get-template
//!   `GET /gitignore/templates[/{key}]` (`app/api/gitignore_templates.rb`)
//! - licenses/get-all-commonly-used, licenses/get `GET /licenses[/{key}]`
//!   (`app/api/licenses.rb`, `serializer/licenses_dependency.rb`)
//! - codes-of-conduct/get-all-codes-of-conduct, codes-of-conduct/get-conduct-code
//!   `GET /codes_of_conduct[/{key}]` (`app/api/codes_of_conduct.rb`,
//!   `serializer/codes_of_conduct_dependency.rb`)
//! - markdown/render, markdown/render-raw `POST /markdown[/raw]`
//!   (`app/api/markdown.rb`)
//!
//! All are `control_access :public_site_information` / `:apps_audited` on a
//! public resource: anyone, signed in or not, may call them. Mount with
//! `.merge(gitvault_api_meta::routes::<B>().with_state(backend))`.

pub mod catalog;
mod gitignore_data;
pub mod handlers;
pub mod json;
pub mod markdown;
pub mod memory;
pub mod rate_limits;
pub mod settings;

use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_api::platform::{Platform, VersionDefinition};
use gitvault_api::shared::request::Authed;
use gitvault_api::ApiConfig;

pub use markdown::{IssueRef, MarkdownLookups, NoLookups};
pub use settings::{MetaSettings, SshPublicKeys};

/// Everything the meta endpoints need.
pub trait MetaBackend: Send + Sync + 'static {
    /// `api_base` and `docs_base`.
    fn api_config(&self) -> &ApiConfig;
    fn settings(&self) -> &MetaSettings;
    /// The platform state: rate-limit configuration and counters, clock and
    /// API versions. `/rate_limit` reads the same counters the platform
    /// layer charges.
    fn platform(&self) -> &Platform;
    /// `GitVault.api_version_definitions` with retirement dates.
    /// `ApiVersions` keeps its definitions private, so they are passed
    /// separately until it exposes them.
    fn version_definitions(&self) -> Vec<VersionDefinition>;
    /// An index below `n` (`ZEN_PHRASES.sample`).
    fn random_index(&self, n: usize) -> usize;
    /// `render_context` (`markdown.rb:168-175`): the canonical `owner/repo`
    /// when the repository exists and the caller may read its contents.
    fn markdown_repository(&self, authed: &Authed, nwo: &str) -> Option<String>;
    /// User and issue lookups for the `gfm` mode, as seen by the caller.
    fn markdown_lookups(&self, authed: &Authed) -> Box<dyn MarkdownLookups + '_>;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: MetaBackend>() -> Router<Arc<B>> {
    routes_without_markdown::<B>()
        // markdown/render
        .route("/markdown", post(handlers::markdown::<B>))
        // markdown/render-raw
        .route("/markdown/raw", post(handlers::markdown_raw::<B>))
}

/// [`routes`] without `POST /markdown` and `POST /markdown/raw`, for
/// assemblies that do not serve the renderer.
pub fn routes_without_markdown<B: MetaBackend>() -> Router<Arc<B>> {
    Router::new()
        // meta/root
        .route("/", get(handlers::root::<B>))
        // emojis/get
        .route("/emojis", get(handlers::emojis::<B>))
        // rate-limit/get (skip_rate_limit: true)
        .route("/rate_limit", get(handlers::rate_limit::<B>))
        // meta/get
        .route("/meta", get(handlers::meta::<B>))
        // meta/get-octocat
        .route("/octocat", get(handlers::octocat::<B>))
        // meta/get-zen
        .route("/zen", get(handlers::zen::<B>))
        // meta/get-all-versions
        .route("/versions", get(handlers::versions::<B>))
        // meta/get-latest-version
        .route("/versions/latest", get(handlers::latest_version::<B>))
        // meta/get-version
        .route("/versions/{version}", get(handlers::version::<B>))
        // gitignore/get-all-templates
        .route("/gitignore/templates", get(handlers::gitignore_templates::<B>))
        // gitignore/get-template
        .route("/gitignore/templates/{key}", get(handlers::gitignore_template::<B>))
        // licenses/get-all-commonly-used
        .route("/licenses", get(handlers::licenses::<B>))
        // licenses/get
        .route("/licenses/{key}", get(handlers::license::<B>))
        // codes-of-conduct/get-all-codes-of-conduct
        .route("/codes_of_conduct", get(handlers::codes_of_conduct::<B>))
        // codes-of-conduct/get-conduct-code
        .route("/codes_of_conduct/{key}", get(handlers::code_of_conduct::<B>))
}
