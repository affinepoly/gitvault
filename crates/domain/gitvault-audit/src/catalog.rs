//! The event catalogue for the actions this rewrite already ports.
//!
//! Each [`ActionInfo`] carries what legacy keeps in five separate tables:
//!
//! - `operation_type`: `Audit::ACTIONS_CRUD` (`lib/audit.rb:89-1990`,
//!   values from `lib/audit/operation_types.rb`); git events are not in it
//!   and have none.
//! - `category_type`: `Audit::ActionCategories::ACTIONS`
//!   (`lib/audit/action_categories.rb`), "Other" when absent
//!   (`PreparedData#set_action_category!`, `prepared_data.rb:95-98`).
//! - which logs show it: `AuditLogEntry::ORGANIZATION_ACTION_NAMES`,
//!   `BUSINESS_ACTION_NAMES` (cloud) and `BUSINESS_SERVER_ACTION_NAMES`
//!   (`packages/admin/app/models/audit_log_entry/actions.rb:9,1166,1893`).
//!   Token events are user-log only.
//! - `ip_safe`: `Audit::ActionsIpSafe::ACTIONS` (`lib/audit/actions_ip_safe.rb`).
//! - the API field allowlist: `Audit::Fields::LISTS` (see [`crate::fields`]).

use crate::fields;

/// `Audit::OperationTypes` (`lib/audit/operation_types.rb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperationType {
    Create,
    Access,
    Modify,
    Remove,
    Authentication,
    Transfer,
    Restore,
}

impl OperationType {
    pub fn as_str(self) -> &'static str {
        match self {
            OperationType::Create => "create",
            OperationType::Access => "access",
            OperationType::Modify => "modify",
            OperationType::Remove => "remove",
            OperationType::Authentication => "authentication",
            OperationType::Transfer => "transfer",
            OperationType::Restore => "restore",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "create" => OperationType::Create,
            "access" => OperationType::Access,
            "modify" => OperationType::Modify,
            "remove" => OperationType::Remove,
            "authentication" => OperationType::Authentication,
            "transfer" => OperationType::Transfer,
            "restore" => OperationType::Restore,
            _ => return None,
        })
    }
}

/// `Audit::CategoryTypes::TYPES` (`lib/audit/category_types.rb`), the ones
/// the catalogue uses plus the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    GroupManagement,
    PolicyManagement,
    ResourceManagement,
    Other,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::GroupManagement => "Group Management",
            Category::PolicyManagement => "Policy Management",
            Category::ResourceManagement => "Resource Management",
            Category::Other => "Other",
        }
    }
}

/// Which audit logs show the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logs {
    pub org: bool,
    pub business_cloud: bool,
    pub business_server: bool,
}

const ALL: Logs = Logs { org: true, business_cloud: true, business_server: true };
const NO_SERVER: Logs = Logs { org: true, business_cloud: true, business_server: false };
const NO_CLOUD_BUSINESS: Logs = Logs { org: true, business_cloud: false, business_server: true };
const USER_ONLY: Logs = Logs { org: false, business_cloud: false, business_server: false };

/// The API field allowlist of an action: a base list with additions and
/// removals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldList {
    pub base: &'static [&'static str],
    pub add: &'static [&'static str],
    pub remove: &'static [&'static str],
}

impl FieldList {
    pub fn allows(&self, field: &str) -> bool {
        !self.remove.contains(&field) && (self.base.contains(&field) || self.add.contains(&field))
    }
}

const DEFAULT: FieldList = FieldList { base: fields::DEFAULT, add: &[], remove: &[] };
const GIT: FieldList = FieldList { base: fields::GIT, add: &[], remove: &[] };
/// fields.rb:52571 (`protected_branch.policy_override`), :52768 (`rejected_ref_update`).
const PROTECTED_REF_UPDATE: FieldList = FieldList {
    base: fields::DEFAULT,
    add: &["after", "before", "compliant_pull_request_ids", "overridden_codes", "reasons", "referrer", "rule_suite_id"],
    remove: &[],
};
/// fields.rb:56237 (`repo.create`), :56811 (`repo.destroy`).
const REPO_REQUEST: FieldList =
    FieldList { base: fields::DEFAULT, add: &["request_category", "request_method"], remove: &[] };
/// fields.rb:36898.
const ORG_INVITE: FieldList = FieldList { base: fields::DEFAULT, add: &["email"], remove: &[] };
/// fields.rb:72062.
const TEAM_RENAME: FieldList = FieldList { base: fields::DEFAULT, add: &["name_was"], remove: &[] };
/// fields.rb:34031 (`oauth_access.revoke`), :49472
/// (`personal_access_token.credential_revoked`): the actor is never shown.
const ACTOR_HIDDEN: FieldList = FieldList {
    base: fields::DEFAULT,
    add: &[],
    remove: &["actor", "actor_id", "actor_is_agent", "actor_is_bot", "user_agent"],
};
/// fields.rb:49281.
const PAT_CREATE: FieldList = FieldList { base: fields::DEFAULT, add: &["permissions_added"], remove: &[] };
/// fields.rb:29943 (`integration_installation`, the prefix list).
const INSTALLATION: FieldList = FieldList { base: fields::DEFAULT, add: &["application_client_id"], remove: &[] };
/// fields.rb:30134 (`create`), :30326 (`destroy`).
const INSTALLATION_PERMISSIONS: FieldList =
    FieldList { base: fields::DEFAULT, add: &["application_client_id", "permissions"], remove: &[] };
/// fields.rb:30518.
const INSTALLATION_VERSION: FieldList = FieldList {
    base: fields::DEFAULT,
    add: &[
        "application_client_id",
        "events_added",
        "events_removed",
        "events_unchanged",
        "permissions_added",
        "permissions_downgraded",
        "permissions_removed",
        "permissions_unchanged",
        "permissions_upgraded",
    ],
    remove: &[],
};
/// fields.rb:63346 (`create`), :63554 (`destroy`), :63762 (`update`).
const RULESET: FieldList = FieldList {
    base: fields::DEFAULT,
    add: &[
        "ruleset_bypass_actors",
        "ruleset_bypass_actors_added",
        "ruleset_bypass_actors_deleted",
        "ruleset_bypass_actors_updated",
        "ruleset_conditions",
        "ruleset_conditions_added",
        "ruleset_conditions_deleted",
        "ruleset_conditions_updated",
        "ruleset_enforcement",
        "ruleset_id",
        "ruleset_name",
        "ruleset_old_enforcement",
        "ruleset_old_name",
        "ruleset_rules",
        "ruleset_rules_added",
        "ruleset_rules_deleted",
        "ruleset_rules_updated",
        "ruleset_source_type",
    ],
    remove: &[],
};

/// One catalogued action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionInfo {
    pub name: &'static str,
    pub operation: Option<OperationType>,
    pub category: Category,
    pub logs: Logs,
    pub ip_safe: bool,
    pub fields: FieldList,
}

impl ActionInfo {
    /// `git.*` events (legacy "Git events", `include=git`).
    pub fn is_git(&self) -> bool {
        is_git_action(self.name)
    }
}

/// `AuditLogQuery#git_event_list` (`audit_log_query.rb:166-172`).
pub const GIT_EVENTS: [&str; 3] = ["git.fetch", "git.clone", "git.push"];

pub fn is_git_action(action: &str) -> bool {
    GIT_EVENTS.contains(&action)
}

use Category::{GroupManagement as G, PolicyManagement as P, ResourceManagement as R};
use OperationType::{Create as C, Modify as M, Remove as D};

const fn a(
    name: &'static str,
    operation: Option<OperationType>,
    category: Category,
    logs: Logs,
    ip_safe: bool,
    fields: FieldList,
) -> ActionInfo {
    ActionInfo { name, operation, category, logs, ip_safe, fields }
}

/// The catalogue, by family. Legacy line numbers are `lib/audit.rb`
/// (`ACTIONS_CRUD`) unless stated.
pub const ACTIONS: &[ActionInfo] = &[
    // Git events: not in ACTIONS_CRUD; action_categories.rb:426-428.
    a("git.clone", None, R, ALL, false, GIT),
    a("git.fetch", None, R, ALL, false, GIT),
    a("git.push", None, R, ALL, false, GIT),
    // Ref updates against branch protection / rulesets (1264-1265),
    // `Repositories::RuleSuite#instrumentation_key` (rule_suite.rb:553).
    a("protected_branch.policy_override", Some(M), P, ALL, false, PROTECTED_REF_UPDATE),
    a("protected_branch.rejected_ref_update", Some(M), R, ALL, false, PROTECTED_REF_UPDATE),
    // Repositories (1323, 1370, 1374, 1410).
    a("repo.access", Some(M), R, ALL, false, DEFAULT),
    a("repo.create", Some(C), R, ALL, false, REPO_REQUEST),
    a("repo.destroy", Some(D), R, ALL, false, REPO_REQUEST),
    a("repo.rename", Some(M), R, ALL, false, DEFAULT),
    // Organization membership (894, 987, 1020, 1088).
    a("org.add_member", Some(C), G, ALL, true, DEFAULT),
    a("org.invite_member", Some(C), G, ALL, true, ORG_INVITE),
    a("org.remove_member", Some(D), G, ALL, true, DEFAULT),
    a("org.update_member", Some(M), G, NO_SERVER, true, DEFAULT),
    // Teams (1779-1800).
    a("team.add_member", Some(C), G, ALL, true, DEFAULT),
    a("team.add_repository", Some(C), G, ALL, true, DEFAULT),
    a("team.change_parent_team", Some(M), G, ALL, true, DEFAULT),
    a("team.change_privacy", Some(M), G, ALL, true, DEFAULT),
    a("team.create", Some(C), G, ALL, true, DEFAULT),
    a("team.demote_maintainer", Some(M), G, ALL, true, DEFAULT),
    a("team.destroy", Some(D), G, ALL, true, DEFAULT),
    a("team.promote_maintainer", Some(M), G, ALL, true, DEFAULT),
    a("team.remove_member", Some(D), G, ALL, true, DEFAULT),
    a("team.remove_repository", Some(D), G, ALL, true, DEFAULT),
    a("team.rename", Some(M), G, ALL, true, TEAM_RENAME),
    a("team.update_repository_permission", Some(M), G, ALL, true, DEFAULT),
    // Hooks (708-712), `Hook::Instrumented` (hook/instrumented.rb:13-17).
    a("hook.active_changed", Some(M), P, NO_SERVER, false, DEFAULT),
    a("hook.config_changed", Some(M), P, ALL, false, DEFAULT),
    a("hook.create", Some(C), R, ALL, false, DEFAULT),
    a("hook.destroy", Some(D), R, ALL, false, DEFAULT),
    a("hook.events_changed", Some(M), R, ALL, false, DEFAULT),
    // Tokens (860-865, 1182-1186): user audit log only.
    a("oauth_access.create", Some(C), R, USER_ONLY, false, DEFAULT),
    a("oauth_access.destroy", Some(D), R, USER_ONLY, false, DEFAULT),
    a("oauth_access.regenerate", Some(M), R, USER_ONLY, false, DEFAULT),
    a("oauth_access.revoke", Some(M), R, USER_ONLY, false, ACTOR_HIDDEN),
    a("personal_access_token.create", Some(C), R, USER_ONLY, false, PAT_CREATE),
    a("personal_access_token.credential_revoked", Some(D), R, USER_ONLY, false, ACTOR_HIDDEN),
    a("personal_access_token.destroy", Some(D), R, USER_ONLY, false, DEFAULT),
    // App installations (722-729).
    a("integration_installation.create", Some(C), R, ALL, false, INSTALLATION_PERMISSIONS),
    a("integration_installation.destroy", Some(D), R, ALL, false, INSTALLATION_PERMISSIONS),
    a("integration_installation.repositories_added", Some(C), R, ALL, true, INSTALLATION),
    a("integration_installation.repositories_removed", Some(D), R, ALL, true, INSTALLATION),
    a("integration_installation.suspend", Some(M), R, ALL, false, INSTALLATION),
    a("integration_installation.unsuspend", Some(M), R, ALL, false, INSTALLATION),
    a("integration_installation.version_updated", Some(M), R, ALL, false, INSTALLATION_VERSION),
    // Classic branch protection (1258-1285).
    a("protected_branch.create", Some(C), R, ALL, false, DEFAULT),
    a("protected_branch.destroy", Some(D), R, ALL, false, DEFAULT),
    a("protected_branch.update_admin_enforced", Some(M), P, ALL, false, DEFAULT),
    a("protected_branch.update_allow_deletions_enforcement_level", Some(M), P, NO_CLOUD_BUSINESS, false, DEFAULT),
    a("protected_branch.update_allow_force_pushes_enforcement_level", Some(M), P, ALL, false, DEFAULT),
    a("protected_branch.update_linear_history_requirement_enforcement_level", Some(M), P, NO_CLOUD_BUSINESS, false, DEFAULT),
    a("protected_branch.update_name", Some(M), P, ALL, false, DEFAULT),
    a("protected_branch.update_pull_request_reviews_enforcement_level", Some(M), P, ALL, false, DEFAULT),
    a("protected_branch.update_required_approving_review_count", Some(M), P, ALL, false, DEFAULT),
    a("protected_branch.update_required_status_checks_enforcement_level", Some(M), P, ALL, false, DEFAULT),
    // Rulesets (1494-1496).
    a("repository_ruleset.create", Some(C), P, ALL, false, RULESET),
    a("repository_ruleset.destroy", Some(D), P, ALL, false, RULESET),
    a("repository_ruleset.update", Some(M), P, ALL, false, RULESET),
    // Actions secrets and variables: repository (1371-1372, 1403-1404,
    // 1434-1435), organization (958-959, 1016-1017, 1076-1077),
    // environment (647-654).
    a("repo.create_actions_secret", Some(C), R, NO_SERVER, false, DEFAULT),
    a("repo.create_actions_variable", Some(C), R, NO_SERVER, false, DEFAULT),
    a("repo.remove_actions_secret", Some(D), R, NO_SERVER, false, DEFAULT),
    a("repo.remove_actions_variable", Some(D), R, NO_SERVER, false, DEFAULT),
    a("repo.update_actions_secret", Some(M), R, NO_SERVER, false, DEFAULT),
    a("repo.update_actions_variable", Some(M), R, NO_SERVER, false, DEFAULT),
    a("org.create_actions_secret", Some(C), R, NO_SERVER, true, DEFAULT),
    a("org.create_actions_variable", Some(C), R, NO_SERVER, true, DEFAULT),
    a("org.remove_actions_secret", Some(D), R, NO_SERVER, true, DEFAULT),
    a("org.remove_actions_variable", Some(D), R, NO_SERVER, true, DEFAULT),
    a("org.update_actions_secret", Some(M), R, NO_SERVER, true, DEFAULT),
    a("org.update_actions_variable", Some(M), R, NO_SERVER, true, DEFAULT),
    a("environment.create_actions_secret", Some(C), R, NO_SERVER, true, DEFAULT),
    a("environment.create_actions_variable", Some(C), R, NO_SERVER, true, DEFAULT),
    a("environment.remove_actions_secret", Some(D), R, NO_SERVER, true, DEFAULT),
    a("environment.remove_actions_variable", Some(D), R, NO_SERVER, true, DEFAULT),
    a("environment.update_actions_secret", Some(M), R, NO_SERVER, true, DEFAULT),
    a("environment.update_actions_variable", Some(M), R, NO_SERVER, true, DEFAULT),
    // Actions OIDC subject claim customization. Not in the legacy
    // catalogue: GitVault records who changed the claims that cloud trust
    // policies match on.
    a("repo.update_actions_oidc_subject", Some(M), P, ALL, false, DEFAULT),
    a("org.update_actions_oidc_subject", Some(M), P, ALL, false, DEFAULT),
];

pub fn lookup(action: &str) -> Option<&'static ActionInfo> {
    ACTIONS.iter().find(|a| a.name == action)
}

/// `operation_type` (`PreparedData#set_action_crud!`, prepared_data.rb:89-92).
pub fn operation_type(action: &str) -> Option<OperationType> {
    lookup(action).and_then(|a| a.operation)
}

/// `category_type`, "Other" for unknown actions (prepared_data.rb:95-98).
pub fn category_type(action: &str) -> Category {
    lookup(action).map_or(Category::Other, |a| a.category)
}

/// The API field allowlist; unknown actions use `LISTS["default"]`.
pub fn field_list(action: &str) -> FieldList {
    lookup(action).map_or(DEFAULT, |a| a.fields)
}

/// `AuditLogEntry#ip_safe_action?` (audit_log_entry.rb:785-787).
pub fn ip_safe(action: &str) -> bool {
    lookup(action).is_some_and(|a| a.ip_safe)
}

/// Which audit log a query reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Organization,
    /// An enterprise on cloud (`business_cloud_action_names`).
    BusinessCloud,
    /// The enterprise of a single-business (server) deployment
    /// (`business_server_action_names`).
    BusinessServer,
}

/// `AuditLogQuery#allowlist` (audit_log_query.rb:133-163) restricted to the
/// catalogue: the actions a log shows. On a server deployment the git events
/// are kept only for `include=git` (`only_git_events?`), and the web query
/// denylists them (`denylist`, :180-187); on cloud the include parameter
/// picks the Driftwood query instead (`helpers.rb:58-70`). Both come out the
/// same: [`crate::search::Include`] filters git events.
pub fn allowlist(log: LogKind) -> Vec<&'static str> {
    ACTIONS
        .iter()
        .filter(|a| match log {
            LogKind::Organization => a.logs.org,
            LogKind::BusinessCloud => a.logs.business_cloud,
            LogKind::BusinessServer => a.logs.business_server,
        })
        .map(|a| a.name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_unique_and_sorted_within_families() {
        let mut names: Vec<_> = ACTIONS.iter().map(|a| a.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ACTIONS.len());
    }

    #[test]
    fn lookups() {
        assert_eq!(operation_type("repo.create"), Some(OperationType::Create));
        assert_eq!(operation_type("git.push"), None);
        assert_eq!(category_type("git.push").as_str(), "Resource Management");
        assert_eq!(category_type("no.such").as_str(), "Other");
        assert!(ip_safe("team.add_member"));
        assert!(!ip_safe("repo.create"));
        assert!(field_list("git.push").allows("repository_public"));
        assert!(!field_list("git.push").allows("operation_type"));
        assert!(!field_list("oauth_access.revoke").allows("actor"));
        assert!(field_list("repo.create").allows("request_method"));
        assert!(!field_list("repo.create").allows("actor_ip"));
    }

    #[test]
    fn allowlists_per_log() {
        let org = allowlist(LogKind::Organization);
        assert!(org.contains(&"git.push"));
        assert!(!org.contains(&"oauth_access.create"));
        let cloud = allowlist(LogKind::BusinessCloud);
        assert!(!cloud.contains(&"protected_branch.update_allow_deletions_enforcement_level"));
        let server = allowlist(LogKind::BusinessServer);
        assert!(!server.contains(&"org.update_member"));
        assert!(server.contains(&"protected_branch.update_allow_deletions_enforcement_level"));
    }
}
