//! API field allowlists, verbatim from `lib/audit/fields.rb`
//! (`Audit::Fields::LISTS`, "maintained at audit-log-allowlists"). The
//! legacy lists repeat `require_code_owner_review`,
//! `required_approving_review_count` and `user`; they appear once here.
//! Per-action lists are expressed in [`crate::catalog`] as additions to or
//! removals from one of these bases (`LISTS[action] || LISTS[prefix] ||
//! LISTS["default"]`, `app/view_models/audit_log/audit_log_entry_view.rb:92`).
//!
//! Neither list has `actor_ip`, `actor_location`, `user_agent` aside,
//! `external_identity_*`, `from`, `note` or `staff_actor`: those are never
//! shown on cloud, except `actor_ip` under the disclosure rules in
//! [`crate::redact`].

/// `LISTS["default"]` (fields.rb:23278).
pub const DEFAULT: &[&str] = &[
    "@timestamp", "_document_id", "action", "actions_cache_id", "actions_cache_key",
    "actions_cache_scope", "actions_cache_version", "active", "active_was", "actor", "actor_id",
    "actor_is_agent", "actor_is_bot", "admin_enforced", "alert_number",
    "allow_deletions_enforcement_level", "allow_force_pushes_enforcement_level",
    "authorized_actor_names", "base_role", "blocked_user", "branch", "business", "business_id",
    "calling_workflow_refs", "calling_workflow_shas", "cancelled_at", "category", "check_run_id",
    "completed_at", "conclusion", "config", "config_was", "content_type", "create_protected",
    "created_at", "credential_regenerated", "credential_revoked", "custom_pattern",
    "deploy_key_fingerprint", "dismiss_comment", "dismiss_reason", "dismiss_stale_reviews_on_push",
    "emoji", "enablement", "enforcement_level", "enterprise_team", "enterprise_team_id",
    "environment_name", "event", "events", "events_were", "explanation", "fingerprint",
    "from_business", "ghsa_id", "hashed_token", "head_branch", "head_sha", "hook_id",
    "ignore_approvals_from_contributors", "imposer_repo", "imposer_workflow_sha", "integration",
    "invitation_id", "invitee_email", "ip_allow_list_entry", "is_hosted_runner", "issuer",
    "job_name", "job_workflow_ref", "key", "limited_availability",
    "linear_history_requirement_enforcement_level", "lock_allows_fetch_and_merge",
    "lock_branch_enforcement_level", "manager", "marketplace_listing", "marketplace_listing_plan",
    "merge_queue_enforcement_level", "message", "name", "network_configuration_id", "new_policy",
    "new_repo_base_role", "new_repo_permission", "number", "oauth_application",
    "oauth_application_id", "oauth_application_name", "old_base_role", "old_message", "old_name",
    "old_permission", "old_permissions", "old_policy", "old_repo_base_role", "old_repo_permission",
    "old_role_permissions", "old_user", "openssh_public_key", "operation_type", "org", "org_id",
    "organization_names", "organization_upgrade", "origin_repository", "owner", "owner_type",
    "permission", "previous_visibility", "primary_category", "programmatic_access_type",
    "public_repo", "pull_request_id", "pull_request_reviews_enforcement_level",
    "pull_request_title", "pull_request_url", "read_only", "repo", "repo_id", "repositories_added",
    "repositories_added_names", "repositories_removed", "repositories_removed_names", "repository",
    "repository_id", "repository_selection", "request_access_security_header", "request_cancelled",
    "request_id", "requested_permissions", "require_code_owner_review",
    "require_last_push_approval", "required_approving_review_count",
    "required_deployments_enforcement_level", "required_review_thread_resolution_enforcement_level",
    "required_status_checks_enforcement_level", "rerun_type", "resolution", "revoked_permissions",
    "role_permissions", "run_attempt", "run_number", "runner_group_allow_public", "runner_group_id",
    "runner_group_name", "runner_group_restricted_to_workflows",
    "runner_group_selected_workflow_refs", "runner_id", "runner_labels", "runner_name",
    "runner_owner_type", "seats_plan_type", "seats_plan_type_was", "secondary_category",
    "secrets_passed", "set_default_workflow_permissions", "set_workflow_permission_can_approve_pr",
    "signature_requirement_enforcement_level", "source_version", "sponsors_listing_id", "sso_url",
    "started_at", "strict_required_status_checks_policy", "target_login", "target_version", "team",
    "team_type", "title", "to_business", "token_id", "token_scopes", "tool", "topic", "trigger_id",
    "updated_access_policy", "updated_allowed_types", "updated_gitvault_owned_allowed",
    "updated_patterns", "updated_verified_allowed", "user", "user_agent", "user_id",
    "user_programmatic_access_name", "user_programmatic_access_request_id", "visibility",
    "workflow_id", "workflow_run_id",
];

/// `LISTS["git"]` (fields.rb:28919): `git.clone`, `git.fetch`, `git.push`.
pub const GIT: &[&str] = &[
    "@timestamp", "_document_id", "action", "actor", "actor_id", "business", "business_id",
    "external_id", "hashed_token", "org", "org_id", "programmatic_access_type", "repo", "repo_id",
    "repository", "repository_id", "repository_public", "request_access_security_header",
    "request_id", "token_id", "token_scopes", "transport_protocol", "transport_protocol_name",
    "user", "user_agent", "user_id",
];
