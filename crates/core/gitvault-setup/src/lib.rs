//! Idempotent first-run bootstrap, ported from legacy `script/setup`,
//! `lib/tasks/setup.rake` and `db/seeds.rb`.
//!
//! Each step is a function over ports, so the same code runs against the
//! in-memory stores and the MySQL adapters. Every step reports
//! created/updated/unchanged/skipped, and a second [`run_setup`] reports no
//! change.
//!
//! - [`migrate`]: schema migrations in `depends_on` order; destructive reset
//!   behind [`env::ResetAuthorization`] (legacy `db:protect`).
//! - [`ensure_storage_root`]: the repository storage root (legacy `repos:setup`).
//! - [`accounts`]: ghost, staff actor, initial admins, trusted OAuth-apps owner.
//! - [`apps`]: built-in OAuth apps (GitVault CLI; Gist when configured).
//! - [`roles`] + [`system_roles`]: preset role reconciliation.
//! - [`billing`]: billing product ids.
//! - [`dev`]: the development seed, behind [`env::DevAuthorization`].
//! - [`memory`]: in-memory adapters for the setup-local ports; [`mysql`]: MySQL ones.

pub mod accounts;
pub mod apps;
pub mod billing;
pub mod dev;
pub mod env;
pub mod memory;
pub mod migrate;
pub mod mysql;
pub mod outcome;
pub mod roles;
pub mod system_roles;

use std::path::{Path, PathBuf};

use gitvault_orgs::OrgStore;
use gitvault_users::{Timestamp, UserStore};

pub use accounts::{InitialAdmin, OrgAccountCreator, UserRowThenOrg};
pub use apps::{GistConfig, OauthAppStore};
pub use billing::ProductUuidStore;
pub use env::{DeploymentMode, DevAuthorization, Environment, ResetAuthorization};
pub use migrate::MigrationStore;
pub use outcome::{Outcome, SetupError, StepReport};
pub use roles::RoleStore;

/// What setup needs to know. Built by the caller (the admin CLI reads it from
/// the environment).
#[derive(Clone, Debug)]
pub struct SetupConfig {
    pub environment: Environment,
    pub mode: DeploymentMode,
    pub storage_root: PathBuf,
    /// Create the staff actor (`guard_audit_log_staff_actor?`).
    pub staff_user: bool,
    pub initial_admins: Vec<InitialAdmin>,
    pub gist: Option<GistConfig>,
    pub now: Timestamp,
}

/// The stores setup writes to.
pub struct Ports<'a, U, O, C, A, R, B> {
    pub users: &'a U,
    pub orgs: &'a O,
    pub org_creator: &'a C,
    pub apps: &'a A,
    pub roles: &'a R,
    /// `None` when the backend has no product table (MySQL: not in `schemas/`).
    pub products: Option<&'a B>,
}

/// Legacy `repos:setup` (lib/tasks/setup.rake:6) prepares repository
/// storage. This only creates the root directory; it never deletes.
pub fn ensure_storage_root(root: &Path) -> Result<StepReport, SetupError> {
    if root.is_dir() {
        return Ok(StepReport::new("storage root", Outcome::Unchanged, root.display().to_string()));
    }
    if root.exists() {
        return Err(SetupError::Conflict(format!("{} exists and is not a directory", root.display())));
    }
    std::fs::create_dir_all(root)?;
    Ok(StepReport::new("storage root", Outcome::Created, root.display().to_string()))
}

/// Every non-schema step, in legacy order (setup.rake:5-11, db/seeds.rb).
pub async fn run_setup<U, O, C, A, R, B>(
    ports: &Ports<'_, U, O, C, A, R, B>,
    config: &SetupConfig,
) -> Result<Vec<StepReport>, SetupError>
where
    U: UserStore + Sync,
    O: OrgStore + Sync,
    C: OrgAccountCreator,
    A: OauthAppStore,
    R: RoleStore,
    B: ProductUuidStore,
{
    let mut reports = vec![ensure_storage_root(&config.storage_root)?];

    // db:add_initial_admins runs before db:ghost in legacy (setup.rake:9),
    // but it adds org owners; site admins do not depend on the ghost either way.
    let policy = accounts::AdminPolicy::new(config.mode, config.now);
    let (ghost, r) = accounts::ensure_ghost(ports.users).await?;
    reports.push(r);
    reports.push(accounts::ensure_staff_user(ports.users, config.staff_user).await?);
    for admin in &config.initial_admins {
        reports.push(accounts::ensure_admin(ports.users, &policy, admin).await?);
    }
    let (org_id, r) =
        accounts::ensure_trusted_org(ports.users, ports.orgs, ports.org_creator, config.mode, ghost.id).await?;
    reports.push(r);

    reports.push(apps::ensure_cli_app(ports.apps, org_id).await?);
    reports.push(apps::ensure_gist_app(ports.apps, org_id, ghost.id.0, config.gist.as_ref()).await?);

    reports.push(roles::reconcile(ports.roles, system_roles::SYSTEM_ROLES, system_roles::OUT_OF_SCOPE_ROLES).await?);

    if config.environment.is_production() {
        reports.push(StepReport::new(
            "billing product ids",
            Outcome::Skipped("legacy seeds them in development only (db/seeds.rb:7-13)"),
            "",
        ));
    } else if let Some(products) = ports.products {
        reports.push(billing::ensure_products(products).await?);
    } else {
        reports.push(StepReport::new(
            "billing product ids",
            Outcome::Skipped("this backend has no billing_product_uuids table"),
            "",
        ));
    }
    Ok(reports)
}

/// The current time as a [`Timestamp`].
pub fn now() -> Timestamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Timestamp(secs)
}
