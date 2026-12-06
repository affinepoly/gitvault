//! GitHub-style apps and their installations (unit 3d).
//!
//! Ported from legacy packages/apps (the `Integration` and
//! `IntegrationInstallation` models, scoped installations),
//! app/api/integration_assertion.rb (app JWT) and app/api/integrations.rb
//! (installation access tokens).
//!
//! - `permissions`: `Level`, the resource catalogue and level rules, diffs.
//! - `events`: supported events and the resource each needs.
//! - `integration`: the app, visibility, slug and name rules, `installable_on`.
//! - `version`: `IntegrationVersion` and the auto-upgrade rule.
//! - `installation`: targets, repository selection, suspension, versions.
//! - `jwt`: app JWT verification, legacy semantics exactly.
//! - `token`: `ghs_` tokens and downscoping.
//! - `authz`: installation permissions to repository actions.
//! - `ports`, `memory`, `service`.
//!
//! Not ported (see the unit report): enterprise-managed-user checks,
//! feature-flagged and internal events, workflow-run, codespace,
//! pull-request, protected-branch and package resources, single files,
//! content references, store-scoped tokens, the scoped-installation cache,
//! stateless tokens, rate limits, webhooks on install/suspend.

pub mod authz;
pub mod events;
pub mod installation;
pub mod integration;
pub mod jwt;
pub mod memory;
pub mod permissions;
pub mod ports;
pub mod service;
pub mod token;
pub mod version;

pub use installation::{Installation, InstallationId, RepositorySelection, Suspender};
pub use integration::{Account, AccountKind, AppState, Integration, IntegrationId, Visibility};
pub use jwt::JwtError;
pub use permissions::{Level, Permissions};
pub use service::AppService;
pub use token::{AccessGrant, InstallationToken, TokenError};
pub use version::IntegrationVersion;
