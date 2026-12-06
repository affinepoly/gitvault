//! `IntegrationInstallation`: an app installed on a user, organization or
//! enterprise.
//!
//! Legacy: packages/apps/app/models/integration_installation.rb and
//! programmatic_actor/permission_grantable.rb (repository selection).

use std::collections::BTreeSet;

use gitvault_core::RepoId;

use crate::integration::{Account, AccountKind, IntegrationId};
use crate::version::{can_auto_upgrade, AutoUpgradeDenied, IntegrationVersion};
use crate::permissions::Permissions;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstallationId(pub u64);

/// `REPO_SELECTION_ALL = "all"`, `REPO_SELECTION_SELECTED = "selected"`
/// (permission_grantable.rb:9-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositorySelection {
    /// Every repository the target owns, now and in the future.
    All,
    /// Only these repositories.
    Selected(BTreeSet<RepoId>),
}

impl RepositorySelection {
    pub fn as_str(&self) -> &'static str {
        match self {
            RepositorySelection::All => "all",
            RepositorySelection::Selected(_) => "selected",
        }
    }
}

/// Who suspended an installation (integration_installation.rb:852-877).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suspender {
    /// The app itself (its bot): `integrator_suspended`.
    Integrator,
    /// A user of the target: `user_suspended_by`.
    User(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub id: InstallationId,
    pub integration_id: IntegrationId,
    /// One installation per (integration, target) (integration_installation.rb:92).
    pub target: Account,
    pub repository_selection: RepositorySelection,
    /// The accepted version (`integration_version_number`).
    pub version_number: u32,
    /// Permissions granted by the accepted version.
    pub permissions: Permissions,
    pub events: Vec<String>,
    /// Unix seconds.
    pub integrator_suspended_at: Option<i64>,
    pub user_suspended: Option<(u64, i64)>,
}

impl Installation {
    /// A new installation that has accepted `version`.
    pub fn new(
        id: InstallationId,
        target: Account,
        repository_selection: RepositorySelection,
        version: &IntegrationVersion,
    ) -> Self {
        Installation {
            id,
            integration_id: version.integration_id,
            target,
            repository_selection,
            version_number: version.number,
            permissions: version.permissions.clone(),
            events: version.events.clone(),
            integrator_suspended_at: None,
            user_suspended: None,
        }
    }

    /// `suspended?` = integrator or user suspended (integration_installation.rb:803-805).
    pub fn suspended(&self) -> bool {
        self.integrator_suspended_at.is_some() || self.user_suspended.is_some()
    }

    /// The latest suspension time (integration_installation.rb:819-828).
    pub fn suspended_at(&self) -> Option<i64> {
        match (self.integrator_suspended_at, self.user_suspended.map(|(_, at)| at)) {
            (None, None) => None,
            (Some(a), None) | (None, Some(a)) => Some(a),
            (Some(i), Some(u)) => Some(i.max(u)),
        }
    }

    /// The latest suspender; ties go to the user, as `>` in legacy
    /// (integration_installation.rb:833-842).
    pub fn suspended_by(&self) -> Option<Suspender> {
        match (self.integrator_suspended_at, self.user_suspended) {
            (None, None) => None,
            (Some(_), None) => Some(Suspender::Integrator),
            (None, Some((u, _))) => Some(Suspender::User(u)),
            (Some(i), Some((u, at))) => Some(if i > at { Suspender::Integrator } else { Suspender::User(u) }),
        }
    }

    pub fn suspend(&mut self, by: Suspender, now: i64) {
        match by {
            Suspender::Integrator => self.integrator_suspended_at = Some(now),
            Suspender::User(u) => self.user_suspended = Some((u, now)),
        }
    }

    /// Clears only the suspension of the given kind (integration_installation.rb:880-892).
    pub fn unsuspend(&mut self, by: Suspender) {
        match by {
            Suspender::Integrator => self.integrator_suspended_at = None,
            Suspender::User(_) => self.user_suspended = None,
        }
    }

    /// `outdated?`: a newer version exists (integration_installation.rb:218-221).
    pub fn outdated(&self, latest_version: u32) -> bool {
        self.version_number < latest_version
    }

    /// The target accepts `version` (`update_version`). The caller checks
    /// that the editor may manage the installation.
    pub fn accept_version(&mut self, version: &IntegrationVersion) -> Result<(), AutoUpgradeDenied> {
        if version.integration_id != self.integration_id {
            return Err(AutoUpgradeDenied::IncorrectVersion);
        }
        self.version_number = version.number;
        self.permissions = version.permissions.clone();
        self.events = version.events.clone();
        Ok(())
    }

    /// `auto_update_version`: applies `new` only if it needs no acceptance.
    pub fn auto_upgrade(
        &mut self,
        current: &IntegrationVersion,
        new: &IntegrationVersion,
        privileged: bool,
    ) -> Result<(), AutoUpgradeDenied> {
        can_auto_upgrade(current, new, self.target.kind, privileged)?;
        self.accept_version(new)
    }

    /// Does the installation reach `repo`, owned by `repo_owner`? `All`
    /// covers the target's own repositories; enterprise installations reach
    /// no repositories directly.
    pub fn covers_repository(&self, repo: RepoId, repo_owner: Account) -> bool {
        if self.target.kind == AccountKind::Business {
            return false;
        }
        match &self.repository_selection {
            RepositorySelection::All => repo_owner == self.target,
            RepositorySelection::Selected(ids) => ids.contains(&repo),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Level;

    fn version(n: u32, perms: &[(&str, Level)]) -> IntegrationVersion {
        IntegrationVersion {
            integration_id: IntegrationId(1),
            number: n,
            permissions: perms.iter().map(|(r, l)| (r.to_string(), *l)).collect(),
            events: vec![],
        }
    }

    #[test]
    fn suspension() {
        let v = version(1, &[]);
        let mut i = Installation::new(InstallationId(1), Account::org(2), RepositorySelection::All, &v);
        assert!(!i.suspended());
        i.suspend(Suspender::Integrator, 10);
        i.suspend(Suspender::User(7), 20);
        assert_eq!(i.suspended_at(), Some(20));
        assert_eq!(i.suspended_by(), Some(Suspender::User(7)));
        i.unsuspend(Suspender::User(7));
        assert!(i.suspended());
        assert_eq!(i.suspended_by(), Some(Suspender::Integrator));
        i.unsuspend(Suspender::Integrator);
        assert!(!i.suspended());
    }

    #[test]
    fn versions() {
        let v1 = version(1, &[("contents", Level::Read)]);
        let v2 = version(2, &[("contents", Level::Write)]);
        let mut i = Installation::new(InstallationId(1), Account::user(2), RepositorySelection::All, &v1);
        assert!(i.outdated(2));
        assert_eq!(i.auto_upgrade(&v1, &v2, false), Err(AutoUpgradeDenied::PermissionsUpgraded));
        assert_eq!(i.version_number, 1);
        i.accept_version(&v2).unwrap();
        assert_eq!((i.version_number, i.permissions.get("contents")), (2, Some(&Level::Write)));
        assert!(!i.outdated(2));
    }

    #[test]
    fn coverage() {
        let v = version(1, &[]);
        let r1 = RepoId::new(1).unwrap();
        let r2 = RepoId::new(2).unwrap();
        let all = Installation::new(InstallationId(1), Account::org(2), RepositorySelection::All, &v);
        assert!(all.covers_repository(r1, Account::org(2)));
        assert!(!all.covers_repository(r1, Account::org(3)));
        let sel = Installation::new(
            InstallationId(1),
            Account::org(2),
            RepositorySelection::Selected([r1].into()),
            &v,
        );
        assert!(sel.covers_repository(r1, Account::org(2)));
        assert!(!sel.covers_repository(r2, Account::org(2)));
    }
}
