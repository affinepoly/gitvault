//! Legacy enum values and discriminators, each with its definition
//! (paths relative to `/work/decoded`), plus the pure decoders for them.

use gitvault_authz::{AbilityAction, RepoRole};
use gitvault_core::StorageError;
use gitvault_orgs::TeamPrivacy;
use gitvault_users::{AccountType, EmailRole, EmailState, ReservedLoginKind};

use crate::accounts::bad_data;

/// `enum :action, { read: 0, write: 1, admin: 2 }`
/// (packages/app_security/app/models/ability.rb:53).
pub mod action {
    pub const READ: u8 = 0;
    pub const WRITE: u8 = 1;
    pub const ADMIN: u8 = 2;
}

/// `enum :priority, { indirect: 0, direct: 1 }`
/// (packages/app_security/app/models/ability.rb:54).
pub mod priority {
    pub const INDIRECT: u8 = 0;
    pub const DIRECT: u8 = 1;
}

/// `enum :privacy, { secret: 0, closed: 1 }` (packages/orgs/app/models/team.rb:78).
pub mod privacy {
    pub const SECRET: i32 = 0;
    pub const CLOSED: i32 = 1;
}

/// `abilities.actor_type` / `subject_type` values. They are Ruby class names
/// (`Ability::Participant#ability_type`, packages/app_security/app/models/ability/participant.rb:36-38).
pub mod ability_type {
    pub const USER: &str = "User";
    pub const TEAM: &str = "Team";
    pub const ORGANIZATION: &str = "Organization";
    pub const REPOSITORY: &str = "Repository";
    pub const BUSINESS: &str = "Business";
    /// Org billing managers hold `write` on this subject
    /// (packages/billing/app/models/organization/billing_management.rb:14-16, `manager?` :57-59).
    pub const ORG_BILLING: &str = "Organization::BillingManagement";
    /// Enterprise billing managers hold `write` on this subject
    /// (packages/billing/app/models/business/billing_management.rb:16).
    pub const BUSINESS_BILLING: &str = "Business::BillingManagement";
}

/// `users.type` (STI) for organizations; `teams.type` for org teams.
pub const USERS_TYPE_ORGANIZATION: &str = "Organization";
pub const TEAMS_TYPE_TEAM: &str = "Team";

/// `Configurable::DefaultRepositoryPermission::KEY` (lib/configurable/default_repository_permission.rb:16).
pub const DEFAULT_REPOSITORY_PERMISSION_KEY: &str = "default_repository_permission";

/// `abilities.action` -> `AbilityAction`.
pub fn ability_action(v: u64) -> Result<AbilityAction, StorageError> {
    match v {
        v if v == action::READ as u64 => Ok(AbilityAction::Read),
        v if v == action::WRITE as u64 => Ok(AbilityAction::Write),
        v if v == action::ADMIN as u64 => Ok(AbilityAction::Admin),
        other => Err(bad_data(format!("abilities.action: unknown value {other}"))),
    }
}

pub fn action_value(a: AbilityAction) -> u8 {
    match a {
        AbilityAction::Read => action::READ,
        AbilityAction::Write => action::WRITE,
        AbilityAction::Admin => action::ADMIN,
    }
}

/// `teams.privacy` -> `TeamPrivacy`.
pub fn team_privacy(v: i32) -> Result<TeamPrivacy, StorageError> {
    match v {
        privacy::SECRET => Ok(TeamPrivacy::Secret),
        privacy::CLOSED => Ok(TeamPrivacy::Closed),
        other => Err(bad_data(format!("teams.privacy: unknown value {other}"))),
    }
}

pub fn privacy_value(p: TeamPrivacy) -> i32 {
    match p {
        TeamPrivacy::Secret => privacy::SECRET,
        TeamPrivacy::Closed => privacy::CLOSED,
    }
}

/// Preset repository role names: the `Ability::ACTION_RANKING` keys
/// (packages/app_security/app/models/ability.rb:30-37), which are also the
/// system role names in config/system_roles.yml.
pub fn preset_repo_role(name: &[u8]) -> Option<RepoRole> {
    Some(match name {
        b"read" => RepoRole::Read,
        b"triage" => RepoRole::Triage,
        b"triage_plus" => RepoRole::TriagePlus,
        b"write" => RepoRole::Write,
        b"maintain" => RepoRole::Maintain,
        b"admin" => RepoRole::Admin,
        _ => return None,
    })
}

/// `default_repository_permission` value -> base role. `none` is `None`
/// (`valid_values` = ability actions + `:none`,
/// lib/configurable/default_repository_permission.rb:18-20).
pub fn default_permission(value: &str) -> Result<Option<RepoRole>, StorageError> {
    match value {
        "none" => Ok(None),
        "read" => Ok(Some(RepoRole::Read)),
        "write" => Ok(Some(RepoRole::Write)),
        "admin" => Ok(Some(RepoRole::Admin)),
        other => Err(bad_data(format!("configuration_entries default_repository_permission: unknown value {other:?}"))),
    }
}

/// Parses a `teams.tree_path` (`Arvore::PathString`, lib/arvore/path_string.rb:6-15,
/// delimiter `/` at lib/arvore/node.rb:12): base-16 ids, root first, the team
/// itself last. Returns the ids root-first.
pub fn parse_tree_path(path: &[u8]) -> Result<Vec<u64>, StorageError> {
    let s = std::str::from_utf8(path).map_err(|_| bad_data("teams.tree_path is not UTF-8"))?;
    if s.is_empty() {
        return Ok(Vec::new());
    }
    s.split('/')
        .map(|seg| {
            // Ruby's String#hex accepts more, but legacy only ever writes `n.to_s(16)`.
            if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad_data(format!("teams.tree_path: bad segment {seg:?}")));
            }
            u64::from_str_radix(seg, 16).map_err(|_| bad_data(format!("teams.tree_path: bad segment {seg:?}")))
        })
        .collect()
}

/// The parent id from a team's `tree_path` (`PathString#parent_id`,
/// lib/arvore/path_string.rb:63-67). Checks that the last id is the team.
pub fn parent_from_tree_path(team: u64, path: Option<&[u8]>) -> Result<Option<u64>, StorageError> {
    let Some(path) = path else { return Ok(None) };
    let ids = parse_tree_path(path)?;
    match ids.as_slice() {
        [] => Ok(None),
        [.., last] if *last != team => {
            Err(bad_data(format!("teams.tree_path of team {team} ends in {last}")))
        }
        [.., parent, _] => Ok(Some(*parent)),
        [_] => Ok(None),
    }
}

/// Builds a `tree_path` from root-first ancestor ids and the team id
/// (`PathString#append`, lib/arvore/path_string.rb:31-36).
pub fn build_tree_path(ancestors_root_first: &[u64], team: u64) -> String {
    ancestors_root_first
        .iter()
        .chain(std::iter::once(&team))
        .map(|id| format!("{id:x}"))
        .collect::<Vec<_>>()
        .join("/")
}

/// `users.type` (STI) for every account type (see `gitvault_users::AccountType`):
/// `User` (packages/users/app/models/user.rb, column default `'User'`),
/// `Organization` (packages/orgs/app/models/organization.rb:13),
/// `Bot` (packages/apps/app/models/bot.rb:11),
/// `ProgrammaticAccessBot` (packages/programmatic_access/app/models/programmatic_access_bot.rb:4),
/// `Mannequin` (packages/import_export/app/models/mannequin.rb:12).
pub mod users_type {
    pub const USER: &str = "User";
    pub const ORGANIZATION: &str = "Organization";
    pub const BOT: &str = "Bot";
    pub const PROGRAMMATIC_ACCESS_BOT: &str = "ProgrammaticAccessBot";
    pub const MANNEQUIN: &str = "Mannequin";
}

/// `users.type` -> `AccountType`.
pub fn account_type(v: &str) -> Result<AccountType, StorageError> {
    Ok(match v {
        users_type::USER => AccountType::User,
        users_type::ORGANIZATION => AccountType::Organization,
        users_type::BOT => AccountType::Bot,
        users_type::PROGRAMMATIC_ACCESS_BOT => AccountType::ProgrammaticAccessBot,
        users_type::MANNEQUIN => AccountType::Mannequin,
        other => return Err(bad_data(format!("users.type: unknown value {other:?}"))),
    })
}

pub fn account_type_value(t: AccountType) -> &'static str {
    match t {
        AccountType::User => users_type::USER,
        AccountType::Organization => users_type::ORGANIZATION,
        AccountType::Bot => users_type::BOT,
        AccountType::ProgrammaticAccessBot => users_type::PROGRAMMATIC_ACCESS_BOT,
        AccountType::Mannequin => users_type::MANNEQUIN,
    }
}

/// `STAFF = "staff"` (packages/app_security/app/models/user/roles_dependency.rb:7);
/// `has_staff_role?` is `gh_role == STAFF` (:148-150).
pub const GH_ROLE_STAFF: &str = "staff";

/// `NON_ENTERPRISE_MANAGED_BUSINESS_ID = 0`
/// (packages/external_identities/app/models/user/enterprise_managed_dependency.rb:18);
/// any other `users.business_id` marks an EMU (:144-148).
pub const NON_ENTERPRISE_MANAGED_BUSINESS_ID: u64 = 0;

/// `user_emails.state`: `States = %w( unverified verified )`
/// (packages/users/app/models/user_email.rb:45). Stored as strings.
pub mod email_state {
    pub const UNVERIFIED: &str = "unverified";
    pub const VERIFIED: &str = "verified";
}

/// `user_emails.state` -> `EmailState`. `NULL` (the column is nullable,
/// default `'unverified'`) is bad data like any other unknown value.
pub fn email_state(v: Option<&str>) -> Result<EmailState, StorageError> {
    match v {
        Some(email_state::UNVERIFIED) => Ok(EmailState::Unverified),
        Some(email_state::VERIFIED) => Ok(EmailState::Verified),
        other => Err(bad_data(format!("user_emails.state: unknown value {other:?}"))),
    }
}

pub fn email_state_value(s: EmailState) -> &'static str {
    match s {
        EmailState::Unverified => email_state::UNVERIFIED,
        EmailState::Verified => email_state::VERIFIED,
    }
}

/// `email_roles.role`: `Roles = %w[primary backup stealth hard_bounce suppressed]`
/// (packages/users/app/models/email_role.rb:8). Stored as strings.
pub mod email_role {
    pub const PRIMARY: &str = "primary";
    pub const BACKUP: &str = "backup";
    pub const STEALTH: &str = "stealth";
    pub const HARD_BOUNCE: &str = "hard_bounce";
    pub const SUPPRESSED: &str = "suppressed";
}

/// `email_roles.role` -> `EmailRole`. Exact match: legacy validates inclusion
/// in `Roles` (email_role.rb:25).
pub fn email_role(v: &str) -> Result<EmailRole, StorageError> {
    Ok(match v {
        email_role::PRIMARY => EmailRole::Primary,
        email_role::BACKUP => EmailRole::Backup,
        email_role::STEALTH => EmailRole::Stealth,
        email_role::HARD_BOUNCE => EmailRole::HardBounce,
        email_role::SUPPRESSED => EmailRole::Suppressed,
        other => return Err(bad_data(format!("email_roles.role: unknown value {other:?}"))),
    })
}

pub fn email_role_value(r: EmailRole) -> &'static str {
    match r {
        EmailRole::Primary => email_role::PRIMARY,
        EmailRole::Backup => email_role::BACKUP,
        EmailRole::Stealth => email_role::STEALTH,
        EmailRole::HardBounce => email_role::HARD_BOUNCE,
        EmailRole::Suppressed => email_role::SUPPRESSED,
    }
}

/// `email_roles.public` (tinyint(1), default 1): `visibility` is
/// `public? ? "public" : "private"` (email_role.rb:46-48). `NULL` reads as
/// private, as Ruby's `public?` on nil is false.
pub fn email_public(v: Option<i8>) -> Result<bool, StorageError> {
    match v {
        Some(1) => Ok(true),
        Some(0) | None => Ok(false),
        Some(other) => Err(bad_data(format!("email_roles.public: unknown value {other}"))),
    }
}

/// `enum :kind, { staff_reserved: 0, tombstoned: 1 }`
/// (packages/community_and_safety/app/models/reserved_login.rb:27-30).
pub mod reserved_kind {
    pub const STAFF_RESERVED: i8 = 0;
    pub const TOMBSTONED: i8 = 1;
}

/// `reserved_logins.kind` -> `ReservedLoginKind`.
pub fn reserved_login_kind(v: i8) -> Result<ReservedLoginKind, StorageError> {
    match v {
        reserved_kind::STAFF_RESERVED => Ok(ReservedLoginKind::StaffReserved),
        reserved_kind::TOMBSTONED => Ok(ReservedLoginKind::Tombstoned),
        other => Err(bad_data(format!("reserved_logins.kind: unknown value {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ability_actions_round_trip_and_reject_unknown() {
        for (v, a) in [(0, AbilityAction::Read), (1, AbilityAction::Write), (2, AbilityAction::Admin)] {
            assert_eq!(ability_action(v).unwrap(), a);
            assert_eq!(action_value(a) as u64, v);
        }
        assert!(ability_action(3).is_err());
    }

    #[test]
    fn privacy_round_trip_and_reject_unknown() {
        assert_eq!(team_privacy(0).unwrap(), TeamPrivacy::Secret);
        assert_eq!(team_privacy(1).unwrap(), TeamPrivacy::Closed);
        assert_eq!(privacy_value(TeamPrivacy::Secret), 0);
        assert_eq!(privacy_value(TeamPrivacy::Closed), 1);
        assert!(team_privacy(2).is_err());
    }

    #[test]
    fn preset_names() {
        assert_eq!(preset_repo_role(b"triage_plus"), Some(RepoRole::TriagePlus));
        assert_eq!(preset_repo_role(b"maintain"), Some(RepoRole::Maintain));
        assert_eq!(preset_repo_role(b"Admin"), None);
        assert_eq!(preset_repo_role(b"vulnerability_reporter"), None);
    }

    #[test]
    fn default_permission_values() {
        assert_eq!(default_permission("none").unwrap(), None);
        assert_eq!(default_permission("write").unwrap(), Some(RepoRole::Write));
        assert!(default_permission("no_policy").is_err());
        assert!(default_permission("triage").is_err());
    }

    #[test]
    fn tree_paths() {
        assert_eq!(parse_tree_path(b"a/1f/100").unwrap(), vec![10, 31, 256]);
        assert_eq!(parent_from_tree_path(256, Some(b"a/1f/100")).unwrap(), Some(31));
        assert_eq!(parent_from_tree_path(10, Some(b"a")).unwrap(), None);
        assert_eq!(parent_from_tree_path(10, None).unwrap(), None);
        assert_eq!(parent_from_tree_path(10, Some(b"")).unwrap(), None);
        assert!(parent_from_tree_path(11, Some(b"a")).is_err());
        assert!(parse_tree_path(b"a//b").is_err());
        assert!(parse_tree_path(b"zz").is_err());
        assert_eq!(build_tree_path(&[10, 31], 256), "a/1f/100");
        assert_eq!(build_tree_path(&[], 255), "ff");
    }
    #[test]
    fn account_types_round_trip_and_reject_unknown() {
        for t in [
            AccountType::User,
            AccountType::Organization,
            AccountType::Bot,
            AccountType::ProgrammaticAccessBot,
            AccountType::Mannequin,
        ] {
            assert_eq!(account_type(account_type_value(t)).unwrap(), t);
        }
        assert!(account_type("user").is_err());
        assert!(account_type("Enterprise").is_err());
    }

    #[test]
    fn email_enums_round_trip_and_reject_unknown() {
        for s in [EmailState::Unverified, EmailState::Verified] {
            assert_eq!(email_state(Some(email_state_value(s))).unwrap(), s);
        }
        assert!(email_state(None).is_err());
        assert!(email_state(Some("Verified")).is_err());
        for r in [EmailRole::Primary, EmailRole::Backup, EmailRole::Stealth, EmailRole::HardBounce, EmailRole::Suppressed] {
            assert_eq!(email_role(email_role_value(r)).unwrap(), r);
        }
        assert!(email_role("soft_bounce").is_err());
        assert!(email_public(Some(1)).unwrap());
        assert!(!email_public(Some(0)).unwrap());
        assert!(!email_public(None).unwrap());
        assert!(email_public(Some(2)).is_err());
    }

    #[test]
    fn reserved_kinds() {
        assert_eq!(reserved_login_kind(0).unwrap(), ReservedLoginKind::StaffReserved);
        assert_eq!(reserved_login_kind(1).unwrap(), ReservedLoginKind::Tombstoned);
        assert!(reserved_login_kind(2).is_err());
    }
}
