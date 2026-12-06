//! Webhook events an app may subscribe to.
//!
//! Legacy: `Integration::Events` (packages/apps/app/models/integration/events.rb).
//! Feature-flagged and internal events (events.rb:5-8, :176-184) are not
//! modelled: every event here is treated as available, which matches
//! `include_all_events: true`, the mode used for version validation
//! (integration_version.rb:162-178).

use crate::permissions::Permissions;

/// `SUPPORTED_EVENTS` plus `SUPPORTED_DOTCOM_ONLY_EVENTS` (events.rb:10-98).
/// Dotcom-only events are included; enterprise server builds drop them.
pub const SUPPORTED_EVENTS: &[&str] = &[
    "branch_protection_configuration", "branch_protection_rule", "code_scanning_alert",
    "check_run", "check_suite", "commit_comment", "create", "custom_property",
    "custom_property_values", "discussion", "discussion_comment", "delete", "dependabot_alert",
    "deploy_key", "deployment", "deployment_protection_rule", "deployment_review",
    "deployment_status", "dismissal_request_code_scanning", "dismissal_request_dependabot",
    "dismissal_request_license_compliance", "dismissal_request_secret_scanning",
    "exemption_request_push_ruleset", "exemption_request_secret_scanning", "fork", "gollum",
    "issue_comment", "issues", "installation_target", "label", "milestone", "member",
    "membership", "merge_group", "merge_queue_entry", "meta", "organization",
    "organization_custom_property_values", "page_build", "personal_access_token_request",
    "project", "project_card", "project_column", "projects_v2_item", "projects_v2",
    "projects_v2_status_update", "public", "pull_request", "pull_request_review",
    "pull_request_review_comment", "pull_request_review_thread", "push", "registry_package",
    "release", "reminder", "repository", "repository_dispatch", "repository_ruleset",
    "security_and_analysis", "secret_scanning_alert", "secret_scanning_alert_location",
    "secret_scanning_scan", "star", "status", "team", "team_add", "watch", "workflow_dispatch",
    "workflow_job", "workflow_run",
    // SUPPORTED_DOTCOM_ONLY_EVENTS
    "issue_dependencies", "issue_relates_to", "org_block", "repository_advisory", "sub_issues",
];

/// `RESOURCE_TO_EVENTS` (events.rb:100-127).
pub const RESOURCE_TO_EVENTS: &[(&str, &[&str])] = &[
    ("actions", &["workflow_job", "workflow_run"]),
    ("administration", &["branch_protection_configuration", "branch_protection_rule", "repository_ruleset", "exemption_request_push_ruleset", "member", "security_and_analysis"]),
    ("checks", &["check_suite", "check_run"]),
    ("contents", &["commit_comment", "create", "delete", "fork", "gollum", "push", "release", "repository_dispatch", "workflow_dispatch", "workflow_job", "workflow_run"]),
    ("custom_properties_for_organizations", &["organization_custom_property_values"]),
    ("deployments", &["deployment", "deploy_key", "deployment_protection_rule", "deployment_status", "deployment_review"]),
    ("discussions", &["discussion", "discussion_comment"]),
    ("issues", &["issue_comment", "issue_dependencies", "issue_relates_to", "issues", "milestone", "sub_issues"]),
    ("members", &["member", "membership", "organization", "team", "team_add"]),
    ("merge_queues", &["merge_group"]),
    ("metadata", &["label", "public", "repository", "watch", "star"]),
    ("organization_administration", &["org_block", "repository_ruleset"]),
    ("organization_custom_properties", &["custom_property", "custom_property_values"]),
    ("organization_projects", &["project_card", "project_column", "project", "projects_v2_item", "projects_v2", "projects_v2_status_update"]),
    ("packages", &["registry_package"]),
    ("organization_personal_access_token_requests", &["personal_access_token_request"]),
    ("pages", &["page_build"]),
    ("pull_requests", &["milestone", "pull_request", "pull_request_review", "pull_request_review_comment", "pull_request_review_thread", "reminder", "merge_queue_entry"]),
    ("repository_advisories", &["repository_advisory"]),
    ("repository_projects", &["project_card", "project_column", "project"]),
    ("security_events", &["code_scanning_alert", "dismissal_request_code_scanning"]),
    ("secret_scanning_alerts", &["secret_scanning_alert", "secret_scanning_alert_location", "dismissal_request_secret_scanning", "exemption_request_secret_scanning", "secret_scanning_scan"]),
    ("statuses", &["status"]),
    ("vulnerability_alerts", &["dependabot_alert", "dismissal_request_dependabot"]),
    ("license_compliance_alerts", &["dismissal_request_license_compliance"]),
];

/// `INTEGRATOR_EVENTS` (events.rb:136-140): delivered once per app, not
/// per installation; not inherited by versions or installations.
pub const INTEGRATOR_EVENTS: &[&str] = &["security_advisory", "meta", "installation_target"];

pub fn is_supported(event: &str) -> bool {
    SUPPORTED_EVENTS.contains(&event)
}

pub fn events_for_resource(resource: &str) -> &'static [&'static str] {
    RESOURCE_TO_EVENTS.iter().find(|(r, _)| *r == resource).map(|(_, e)| *e).unwrap_or(&[])
}

/// `resources_for_event` (events.rb:198-200).
pub fn resources_for_event(event: &str) -> Vec<&'static str> {
    RESOURCE_TO_EVENTS.iter().filter(|(_, e)| e.contains(&event)).map(|(r, _)| *r).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventError {
    /// "unsupported: %s" (integration_version.rb:154-160).
    Unsupported(Vec<String>),
    /// "are not supported by permissions: %s" (integration_version.rb:162-178).
    NotSupportedByPermissions(Vec<String>),
}

/// Version event validation, in legacy order. Both checks run.
pub fn validate_events(events: &[String], permissions: &Permissions) -> Vec<EventError> {
    let mut errors = Vec::new();
    let unsupported: Vec<String> = events.iter().filter(|e| !is_supported(e)).cloned().collect();
    if !unsupported.is_empty() {
        errors.push(EventError::Unsupported(unsupported));
    }
    if !events.is_empty() {
        let unmatched: Vec<String> = events
            .iter()
            .filter(|e| !permissions.keys().any(|r| events_for_resource(r).contains(&e.as_str())))
            .cloned()
            .collect();
        if !unmatched.is_empty() {
            errors.push(EventError::NotSupportedByPermissions(unmatched));
        }
    }
    errors
}

/// `Integration#default_events=` drops integrator events from the version
/// (integration.rb:655-657); `default_integrator_events` keeps only them
/// (integration.rb:706, :724).
pub fn split_integrator_events(events: &[String]) -> (Vec<String>, Vec<String>) {
    events.iter().cloned().partition(|e| !INTEGRATOR_EVENTS.contains(&e.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Level;

    #[test]
    fn events_need_matching_permission() {
        let perms: Permissions = [("contents".to_string(), Level::Read)].into();
        assert!(validate_events(&["push".into()], &perms).is_empty());
        assert_eq!(
            validate_events(&["issues".into(), "bogus".into()], &perms),
            vec![
                EventError::Unsupported(vec!["bogus".into()]),
                EventError::NotSupportedByPermissions(vec!["issues".into(), "bogus".into()]),
            ]
        );
        assert_eq!(resources_for_event("milestone"), vec!["issues", "pull_requests"]);
        let (normal, integrator) = split_integrator_events(&["meta".into(), "push".into()]);
        assert_eq!((normal, integrator), (vec!["push".to_string()], vec!["meta".to_string()]));
    }
}
