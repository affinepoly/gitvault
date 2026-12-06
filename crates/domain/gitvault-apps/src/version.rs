//! `IntegrationVersion`: the permissions and events an app requests.
//! Installations pin a version; a new version with more access must be
//! accepted by the target.
//!
//! Legacy: packages/apps/app/models/integration_version.rb,
//! integration_installation/permissions.rb:301-333 (`can_auto_upgrade`).

use crate::events::{self, EventError};
use crate::integration::{AccountKind, IntegrationId};
use crate::permissions::{self, PermissionError, Permissions, PermissionsDiff, ResourceGroup};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationVersion {
    pub integration_id: IntegrationId,
    /// Monotonic per integration (`set_number!`).
    pub number: u32,
    /// `default_permissions` (integration_version.rb:93-95).
    pub permissions: Permissions,
    /// `default_events` without integrator events.
    pub events: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionError {
    Permission(PermissionError),
    Event(EventError),
}

impl IntegrationVersion {
    /// Permission and event validations (integration_version.rb:68-72 and
    /// default_integration_permission.rb:138-145). Single-file, content
    /// reference and preview validations are not ported.
    pub fn validate(&self) -> Vec<VersionError> {
        let mut out: Vec<VersionError> =
            permissions::validate(&self.permissions).into_iter().map(VersionError::Permission).collect();
        out.extend(events::validate_events(&self.events, &self.permissions).into_iter().map(VersionError::Event));
        out
    }
}

/// Why an installation cannot move to a new version without the target
/// accepting it (`can_auto_upgrade` reasons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoUpgradeDenied {
    IncorrectVersion,
    PermissionsAdded,
    PermissionsUpgraded,
}

/// `IntegrationInstallation::Permissions#can_auto_upgrade`
/// (integration_installation/permissions.rb:301-333). `privileged` is
/// `Apps::Privileged.capable?(:auto_upgrade_permissions)` or the enterprise
/// owned-target shortcut (permissions.rb:306-311). Single-file and content
/// reference diffs are not modelled.
///
/// Only resources that apply to the target count: repository resources for
/// users, repository and organization resources for orgs, business
/// resources for enterprises.
pub fn can_auto_upgrade(
    current: &IntegrationVersion,
    new: &IntegrationVersion,
    target: AccountKind,
    privileged: bool,
) -> Result<(), AutoUpgradeDenied> {
    if new.integration_id != current.integration_id {
        return Err(AutoUpgradeDenied::IncorrectVersion);
    }
    if new.permissions.is_empty() || privileged {
        return Ok(());
    }
    let groups: &[ResourceGroup] = match target {
        AccountKind::Business => &[ResourceGroup::Business],
        AccountKind::Organization => &[ResourceGroup::Repository, ResourceGroup::Organization],
        AccountKind::User => &[ResourceGroup::Repository],
    };
    let relevant = |p: &Permissions| {
        p.keys().any(|r| permissions::group_of(r).is_some_and(|g| groups.contains(&g)))
    };
    let diff = PermissionsDiff::new(&current.permissions, &new.permissions);
    if relevant(&diff.added) {
        return Err(AutoUpgradeDenied::PermissionsAdded);
    }
    if relevant(&diff.upgraded) {
        return Err(AutoUpgradeDenied::PermissionsUpgraded);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Level;

    fn v(n: u32, perms: &[(&str, Level)]) -> IntegrationVersion {
        IntegrationVersion {
            integration_id: IntegrationId(1),
            number: n,
            permissions: perms.iter().map(|(r, l)| (r.to_string(), *l)).collect(),
            events: vec![],
        }
    }

    #[test]
    fn auto_upgrade() {
        let cur = v(1, &[("contents", Level::Read)]);
        assert_eq!(
            can_auto_upgrade(&cur, &v(2, &[("contents", Level::Write)]), AccountKind::User, false),
            Err(AutoUpgradeDenied::PermissionsUpgraded)
        );
        assert_eq!(
            can_auto_upgrade(&cur, &v(2, &[("contents", Level::Read), ("issues", Level::Read)]), AccountKind::User, false),
            Err(AutoUpgradeDenied::PermissionsAdded)
        );
        // Organization resources do not matter for a user target.
        assert!(can_auto_upgrade(&cur, &v(2, &[("contents", Level::Read), ("members", Level::Read)]), AccountKind::User, false).is_ok());
        assert_eq!(
            can_auto_upgrade(&cur, &v(2, &[("contents", Level::Read), ("members", Level::Read)]), AccountKind::Organization, false),
            Err(AutoUpgradeDenied::PermissionsAdded)
        );
        // Removing or downgrading is fine; so is an empty version.
        assert!(can_auto_upgrade(&cur, &v(2, &[]), AccountKind::User, false).is_ok());
        assert!(can_auto_upgrade(&cur, &v(2, &[("contents", Level::Write)]), AccountKind::User, true).is_ok());
    }
}
