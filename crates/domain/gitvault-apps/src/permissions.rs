//! Fine-grained permissions: a map of resource name to `Level`.
//!
//! Legacy: `Permission::ACTION_RANKING` (packages/apps/app/models/permission.rb:24-28),
//! the resource registry in
//! `config/access_control/fine_grained_permissions/programmatic_actor_fine_grained_resources/**.yml`
//! (loaded by lib/github/config/fine_grained_resources.rb), the per-resource
//! level rules in default_integration_permission.rb:178-201, and
//! `PermissionsDiffer` (packages/programmatic_access/app/public/permissions_differ.rb).

use std::collections::BTreeMap;
use std::fmt;

/// `read: 0, write: 1, admin: 2` (permission.rb:24-28). Ordered by rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Read,
    Write,
    Admin,
}

impl Level {
    /// Parses `"read" | "write" | "admin"`; anything else is `None`
    /// (`VALID_PERMISSIONS_ACTIONS`, app/api/integrations.rb:15).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Level::Read),
            "write" => Some(Level::Write),
            "admin" => Some(Level::Admin),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Write => "write",
            Level::Admin => "admin",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Resource name to level. Sorted for deterministic output.
pub type Permissions = BTreeMap<String, Level>;

/// Which subject a resource applies to (`resource_group` in the registry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceGroup {
    Repository,
    Organization,
    User,
    Business,
}

/// The `fgp` field of a registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelRule {
    ReadOnly,
    WriteOnly,
    ReadWrite,
    Adminable,
}

impl LevelRule {
    /// default_integration_permission.rb:178-201. Legacy runs all three
    /// validators, so a read-only resource asked for `admin` gets two errors.
    pub fn errors(self, resource: &str, level: Level) -> Vec<PermissionError> {
        let mut out = Vec::new();
        if self == LevelRule::ReadOnly && level != Level::Read {
            out.push(PermissionError::ReadOnly(resource.to_owned()));
        }
        if self == LevelRule::WriteOnly && level != Level::Write {
            out.push(PermissionError::WriteOnly(resource.to_owned()));
        }
        if self != LevelRule::Adminable && level == Level::Admin {
            out.push(PermissionError::NotAdminable(resource.to_owned()));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionError {
    /// `validates_inclusion_of :resource, in: :valid_resource_types`.
    UnknownResource(String),
    /// "(%s) is a read-only permission".
    ReadOnly(String),
    /// "(%s) is a write-only permission".
    WriteOnly(String),
    /// "(%s) is not permitted to have admin access".
    NotAdminable(String),
}

impl fmt::Display for PermissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PermissionError::UnknownResource(r) => write!(f, "Resource ({r}) is not included in the list"),
            PermissionError::ReadOnly(r) => write!(f, "Resource ({r}) is a read-only permission"),
            PermissionError::WriteOnly(r) => write!(f, "Resource ({r}) is a write-only permission"),
            PermissionError::NotAdminable(r) => {
                write!(f, "Resource ({r}) is not permitted to have admin access")
            }
        }
    }
}

use LevelRule::{Adminable as AD, ReadOnly as RO, ReadWrite as RW, WriteOnly as WO};

/// `SUBJECT_TYPES` = public + preview entries of each group. `private` and
/// `connect_only` entries are not installable and are left out. Workflow-run,
/// codespace, pull-request, protected-branch and package-registry groups are
/// not catalogued (see gaps in lib.rs).
const REPOSITORY: &[(&str, LevelRule)] = &[
    ("actions", RW), ("actions_variables", RW), ("administration", RW), ("agent_secrets", RW),
    ("agent_tasks", RW), ("agent_variables", RW), ("artifact_metadata", RW), ("attestations", RW),
    ("checks", RW), ("code_quality", RW), ("codeowner", RO), ("codespaces", RW),
    ("codespaces_lifecycle_admin", RW), ("codespaces_metadata", RO), ("codespaces_secrets", WO),
    ("contents", RW), ("copilot_agent_settings", RW), ("copilot_requests", WO),
    ("dependabot_secrets", RW), ("deployments", RW), ("discussions", RW), ("drives", RW),
    ("environments", RW), ("issues", RW), ("license_compliance_alerts", RW), ("merge_queues", RW),
    ("metadata", RO), ("models", RO), ("packages", RW), ("pages", RW), ("pull_requests", RW),
    ("pull_requests_comment_only_reviews", WO), ("pull_requests_from_forks", WO),
    ("repo_secret_scanning_dismissal_requests", RW), ("repository_advisories", RW),
    ("repository_announcement_banners", RW), ("repository_custom_properties", RW),
    ("repository_hooks", RW), ("repository_pre_receive_hooks", RW), ("repository_projects", AD),
    ("secret_scanning_alerts", RW), ("secret_scanning_bypass_requests", RW), ("secrets", RW),
    ("security_events", RW), ("single_file", RW), ("statuses", RW), ("vulnerability_alerts", RW),
    ("workflows", WO),
];

const ORGANIZATION: &[(&str, LevelRule)] = &[
    ("custom_properties_for_organizations", RW), ("issue_fields", RW), ("issue_types", RW),
    ("members", RW), ("org_copilot_content_exclusion", RW),
    ("organization_actions_data_stream_sinks", RW), ("organization_actions_variables", RW),
    ("organization_administration", RW), ("organization_agent_secrets", RW),
    ("organization_agent_variables", RW), ("organization_announcement_banners", RW),
    ("organization_api_insights", RO), ("organization_campaigns", RW),
    ("organization_code_scanning_dismissal_requests", RW), ("organization_codespaces", RW),
    ("organization_codespaces_secrets", RW), ("organization_codespaces_settings", RW),
    ("organization_copilot_agent_settings", RW), ("organization_copilot_metrics", RO),
    ("organization_copilot_seat_management", RW), ("organization_copilot_spaces", RW),
    ("organization_credentials", RW), ("organization_custom_org_roles", RW),
    ("organization_custom_properties", AD), ("organization_custom_roles", RW),
    ("organization_dependabot_dismissal_requests", RW), ("organization_dependabot_secrets", RW),
    ("organization_elm_exporter_secrets", RW), ("organization_events", RO),
    ("organization_external_properties_for_repos", AD), ("organization_hooks", RW),
    ("organization_innersource_vulnerabilities", RW), ("organization_models", RO),
    ("organization_network_configurations", RW),
    ("organization_personal_access_token_requests", RW),
    ("organization_personal_access_tokens", RW), ("organization_plan", RO),
    ("organization_pre_receive_hooks", RW), ("organization_private_registries", RW),
    ("organization_projects", AD), ("organization_runner_custom_images", RW),
    ("organization_secret_scanning_bypass_requests", RW), ("organization_secrets", RW),
    ("organization_self_hosted_runners", RW), ("organization_user_blocking", RW),
    ("secret_scanning_dismissal_requests", RW), ("stores", AD),
];

const USER: &[(&str, LevelRule)] = &[
    ("blocking", RW), ("codespaces_user_secrets", RW), ("copilot_editor_context", RO),
    ("copilot_messages", RO), ("emails", RW), ("followers", RW), ("gists", WO),
    ("git_signing_ssh_public_keys", RW), ("gpg_keys", RW), ("interaction_limits", RW),
    ("keys", RW), ("plan", RO), ("plugin_gateway_connections", RW),
    ("private_repository_invitations", RO), ("profile", WO), ("starring", RW),
    ("user_copilot_requests", RO), ("user_events", RO), ("user_issue_fields", RW),
    ("user_issue_types", RW), ("user_models", RO), ("watching", RW),
];

const BUSINESS: &[(&str, LevelRule)] = &[
    ("enterprise_actions_data_stream_sinks", RW), ("enterprise_ai_controls", RW),
    ("enterprise_billing", RW), ("enterprise_copilot_metrics", RO),
    ("enterprise_copilot_settings", RW), ("enterprise_copilot_usage", RO),
    ("enterprise_credentials", RW), ("enterprise_custom_enterprise_roles", RW),
    ("enterprise_custom_org_roles", RW), ("enterprise_custom_properties", RW),
    ("enterprise_custom_properties_for_organizations", AD),
    ("enterprise_innersource_vulnerabilities", RW), ("enterprise_licensing", RW),
    ("enterprise_live_migrations", RW), ("enterprise_organization_installation_repositories", RW),
    ("enterprise_organization_installations", RW), ("enterprise_organizations", WO),
    ("enterprise_people", RW), ("enterprise_scim", RW), ("enterprise_sso", RW),
    ("enterprise_teams", RW), ("user_provisioning", WO),
];

fn table(group: ResourceGroup) -> &'static [(&'static str, LevelRule)] {
    match group {
        ResourceGroup::Repository => REPOSITORY,
        ResourceGroup::Organization => ORGANIZATION,
        ResourceGroup::User => USER,
        ResourceGroup::Business => BUSINESS,
    }
}

/// Looks up a resource in every group. Legacy resource names are unique
/// across groups.
pub fn lookup(resource: &str) -> Option<(ResourceGroup, LevelRule)> {
    [ResourceGroup::Repository, ResourceGroup::Organization, ResourceGroup::User, ResourceGroup::Business]
        .into_iter()
        .find_map(|g| table(g).iter().find(|(n, _)| *n == resource).map(|(_, r)| (g, *r)))
}

pub fn group_of(resource: &str) -> Option<ResourceGroup> {
    lookup(resource).map(|(g, _)| g)
}

/// `<Group>::Resources.filter(permissions)`: keeps entries of one group.
pub fn filter(perms: &Permissions, group: ResourceGroup) -> Permissions {
    perms
        .iter()
        .filter(|(r, _)| group_of(r) == Some(group))
        .map(|(r, l)| (r.clone(), *l))
        .collect()
}

/// Validates every entry as `DefaultIntegrationPermission` does. Returns all
/// errors in resource order.
pub fn validate(perms: &Permissions) -> Vec<PermissionError> {
    let mut errors = Vec::new();
    for (resource, level) in perms {
        match lookup(resource) {
            None => errors.push(PermissionError::UnknownResource(resource.clone())),
            Some((_, rule)) => errors.extend(rule.errors(resource, *level)),
        }
    }
    errors
}

/// Parses a raw `{resource: "read"|"write"|"admin"}` map. `None` on any
/// unsupported level (app/api/integrations.rb:976-987).
pub fn parse_map<'a, I>(raw: I) -> Option<Permissions>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    raw.into_iter().map(|(r, l)| Level::parse(l).map(|l| (r.to_owned(), l))).collect()
}

/// `PermissionsDiffer` (permissions_differ.rb).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionsDiff {
    /// In new, not in previous; new levels.
    pub added: Permissions,
    /// In previous, not in new; previous levels.
    pub removed: Permissions,
    /// In both, new level ranks higher; new levels.
    pub upgraded: Permissions,
    /// In both, new level ranks lower; new levels.
    pub downgraded: Permissions,
    pub unchanged: Permissions,
}

impl PermissionsDiff {
    pub fn new(previous: &Permissions, new: &Permissions) -> Self {
        let mut d = PermissionsDiff::default();
        for (r, l) in new {
            match previous.get(r) {
                None => {
                    d.added.insert(r.clone(), *l);
                }
                Some(p) if p < l => {
                    d.upgraded.insert(r.clone(), *l);
                }
                Some(p) if p > l => {
                    d.downgraded.insert(r.clone(), *l);
                }
                Some(_) => {
                    d.unchanged.insert(r.clone(), *l);
                }
            }
        }
        for (r, l) in previous {
            if !new.contains_key(r) {
                d.removed.insert(r.clone(), *l);
            }
        }
        d
    }

    /// `IntegrationVersion::Differ#permissions_changed?` (differ.rb:50-52).
    pub fn changed(&self) -> bool {
        !(self.added.is_empty()
            && self.removed.is_empty()
            && self.upgraded.is_empty()
            && self.downgraded.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(entries: &[(&str, Level)]) -> Permissions {
        entries.iter().map(|(r, l)| (r.to_string(), *l)).collect()
    }

    #[test]
    fn level_rules() {
        assert_eq!(validate(&p(&[("metadata", Level::Read)])), vec![]);
        assert_eq!(
            validate(&p(&[("metadata", Level::Write)])),
            vec![PermissionError::ReadOnly("metadata".into())]
        );
        assert_eq!(
            validate(&p(&[("workflows", Level::Read)])),
            vec![PermissionError::WriteOnly("workflows".into())]
        );
        assert_eq!(
            validate(&p(&[("contents", Level::Admin)])),
            vec![PermissionError::NotAdminable("contents".into())]
        );
        assert_eq!(validate(&p(&[("repository_projects", Level::Admin)])), vec![]);
        assert_eq!(
            validate(&p(&[("nope", Level::Read)])),
            vec![PermissionError::UnknownResource("nope".into())]
        );
        assert_eq!(
            LevelRule::ReadOnly.errors("metadata", Level::Admin),
            vec![
                PermissionError::ReadOnly("metadata".into()),
                PermissionError::NotAdminable("metadata".into())
            ]
        );
    }

    #[test]
    fn diff() {
        let prev = p(&[("contents", Level::Read), ("issues", Level::Write), ("checks", Level::Read)]);
        let new = p(&[("contents", Level::Write), ("issues", Level::Read), ("statuses", Level::Read)]);
        let d = PermissionsDiff::new(&prev, &new);
        assert_eq!(d.added, p(&[("statuses", Level::Read)]));
        assert_eq!(d.upgraded, p(&[("contents", Level::Write)]));
        assert_eq!(d.downgraded, p(&[("issues", Level::Read)]));
        assert_eq!(d.removed, p(&[("checks", Level::Read)]));
        assert!(d.changed());
        assert!(!PermissionsDiff::new(&prev, &prev).changed());
    }

    #[test]
    fn filter_by_group() {
        let all = p(&[("contents", Level::Read), ("members", Level::Read), ("emails", Level::Read)]);
        assert_eq!(filter(&all, ResourceGroup::Repository), p(&[("contents", Level::Read)]));
        assert_eq!(filter(&all, ResourceGroup::Organization), p(&[("members", Level::Read)]));
    }
}
