//! Event registry.
//!
//! Legacy: `packages/webhooks/app/models/hook/event_registry.rb` and the
//! `supports_targets` / `auto_subscribed` / `feature_flag` declarations in
//! `packages/webhooks/app/models/hook/event/*_event.rb`. The event type is the
//! class name without `Event`, underscored (`hook/event/registry_dependency.rb:31`).

/// The wildcard subscription (`hook.rb:23`, `WildcardEvent = "*"`).
pub const WILDCARD_EVENT: &str = "*";

/// Kind of object a hook is installed on (`hook.rb:25`, `VALID_INSTALLATION_TYPES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetKind {
    Repository,
    Organization,
    /// A GitVault App (`Integration`).
    Integration,
    Business,
    User,
    MarketplaceListing,
    SponsorsListing,
}

impl TargetKind {
    /// Legacy `installation_target_type` string. Organizations are STI on
    /// `users`, so they store the base class "User" (hook.rb:109-115).
    pub fn legacy_type(self) -> &'static str {
        match self {
            Self::Repository => "Repository",
            Self::Organization => "User",
            Self::Integration => "Integration",
            Self::Business => "Business",
            Self::User => "User",
            Self::MarketplaceListing => "Marketplace::Listing",
            Self::SponsorsListing => "SponsorsListing",
        }
    }

    /// `installation_target.class.name.downcase` (`hook.rb:379`, `hookshot_parent_id`)
    /// and the value of `X-GitVault-Hook-Installation-Target-Type`.
    pub fn parent_prefix(self) -> &'static str {
        match self {
            Self::Repository => "repository",
            Self::Organization => "organization",
            Self::Integration => "integration",
            Self::Business => "business",
            Self::User => "user",
            Self::MarketplaceListing => "marketplace::listing",
            Self::SponsorsListing => "sponsorslisting",
        }
    }
}

use TargetKind::*;

/// `DEFAULT_TARGETS` (`hook/event/registry_dependency.rb:8`).
const DEFAULT: &[TargetKind] = &[Repository, Organization, Integration];
const BIZ_DEFAULT: &[TargetKind] = &[Business, Repository, Organization, Integration];
const LISTING_BIZ_DEFAULT: &[TargetKind] =
    &[MarketplaceListing, Business, Repository, Organization, Integration];
const ORG_BIZ_APP: &[TargetKind] = &[Organization, Business, Integration];
const APP: &[TargetKind] = &[Integration];
const REPO: &[TargetKind] = &[Repository];
const ORG_APP: &[TargetKind] = &[Organization, Integration];

/// One registered event class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventSpec {
    pub event_type: &'static str,
    pub targets: &'static [TargetKind],
    /// Delivered without an explicit subscription (`auto_subscribed`).
    pub auto_subscribed: bool,
    /// Has a `feature_flag` declaration: never delivered through the wildcard.
    pub feature_flagged: bool,
}

const fn ev(event_type: &'static str, targets: &'static [TargetKind]) -> EventSpec {
    EventSpec { event_type, targets, auto_subscribed: false, feature_flagged: false }
}
const fn auto(event_type: &'static str, targets: &'static [TargetKind]) -> EventSpec {
    EventSpec { event_type, targets, auto_subscribed: true, feature_flagged: false }
}
const fn flagged(event_type: &'static str, targets: &'static [TargetKind]) -> EventSpec {
    EventSpec { event_type, targets, auto_subscribed: false, feature_flagged: true }
}

/// Registered events: the classes of `packages/webhooks/app/models/hook/event/`
/// and the event classes other packages add under `app/models/hook/event/`
/// (issues, discussions, planning, actions, security products, ...).
/// Events whose registration is conditional on a deployment setting
/// (`cache_sync`, `enterprise`, `org_block`, `user`) are omitted: they are
/// enterprise-only or abuse-mitigation-only in legacy.
pub static REGISTRY: &[EventSpec] = &[
    flagged("autolink", REPO),
    ev("branch_protection_configuration", DEFAULT),
    ev("branch_protection_rule", DEFAULT),
    ev("check_run", DEFAULT),
    ev("check_suite", DEFAULT),
    flagged("close_issue_reference", REPO),
    ev("code_scanning_alert", DEFAULT),
    ev("commit_comment", DEFAULT),
    ev("create", DEFAULT),
    ev("custom_property", &[Business, Organization, Integration]),
    ev("custom_property_values", &[Organization, Repository, Integration]),
    ev("delete", DEFAULT),
    ev("dependabot_alert", DEFAULT),
    ev("deploy_key", DEFAULT),
    ev("deployment", DEFAULT),
    ev("deployment_protection_rule", APP),
    ev("deployment_review", APP),
    ev("deployment_status", DEFAULT),
    ev("discussion", DEFAULT),
    ev("discussion_comment", DEFAULT),
    ev("dismissal_request_code_scanning", DEFAULT),
    ev("dismissal_request_dependabot", DEFAULT),
    flagged("dismissal_request_license_compliance", DEFAULT),
    ev("dismissal_request_secret_scanning", DEFAULT),
    ev("exemption_request_push_ruleset", DEFAULT),
    ev("exemption_request_secret_scanning", DEFAULT),
    ev("fork", BIZ_DEFAULT),
    auto("github_app_authorization", APP),
    ev("gollum", DEFAULT),
    auto("installation", APP),
    auto("installation_repositories", APP),
    ev("installation_target", APP),
    ev("issue_comment", DEFAULT),
    ev("issue_dependencies", DEFAULT),
    ev("issue_event", REPO),
    flagged("issue_relates_to", DEFAULT),
    ev("issues", DEFAULT),
    ev("label", DEFAULT),
    auto("marketplace_purchase", &[MarketplaceListing]),
    ev("member", BIZ_DEFAULT),
    ev("membership", ORG_BIZ_APP),
    ev("merge_group", DEFAULT),
    flagged("merge_queue_entry", APP),
    ev("meta", LISTING_BIZ_DEFAULT),
    ev("milestone", DEFAULT),
    ev("organization", ORG_BIZ_APP),
    ev("organization_custom_property", &[Business]),
    ev("organization_custom_property_values", &[Business, Organization, Integration]),
    ev("package", DEFAULT),
    ev("package_v2", DEFAULT),
    flagged("page", DEFAULT),
    ev("page_build", DEFAULT),
    ev("personal_access_token_request", &[Integration, Organization]),
    auto("ping", LISTING_BIZ_DEFAULT),
    ev("project", DEFAULT),
    ev("project_card", DEFAULT),
    ev("project_column", DEFAULT),
    ev("projects_v2", ORG_APP),
    ev("projects_v2_item", ORG_APP),
    ev("projects_v2_status_update", ORG_APP),
    ev("public", DEFAULT),
    ev("pull_request", DEFAULT),
    ev("pull_request_review", DEFAULT),
    ev("pull_request_review_comment", DEFAULT),
    ev("pull_request_review_thread", DEFAULT),
    ev("push", DEFAULT),
    flagged("reaction", REPO),
    ev("registry_package", DEFAULT),
    ev("release", DEFAULT),
    ev("reminder", APP),
    ev("repository", BIZ_DEFAULT),
    flagged("repository_actions_settings", REPO),
    flagged("repository_advanced_security_settings", BIZ_DEFAULT),
    ev("repository_advisory", DEFAULT),
    flagged("repository_archive_settings", BIZ_DEFAULT),
    ev("repository_dispatch", APP),
    flagged("repository_import", DEFAULT),
    flagged("repository_pull_request_settings", BIZ_DEFAULT),
    ev("repository_ruleset", DEFAULT),
    flagged("repository_topic", REPO),
    ev("repository_vulnerability_alert", &[Repository, Organization]),
    flagged("repository_webhook", REPO),
    ev("secret_scanning_alert", DEFAULT),
    ev("secret_scanning_alert_location", DEFAULT),
    ev("secret_scanning_public_monitoring_alert", &[Business]),
    ev("secret_scanning_scan", DEFAULT),
    ev("security_advisory", APP),
    ev("security_and_analysis", DEFAULT),
    flagged("slash_command", &[Organization]),
    ev("sponsorship", &[SponsorsListing]),
    ev("star", DEFAULT),
    ev("status", DEFAULT),
    ev("sub_issues", DEFAULT),
    ev("team", ORG_BIZ_APP),
    ev("team_add", DEFAULT),
    ev("watch", DEFAULT),
    ev("workflow_dispatch", APP),
    ev("workflow_job", BIZ_DEFAULT),
    ev("workflow_run", BIZ_DEFAULT),
];

/// `EventRegistry.for_event_type` (`event_registry.rb:76`).
pub fn for_event_type(event_type: &str) -> Option<&'static EventSpec> {
    REGISTRY.iter().find(|e| e.event_type == event_type)
}

/// `Hook.valid_event_type?` (`hook.rb:477`): the wildcard or a registered type.
pub fn valid_event_type(event_type: &str) -> bool {
    !event_type.is_empty() && (event_type == WILDCARD_EVENT || for_event_type(event_type).is_some())
}

impl EventSpec {
    /// `supports_target?` (`registry_dependency.rb:92`).
    pub fn supports_target(&self, target: TargetKind) -> bool {
        self.targets.contains(&target)
    }
}

/// `Hook#allowed_event_types` (`hook.rb:189`): events supported on the target, plus `*`.
pub fn allowed_event_types(target: TargetKind) -> Vec<&'static str> {
    REGISTRY
        .iter()
        .filter(|e| e.supports_target(target))
        .map(|e| e.event_type)
        .chain(std::iter::once(WILDCARD_EVENT))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_supports_default_targets_only() {
        let push = for_event_type("push").unwrap();
        assert!(push.supports_target(Repository));
        assert!(push.supports_target(Organization));
        assert!(push.supports_target(Integration));
        assert!(!push.supports_target(Business));
    }

    #[test]
    fn registry_has_unique_types() {
        let mut seen = std::collections::HashSet::new();
        for e in REGISTRY {
            assert!(seen.insert(e.event_type), "duplicate {}", e.event_type);
        }
    }

    #[test]
    fn valid_event_types() {
        assert!(valid_event_type("*"));
        assert!(valid_event_type("push"));
        assert!(!valid_event_type(""));
        assert!(!valid_event_type("pushes"));
    }

    /// Every legacy event class (`app/models/hook/event/*_event.rb` in
    /// packages/webhooks and the other packages), except the four whose
    /// registration depends on the deployment (see [`REGISTRY`]).
    #[test]
    fn registry_matches_the_legacy_event_classes() {
        const LEGACY: &[&str] = &[
            "autolink", "branch_protection_configuration", "branch_protection_rule", "check_run", "check_suite",
            "close_issue_reference", "code_scanning_alert", "commit_comment", "create", "custom_property",
            "custom_property_values", "delete", "dependabot_alert", "deploy_key", "deployment",
            "deployment_protection_rule", "deployment_review", "deployment_status", "discussion",
            "discussion_comment", "dismissal_request_code_scanning", "dismissal_request_dependabot",
            "dismissal_request_license_compliance", "dismissal_request_secret_scanning",
            "exemption_request_push_ruleset", "exemption_request_secret_scanning", "fork",
            "github_app_authorization", "gollum", "installation", "installation_repositories",
            "installation_target", "issue_comment", "issue_dependencies", "issue_event", "issue_relates_to",
            "issues", "label", "marketplace_purchase", "member", "membership", "merge_group",
            "merge_queue_entry", "meta", "milestone", "organization", "organization_custom_property",
            "organization_custom_property_values", "package", "package_v2", "page", "page_build",
            "personal_access_token_request", "ping", "project", "project_card", "project_column",
            "projects_v2", "projects_v2_item", "projects_v2_status_update", "public", "pull_request",
            "pull_request_review", "pull_request_review_comment", "pull_request_review_thread", "push",
            "reaction", "registry_package", "release", "reminder", "repository",
            "repository_actions_settings", "repository_advanced_security_settings",
            "repository_advisory", "repository_archive_settings", "repository_dispatch",
            "repository_import", "repository_pull_request_settings", "repository_ruleset",
            "repository_topic", "repository_vulnerability_alert", "repository_webhook",
            "secret_scanning_alert", "secret_scanning_alert_location",
            "secret_scanning_public_monitoring_alert", "secret_scanning_scan", "security_advisory",
            "security_and_analysis", "slash_command", "sponsorship", "star", "status", "sub_issues", "team",
            "team_add", "watch", "workflow_dispatch", "workflow_job", "workflow_run",
        ];
        let mut ours: Vec<&str> = REGISTRY.iter().map(|e| e.event_type).collect();
        ours.sort_unstable();
        assert_eq!(ours, LEGACY);
    }

    #[test]
    fn issue_events_are_kept_on_repository_and_organization_hooks() {
        for e in ["issues", "issue_comment", "label", "milestone"] {
            let spec = for_event_type(e).unwrap();
            assert!(spec.supports_target(Repository) && spec.supports_target(Organization), "{e}");
            assert!(!spec.feature_flagged, "{e}");
        }
        assert!(for_event_type("issue_relates_to").unwrap().feature_flagged);
        assert!(for_event_type("marketplace_purchase").unwrap().auto_subscribed);
    }
}
