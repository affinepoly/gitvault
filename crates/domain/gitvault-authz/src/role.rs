//! Repository roles and their ranking.
//!
//! Legacy: `Ability::ACTION_RANKING` (packages/app_security/app/models/ability.rb:30-37),
//! system roles in config/system_roles.yml (read:3, write:12, admin:69,
//! triage:159 base read, triage_plus:190 base triage, maintain:234 base write).

use std::collections::BTreeSet;

/// The three stored ability actions (`enum :action, { read: 0, write: 1, admin: 2 }`,
/// ability.rb:51). Every role collapses to one of these for coarse checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AbilityAction {
    Read,
    Write,
    Admin,
}

/// Preset repository roles, ordered by `ACTION_RANKING` (ability.rb:30-37).
/// The derived `Ord` matches the ranking: read 0 < triage 0.5 < triage_plus 0.75
/// < write 1 < maintain 1.5 < admin 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RepoRole {
    Read,
    Triage,
    TriagePlus,
    Write,
    Maintain,
    Admin,
}

impl RepoRole {
    /// The ability action a role carries. Triage roles are read-level and
    /// maintain is write-level (system_roles.yml `base:` keys at :159, :190, :234;
    /// `NEXT_HIGVEST_ABILITY_FOR_ROLE`, ability.rb:40-44, says the next step up
    /// from triage is write and from maintain is admin).
    pub fn ability_action(self) -> AbilityAction {
        match self {
            Self::Read | Self::Triage | Self::TriagePlus => AbilityAction::Read,
            Self::Write | Self::Maintain => AbilityAction::Write,
            Self::Admin => AbilityAction::Admin,
        }
    }

    pub fn from_action(a: AbilityAction) -> Self {
        match a {
            AbilityAction::Read => Self::Read,
            AbilityAction::Write => Self::Write,
            AbilityAction::Admin => Self::Admin,
        }
    }

    /// Whether this preset role carries the `bypass_branch_protection`
    /// fine-grained permission. Only `admin` does (system_roles.yml:125);
    /// `maintain` gets `push_protected_branch` (:263) but not bypass.
    pub fn bypasses_branch_protection(self) -> bool {
        self == Self::Admin
    }

    /// Valid bases for a custom role: `VALID_REPO_BASE_ROLES = %w(read triage write maintain)`
    /// (packages/app_security/app/models/role.rb:144, validated at :951-956).
    pub fn valid_custom_base(self) -> bool {
        self != Self::Admin
    }
}

/// Fine-grained permission granted to a custom role on top of its base.
pub const FGP_BYPASS_BRANCH_PROTECTION: &str = "bypass_branch_protection";

/// An organization-owned custom repository role (legacy `RepositoryRole`,
/// packages/app_security/app/models/repository_role.rb; `custom_roles_for_org`, :8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomRole {
    pub id: u64,
    pub org: u64,
    pub base: RepoRole,
    /// Extra fine-grained permissions (names from system_roles.yml).
    pub permissions: BTreeSet<String>,
}

/// What a grant confers: a preset role or a custom role id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoleRef {
    Preset(RepoRole),
    Custom(u64),
}
