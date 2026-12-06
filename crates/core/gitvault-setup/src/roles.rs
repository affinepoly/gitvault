//! System (preset) role reconciliation, ported from
//! `Permissions::SystemRoles#reconcile` (packages/app_security/app/models/permissions/system_roles.rb:26-50),
//! which db/seeds.rb:185 calls with `purge: true`.
//!
//! Order as legacy: roles (add missing, purge extra), base roles, target
//! types, then role permissions (add missing, purge extra). Changing a target
//! type that is already set is an error (system_roles.rb:103-117).
//!
//! Differences from legacy:
//! - Roles named in [`crate::system_roles::OUT_OF_SCOPE_ROLES`] are neither
//!   created nor purged, so a legacy database keeps its Copilot/Codespaces
//!   roles and their `user_roles`.
//! - Legacy checks each permission against the fine-grained permission
//!   definitions (system_roles.rb:146-149); those definitions are not ported,
//!   so the check is skipped.
//! - Legacy runs the whole reconcile in one transaction (system_roles.rb:40);
//!   here each port call is its own write. A failed run is safe to repeat.

use std::collections::BTreeSet;
use std::future::Future;

use gitvault_core::StorageError;

use crate::outcome::{Outcome, SetupError, StepReport};

/// A role as configured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleDef {
    pub name: &'static str,
    pub base: Option<&'static str>,
    pub target_type: Option<&'static str>,
    pub permissions: &'static [&'static str],
}

/// A preset role row (`roles` with no owner, `Role.presets`) and its
/// `role_permissions.action` values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetRole {
    pub id: u64,
    pub name: String,
    pub base_role_id: Option<u64>,
    pub target_type: Option<String>,
    pub permissions: Vec<String>,
}

pub trait RoleStore: Send + Sync {
    fn preset_roles(&self) -> impl Future<Output = Result<Vec<PresetRole>, StorageError>> + Send + '_;
    fn create_role<'a>(&'a self, name: &'a str) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a;
    /// Deletes the role and its permissions.
    fn delete_role(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    fn set_base_role(&self, id: u64, base: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    fn set_target_type<'a>(&'a self, id: u64, target_type: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
    fn add_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
    fn remove_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

#[derive(Default)]
struct Counts {
    roles_added: usize,
    roles_removed: usize,
    bases: usize,
    targets: usize,
    perms_added: usize,
    perms_removed: usize,
}

/// Reconciles preset roles with `defs`, purging what is not configured
/// (except names in `ignore`).
pub async fn reconcile<R: RoleStore>(store: &R, defs: &[RoleDef], ignore: &[&str]) -> Result<StepReport, SetupError> {
    let mut c = Counts::default();
    let configured: BTreeSet<&str> = defs.iter().map(|d| d.name).collect();

    // reconcile_roles (system_roles.rb:56-70).
    for role in store.preset_roles().await? {
        if !configured.contains(role.name.as_str()) && !ignore.contains(&role.name.as_str()) {
            store.delete_role(role.id).await?;
            c.roles_removed += 1;
        }
    }
    let have: BTreeSet<String> = store.preset_roles().await?.into_iter().map(|r| r.name).collect();
    for d in defs {
        if !have.contains(d.name) {
            store.create_role(d.name).await?;
            c.roles_added += 1;
        }
    }

    let roles = store.preset_roles().await?;
    let id_of = |name: &str| roles.iter().find(|r| r.name == name).map(|r| r.id);
    for role in &roles {
        let Some(def) = defs.iter().find(|d| d.name == role.name) else { continue };
        // reconcile_base_roles (system_roles.rb:74-96).
        let want = match def.base {
            None => None,
            Some(b) => Some(id_of(b).ok_or_else(|| {
                SetupError::Invalid(format!("role {} has unknown base role {b}", def.name))
            })?),
        };
        if role.base_role_id != want {
            store.set_base_role(role.id, want).await?;
            c.bases += 1;
        }
        // reconcile_role_target_types (system_roles.rb:103-117).
        if role.target_type.as_deref() != def.target_type {
            match (&role.target_type, def.target_type) {
                (None, Some(t)) => {
                    store.set_target_type(role.id, t).await?;
                    c.targets += 1;
                }
                (current, wanted) => {
                    return Err(SetupError::Conflict(format!(
                        "cannot change target type of role {} from {current:?} to {wanted:?}; \
                         target types cannot be changed once set",
                        role.name
                    )))
                }
            }
        }
        // add_missing_role_permissions / remove_extra_role_permissions
        // (system_roles.rb:131-196). An empty permission list in the
        // configuration purges every permission, as `nil` does in legacy.
        for p in def.permissions {
            if !role.permissions.iter().any(|x| x == p) {
                store.add_permission(role.id, p).await?;
                c.perms_added += 1;
            }
        }
        for p in &role.permissions {
            if !def.permissions.contains(&p.as_str()) {
                store.remove_permission(role.id, p).await?;
                c.perms_removed += 1;
            }
        }
    }

    let changed = c.roles_added + c.roles_removed + c.bases + c.targets + c.perms_added + c.perms_removed;
    let outcome = if changed == 0 {
        Outcome::Unchanged
    } else if c.roles_added == defs.len() {
        Outcome::Created
    } else {
        Outcome::Updated
    };
    Ok(StepReport::new(
        "system roles",
        outcome,
        format!(
            "{} roles; added {} roles, removed {}, base roles set {}, target types set {}, permissions added {}, removed {}",
            defs.len(),
            c.roles_added,
            c.roles_removed,
            c.bases,
            c.targets,
            c.perms_added,
            c.perms_removed
        ),
    ))
}
