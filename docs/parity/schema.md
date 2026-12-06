# Schema parity: legacy dumps to `schemas/`

Unit 1a, the schema baseline. Source: `/work/decoded/db/*-structure.sql`, `schema-domains.yml`
(domain), `tableowners.yaml` (team), `topology` and `vschema/` (sharding). See fundamental 03.

## Ported domains

| Domain (= keyspace) | Owner | Sharding | Source dump | Tables |
|---|---|---|---|---|
| `usersd` | users | none | `structure.sql` | users, user_emails, teams, businesses, business_organization_memberships, public_org_members, organization_invitations, team_invitations, enterprise_teams, enterprise_team_memberships, organization_orchestrations, organization_membership_entries, followers |
| `accounts` | enterprise_accounts | none | `accounts-structure.sql` | business_intents, business_orchestrations, enterprise_team_migrations, team_orchestrations |
| `iam_abilities` | roles_and_permissions | none | `abilities-structure.sql` | abilities, roles, role_permissions, user_roles, apps_key_values |
| `iam` | roles_and_permissions | none | `iam-structure.sql` | fine_grained_permissions, abilities_permissions_routing |
| `permissions` | apps | none | `permissions-structure.sql` | permissions, organization/user programmatic access grants and requests, user_programmatic_accesses |
| `repositories` | repos_platform | none | `repositories-structure.sql` | 17 core tables (see below); 62 deferred |
| `repositories_pushes` | repos | repository_id | (new, fundamental 01/08) | ref_history, outbox (not legacy tables) |

## Conventions used in the baselines

- DDL is copied verbatim from the dumps: column types, defaults, indexes, unique keys,
  charsets and collations (`utf8mb4_unicode_520_ci`, and `utf8mb3` where legacy has it).
  Removed: `DROP TABLE IF EXISTS`, `AUTO_INCREMENT=N` counters, `schema_migrations`.
- Domain names follow `schema-domains.yml` so they map 1:1 to keyspaces. There is no
  `organizations` table: organizations and users share `users` (STI `type` column), and
  `organizations_key_values` etc. are deferred.
- `fine_grained_permissions` is in both `abilities-structure.sql` and `iam-structure.sql`
  (identical DDL). `schema-domains.yml` puts it in `iam`, so it is ported only there.
- `*_id_ks_idx` tables (issues/PRs) are Vitess lookup-vindex backing tables; not ported.

## Issues and pull requests: proposed owner

Legacy keeps issues and PRs in one keyspace, `issues_pull_requests` (sharded `-80`/`80-`,
`vschema/issues-pull-requests.json`), with `tableowners.yaml` split between
`gitvault/issues` and `gitvault/pull_requests`. Shared tables (`issues` rows back every PR,
plus `issue_comments`, `issue_events`, `labels`, `issues_labels`, `assignments`,
`milestones`, `cross_references`, reactions, `user_content_edits`-style edit tables) cannot be
split without cross-keyspace joins.

**Proposal:** one domain `schemas/issues_pull_requests/`, sharded by `repository_id`, owner
`issues` for the whole keyspace; `pull_requests` team is a named co-owner of the
`pull_request*`, `review_*`, `auto_merge_requests`, `merge_commit_requests` and
`ref_update_requests` tables (a per-table `co_owner` field in `schema.toml`). Not ported in 1a.

Tables in the set (255): `agent_assignments`, `agent_assignments_id_ks_idx`, `agent_assignments_id_seq`, `archived_pull_request_review_comments`, `archived_pull_request_review_comments_id_ks_idx`, `archived_pull_request_review_comments_id_seq`, `archived_pull_request_review_points`, `archived_pull_request_review_points_id_ks_idx`, `archived_pull_request_review_points_id_seq`, `archived_pull_request_review_threads`, `archived_pull_request_review_threads_id_ks_idx`, `archived_pull_request_review_threads_id_seq`, `archived_pull_request_reviews`, `archived_pull_request_reviews_id_ks_idx`, `archived_pull_request_reviews_id_seq`, `archived_pull_request_reviews_review_requests`, `archived_pull_request_reviews_review_requests_id_ks_idx`, `archived_pull_request_reviews_review_requests_id_seq`, `archived_pull_request_updates`, `archived_pull_request_updates_id_ks_idx`, `archived_pull_request_updates_id_seq`, `archived_pull_requests`, `archived_pull_requests_id_ks_idx`, `archived_pull_requests_id_seq`, `assignments`, `assignments_id_ks_idx`, `assignments_id_seq`, `auto_merge_requests`, `auto_merge_requests_id_ks_idx`, `auto_merge_requests_id_seq`, `automated_review_comments`, `automated_review_comments_id_seq`, `code_scanning_review_comments`, `code_scanning_review_comments_id_ks_idx`, `code_scanning_review_comments_id_seq`, `commit_comment_edits`, `commit_comment_edits_id_ks_idx`, `commit_comment_edits_id_seq`, `commit_comment_edits_on_user_content_edit_id_ks_idx`, `commit_comment_reactions`, `commit_comment_reactions_id_ks_idx`, `commit_comment_reactions_id_seq`, `commit_comments`, `commit_comments_id_ks_idx`, `commit_comments_id_seq`, `copilot_code_review_comment_feedback_choices`, `copilot_code_review_comment_feedback_choices_id_ks_idx`, `copilot_code_review_comment_feedback_choices_id_seq`, `copilot_code_review_comment_feedbacks`, `copilot_code_review_comment_feedbacks_id_ks_idx`, `copilot_code_review_comment_feedbacks_id_seq`, `copilot_code_review_comments`, `copilot_code_review_comments_id_ks_idx`, `copilot_code_review_comments_id_seq`, `copilot_code_review_orchestrations`, `copilot_code_review_orchestrations_id_ks_idx`, `copilot_code_review_orchestrations_id_seq`, `cross_references`, `cross_references_id_ks_idx`, `cross_references_id_seq`, `deployment_statuses`, `deployment_statuses_id_ks_idx`, `deployment_statuses_id_seq`, `deployments`, `deployments_id_ks_idx`, `deployments_id_seq`, `duplicate_issues`, `duplicate_issues_id_ks_idx`, `duplicate_issues_id_seq`, `ipr_key_values`, `ipr_live_migration_source_versions_id_seq`, `issue_blob_references`, `issue_blob_references_id_ks_idx`, `issue_blob_references_id_seq`, `issue_comment_edits`, `issue_comment_edits_id_ks_idx`, `issue_comment_edits_id_seq`, `issue_comment_edits_on_user_content_edit_id_ks_idx`, `issue_comment_meta_data_blobs`, `issue_comment_meta_data_blobs_id_ks_idx`, `issue_comment_meta_data_blobs_id_seq`, `issue_comment_orchestrations`, `issue_comment_orchestrations_id_ks_idx`, `issue_comment_orchestrations_id_seq`, `issue_comment_reactions`, `issue_comment_reactions_id_ks_idx`, `issue_comment_reactions_id_seq`, `issue_comments`, `issue_comments_id_ks_idx`, `issue_comments_id_seq`, `issue_dependencies`, `issue_dependencies_id_ks_idx`, `issue_dependencies_id_seq`, `issue_dependency_lists`, `issue_dependency_lists_id_ks_idx`, `issue_dependency_lists_id_seq`, `issue_dependency_orchestrations_id_seq`, `issue_edits`, `issue_edits_id_ks_idx`, `issue_edits_id_seq`, `issue_edits_on_user_content_edit_id_ks_idx`, `issue_event_authors`, `issue_event_authors_id_ks_idx`, `issue_event_authors_id_seq`, `issue_event_details`, `issue_event_details_id_ks_idx`, `issue_event_details_id_seq`, `issue_events`, `issue_events_id_ks_idx`, `issue_events_id_seq`, `issue_field_options`, `issue_field_options_id_ks_idx`, `issue_field_options_id_seq`, `issue_field_values`, `issue_field_values_id_ks_idx`, `issue_field_values_id_seq`, `issue_fields`, `issue_fields_id_ks_idx`, `issue_fields_id_seq`, `issue_imports`, `issue_imports_id_ks_idx`, `issue_imports_id_seq`, `issue_links`, `issue_links_id_ks_idx`, `issue_links_id_seq`, `issue_mention_events`, `issue_mention_events_id_ks_idx`, `issue_mention_events_id_seq`, `issue_orchestrations`, `issue_orchestrations_id_ks_idx`, `issue_orchestrations_id_seq`, `issue_priorities`, `issue_priorities_id_ks_idx`, `issue_priorities_id_seq`, `issue_reactions`, `issue_reactions_id_ks_idx`, `issue_reactions_id_seq`, `issue_types`, `issue_types_id_ks_idx`, `issue_types_id_seq`, `issue_update_intents`, `issue_update_intents_id_ks_idx`, `issue_update_intents_id_seq`, `issues_id_ks_idx`, `issues_id_seq`, `issues_labels`, `issues_labels_id_ks_idx`, `issues_labels_id_seq`, `labels`, `labels_id_ks_idx`, `labels_id_seq`, `last_seen_pull_request_revisions`, `last_seen_pull_request_revisions_id_ks_idx`, `last_seen_pull_request_revisions_id_seq`, `merge_commit_requests`, `milestones`, `milestones_id_ks_idx`, `milestones_id_seq`, `pinned_issue_comments`, `pinned_issue_comments_id_ks_idx`, `pinned_issue_comments_id_seq`, `planning_templates`, `planning_templates_id_ks_idx`, `planning_templates_id_seq`, `planning_templates_pinned_fields`, `planning_templates_pinned_fields_id_ks_idx`, `planning_templates_pinned_fields_id_seq`, `planning_templates_type_fields_mapping_id_ks_idx`, `planning_templates_type_fields_mapping_id_seq`, `planning_templates_type_fields_mappings`, `pull_request_conflicts`, `pull_request_conflicts_id_ks_idx`, `pull_request_conflicts_id_seq`, `pull_request_last_pushes`, `pull_request_last_pushes_id_ks_idx`, `pull_request_last_pushes_id_seq`, `pull_request_orchestrations`, `pull_request_orchestrations_id_ks_idx`, `pull_request_orchestrations_id_seq`, `pull_request_review_comment_edits`, `pull_request_review_comment_edits_id_ks_idx`, `pull_request_review_comment_edits_id_seq`, `pull_request_review_comment_edits_on_user_content_edit_id_ks_idx`, `pull_request_review_comment_orchestrations`, `pull_request_review_comment_orchestrations_id_ks_idx`, `pull_request_review_comment_orchestrations_id_seq`, `pull_request_review_comment_reactions`, `pull_request_review_comment_reactions_id_ks_idx`, `pull_request_review_comment_reactions_id_seq`, `pull_request_review_comments`, `pull_request_review_comments_id_ks_idx`, `pull_request_review_comments_id_seq`, `pull_request_review_edits`, `pull_request_review_edits_id_ks_idx`, `pull_request_review_edits_id_seq`, `pull_request_review_edits_on_user_content_edit_id_ks_idx`, `pull_request_review_orchestrations`, `pull_request_review_orchestrations_id_ks_idx`, `pull_request_review_orchestrations_id_seq`, `pull_request_review_points`, `pull_request_review_points_id_ks_idx`, `pull_request_review_points_id_seq`, `pull_request_review_reactions`, `pull_request_review_reactions_id_ks_idx`, `pull_request_review_reactions_id_seq`, `pull_request_review_threads`, `pull_request_review_threads_id_ks_idx`, `pull_request_review_threads_id_seq`, `pull_request_reviews`, `pull_request_reviews_id_ks_idx`, `pull_request_reviews_id_seq`, `pull_request_reviews_review_requests`, `pull_request_reviews_review_requests_id_ks_idx`, `pull_request_reviews_review_requests_id_seq`, `pull_request_sources`, `pull_request_sources_id_ks_idx`, `pull_request_sources_id_seq`, `pull_request_stack_entries`, `pull_request_stack_entries_id_ks_idx`, `pull_request_stack_entries_id_seq`, `pull_request_stacks`, `pull_request_stacks_id_ks_idx`, `pull_request_stacks_id_seq`, `pull_request_updates`, `pull_request_updates_id_ks_idx`, `pull_request_updates_id_seq`, `pull_requests`, `pull_requests_head_repository_id_ks_idx`, `pull_requests_id_ks_idx`, `pull_requests_id_seq`, `repository_issue_types`, `repository_issue_types_id_ks_idx`, `repository_issue_types_id_seq`, `repository_milestones_sequences`, `repository_milestones_sequences_id_ks_idx`, `repository_milestones_sequences_id_seq`, `repository_search_shortcuts`, `repository_search_shortcuts_id_ks_idx`, `repository_search_shortcuts_id_seq`, `review_request_reasons`, `review_request_reasons_id_ks_idx`, `review_request_reasons_id_seq`, `review_requests`, `review_requests_id_ks_idx`, `review_requests_id_seq`, `sub_issue_lists`, `sub_issue_lists_id_ks_idx`, `sub_issue_lists_id_seq`, `sub_issues`, `sub_issues_id_ks_idx`, `sub_issues_id_seq`, `user_selectable_usages`, `user_selectable_usages_id_ks_idx`, `user_selectable_usages_id_seq`, `views_id_seq`

## Every table

Status counts: deferred: 1222, dropped: 96, ported: 47.
Domain is the ported domain if ported, else the legacy `schema-domains.yml` domain.

| Table | Domain | Legacy owner | Status | Legacy dump(s) |
|---|---|---|---|---|
| `abilities` | iam_abilities | gitvault/roles_and_permissions | ported | abilities-structure.sql |
| `abilities_permissions_routing` | iam | gitvault/roles_and_permissions | ported | iam-structure.sql |
| `abuse_reports` | repositories_collab | gitvault/community_and_safety | deferred | collab-structure.sql |
| `achievement_progressions` | achievements | gitvault/achievements | deferred | collab-structure.sql |
| `achievements` | achievements | gitvault/achievements | deferred | collab-structure.sql |
| `action_packages_metadata` | repositories_collab | gitvault/actions | deferred | collab-structure.sql |
| `actions_allowlists` | users_collab | gitvault/actions | deferred | collab-structure.sql |
| `actions_cache_usages` | billing | gitvault/actions_cache | deferred | billing-structure.sql |
| `actions_cache_usages_id_seq` | billing | gitvault/actions_cache | deferred | vt-structure.sql |
| `actions_key_values` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `actions_key_values_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `actions_rule_conditions` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `actions_rule_configurations` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `actions_ruleset_bypass_actors` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `actions_ruleset_histories` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `actions_rulesets` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `acv_contributors` | repositories_collab | gitvault/profiles | deferred | collab-structure.sql |
| `advisory_credits` | repositories_collab | gitvault/repo_advisories | deferred | collab-structure.sql |
| `advisory_database_key_values` | repositories_notify | gitvault/advisory_database | deferred | notify-structure.sql |
| `agent_assignments` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `agent_assignments_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `agent_assignments_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `agent_session_finished_notifications` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-mission-control | deferred | copilot-structure.sql |
| `allowed_action_patterns` | users_collab | gitvault/actions | deferred | collab-structure.sql |
| `allowed_secrets` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `allowed_stacks_patterns` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `apple_subscriptions` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `application_callback_urls` | users_collab | gitvault/apps | deferred | collab-structure.sql |
| `applied_discussion_labels` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `apps_key_values` | iam_abilities | gitvault/apps | ported | abilities-structure.sql |
| `archived_project_cards` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_project_columns` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_project_repository_links` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_project_workflow_actions` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_project_workflows` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_projects` | projects | gitvault/projects_classic | deferred | structure.sql |
| `archived_pull_request_review_comments` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_review_comments_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_review_comments_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_request_review_points` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_review_points_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_review_points_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_request_review_threads` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_review_threads_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_review_threads_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_request_reviews` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_reviews_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_reviews_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_request_reviews_review_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_reviews_review_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_reviews_review_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_request_updates` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_request_updates_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_request_updates_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `archived_pull_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `archived_pull_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `archived_pull_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `artifact_cluster_jobs` | artifact_registry (from dump; not in schema-domains.yml) | gitvault/artifact_registry | deferred | artifact-registry-structure.sql |
| `artifact_deployment_record_tags` | artifact_registry (from dump; not in schema-domains.yml) | gitvault/artifact_registry | deferred | artifact-registry-structure.sql |
| `artifact_deployment_records` | artifact_registry (from dump; not in schema-domains.yml) | gitvault/artifact_registry | deferred | artifact-registry-structure.sql |
| `artifact_metadata` | artifact_registry (from dump; not in schema-domains.yml) | gitvault/artifact_registry | deferred | artifact-registry-structure.sql |
| `artifact_storage_records` | artifact_registry (from dump; not in schema-domains.yml) | gitvault/artifact_registry | deferred | artifact-registry-structure.sql |
| `artifacts` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `artifacts_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `artifacts_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `asset_activities` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_actor_activities` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_actor_statuses` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_archives` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_key_values` | asset_key_values | gitvault/lfs | deferred | assets-structure.sql |
| `asset_references` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_statuses` | assets | gitvault/lfs | deferred | structure.sql |
| `asset_sync_statuses` | assets | gitvault/lfs | deferred | structure.sql |
| `assets` | assets | gitvault/lfs | deferred | structure.sql |
| `assignments` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `assignments_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `assignments_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `attachments` | asset_objects | gitvault/issues | deferred | structure.sql |
| `attribution_invitations` | users_collab | gitvault/import_export | deferred | collab-structure.sql |
| `audit_enterprise_public_monitoring_alerts` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `audit_log_async_queries` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_azure_blob_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_azure_hubs_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_datadog_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_exports` | users | gitvault/audit_logs | deferred | structure.sql |
| `audit_log_git_event_exports` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_google_cloud_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_hec_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_microsoft_agent365_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_microsoft_purview_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_s3_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_settings` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_splunk_sink_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_stream_configurations` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_log_web_exports` | users_collab | gitvault/audit_logs | deferred | collab-structure.sql |
| `audit_secret_scanning_pattern_overrides` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `audit_token_scan_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `authentic_commits` | repositories_pushes | gitvault/commit_attribution | deferred | repositories-pushes-structure.sql |
| `authenticated_devices` | users_ballast | gitvault/account_login | deferred | ballast-structure.sql |
| `authentication_key_values` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `authentication_limit_whitelist_entries` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `authentication_records` | users_ballast | gitvault/account_login | deferred | ballast-structure.sql |
| `authentication_tokens` | lodge (from dump; not in schema-domains.yml) | gitvault/account_login | deferred | lodge-structure.sql |
| `auto_merge_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `auto_merge_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `auto_merge_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `automated_review_comments` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `automated_review_comments_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `avatars` | users | gitvault/data_infrastructure | deferred | structure.sql |
| `badges` | badges | gitvault/profiles | deferred | collab-structure.sql |
| `billing_disputes` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `billing_external_emails` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `billing_key_values` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `billing_payouts_ledger_discrepancies` | billing | gitvault/gitvault_sponsors | deferred | billing-structure.sql |
| `billing_payouts_ledger_entries` | billing | gitvault/gitvault_sponsors | deferred | billing-structure.sql |
| `billing_platform_enabled_products` | users | gitvault/metered_billing_data | deferred | structure.sql |
| `billing_prepaid_metered_usage_refills` | billing | gitvault/metered_billing_data | deferred | billing-structure.sql |
| `billing_sales_serve_plan_subscriptions` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `billing_transaction_line_items` | users | gitvault/billing_core | deferred | structure.sql |
| `billing_transaction_notes` | users | gitvault/billing_core | deferred | structure.sql |
| `billing_transaction_statuses` | users | gitvault/billing_core | deferred | structure.sql |
| `billing_transaction_tax_items` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `billing_transactions` | users | gitvault/billing_core | deferred | structure.sql |
| `blacklisted_payment_methods` | users | gitvault/deprecated_spam_tools | deferred | structure.sql |
| `branch_actor_allowances` | repositories | gitvault/branch_protection_rule | ported | repositories-structure.sql |
| `branch_issue_references` | repositories_collab | gitvault/issues | deferred | collab-structure.sql |
| `bulk_dmca_takedown_repositories` | repositories_collab | gitvault/repos_platform | deferred | collab-structure.sql |
| `bulk_dmca_takedowns` | repositories_collab | gitvault/repos_platform | deferred | collab-structure.sql |
| `bulk_sponsorship_imports` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `bulk_sponsorship_tier_selections` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `bundled_license_assignments` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `business_condition_expressions` | lodge (from dump; not in schema-domains.yml) | gitvault/oauth | deferred | lodge-structure.sql |
| `business_credential_authorizations` | authnd (from dump; not in schema-domains.yml) | gitvault/external_identities | deferred | authnd-structure.sql |
| `business_footer_links` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `business_in_product_messaging_subscriptions` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `business_intents` | accounts | gitvault/enterprise_accounts | ported | accounts-structure.sql |
| `business_license_consumption_exports` | users | gitvault/licensing | deferred | structure.sql |
| `business_license_usages` | users | gitvault/licensing | deferred | structure.sql |
| `business_member_invitations` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `business_oidc_providers` | authentication | gitvault/external_identities | deferred | authnd-structure.sql |
| `business_orchestrations` | accounts | gitvault/enterprise_accounts | ported | accounts-structure.sql |
| `business_organization_invitations` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `business_organization_memberships` | usersd | gitvault/enterprise_accounts | ported | structure.sql |
| `business_organization_transfers` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `business_report_exports` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `business_saml_provider_test_settings` | users | gitvault/external_auth | deferred | structure.sql |
| `business_saml_providers` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `business_setting_rules` | lodge (from dump; not in schema-domains.yml) | gitvault/oauth | deferred | lodge-structure.sql |
| `business_settings` | lodge (from dump; not in schema-domains.yml) | gitvault/oauth | deferred | lodge-structure.sql |
| `business_startups_programs` | users | gitvault/gitvault_startups | deferred | structure.sql |
| `business_team_org_assignments` | structure.sql (from dump; not in schema-domains.yml) | gitvault/enterprise_teams | deferred | structure.sql |
| `business_user_accounts` | users_collab | gitvault/enterprise_accounts | deferred | collab-structure.sql |
| `businesses` | usersd | gitvault/enterprise_accounts | ported | structure.sql |
| `cache_storage_policies` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `cas_mappings` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `check_annotations` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_annotations_id_keyspace_idx` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_annotations_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `check_runs` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_runs_id_keyspace_idx` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_runs_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `check_steps` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_steps_id_keyspace_idx` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_steps_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `check_suite_retention` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_suite_retention_id_ks_idx` | repositories_actions_checks | gitvault/checks_api | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `check_suite_retention_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `check_suites` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_suites_id_keyspace_idx` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `check_suites_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `classroom_assignments` | classroom | gitvault/classroom | deferred | structure.sql |
| `classroom_classrooms` | classroom | gitvault/classroom | deferred | structure.sql |
| `classroom_instructors` | classroom | gitvault/classroom | deferred | structure.sql |
| `classroom_repositories` | repositories | gitvault/classroom | deferred | repositories-structure.sql |
| `classroom_users` | users | gitvault/classroom | deferred | structure.sql |
| `close_issue_references` | repositories_collab | gitvault/issues | deferred | collab-structure.sql |
| `code_quality_condition_expressions` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/code_quality | deferred | security-products-enablement-structure.sql |
| `code_quality_setting_rules` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/code_quality | deferred | security-products-enablement-structure.sql |
| `code_quality_settings` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/code_quality | deferred | security-products-enablement-structure.sql |
| `code_scanning_alert_links_id_seq` | repositories_actions_checks | gitvault/code_scanning | deferred | vt-structure.sql |
| `code_scanning_alerts` | repositories_actions_checks | gitvault/code_scanning | deferred | repositories-actions-checks-structure.sql |
| `code_scanning_alerts_id_keyspace_idx` | repositories_actions_checks | gitvault/code_scanning | deferred | repositories-actions-checks-structure.sql |
| `code_scanning_alerts_id_seq` | repositories_actions_checks | gitvault/code_scanning | deferred | vt-structure.sql |
| `code_scanning_assessment_repositories` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `code_scanning_assessment_results` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `code_scanning_assessments` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `code_scanning_check_suites` | repositories_actions_checks | gitvault/code_scanning | deferred | repositories-actions-checks-structure.sql |
| `code_scanning_check_suites_id_keyspace_idx` | repositories_actions_checks | gitvault/code_scanning | deferred | repositories-actions-checks-structure.sql |
| `code_scanning_check_suites_id_seq` | repositories_actions_checks | gitvault/code_scanning | deferred | vt-structure.sql |
| `code_scanning_key_values` | repositories_notify | gitvault/code_scanning | deferred | notify-structure.sql |
| `code_scanning_org_configurations` | repositories_notify | gitvault/code_scanning | deferred | notify-structure.sql |
| `code_scanning_review_comments` | issues_pull_requests | gitvault/code_scanning | deferred | issues-pull-requests-structure.sql |
| `code_scanning_review_comments_id_ks_idx` | issues_pull_requests | gitvault/code_scanning | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `code_scanning_review_comments_id_seq` | issues_pull_requests | gitvault/code_scanning | deferred | vt-structure.sql |
| `codeql_bulk_builder_configs` | remote_queries | gitvault/code_scanning_multi_repository_variant_analysis | deferred | structure.sql |
| `codeql_databases` | remote_queries | gitvault/code_scanning_multi_repository_variant_analysis | deferred | structure.sql |
| `codeql_variant_analyses` | remote_queries | gitvault/code_scanning_multi_repository_variant_analysis | deferred | structure.sql |
| `codeql_variant_analysis_repo_tasks` | remote_queries | gitvault/code_scanning_multi_repository_variant_analysis | deferred | structure.sql |
| `codespace_allowed_permissions` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_async_operations` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_billing_entries` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_configuration_locations` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_configurations` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_notification_users` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_template_billing_entries` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_template_creation_schedules` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_prebuild_templates` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_unprocessed_billing_messages` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespace_usage_records` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespaces_key_values` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespaces_repository_authorizations` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `codespaces_site_scoped_integration_installations` | integrations_lodge | gitvault/apps | deferred | lodge-structure.sql |
| `cold_networks` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `collection_items` | explore | gitvault/explore | deferred | ballast-structure.sql |
| `collection_urls` | explore | gitvault/explore | deferred | ballast-structure.sql |
| `collection_videos` | explore | gitvault/explore | deferred | ballast-structure.sql |
| `collections` | explore | gitvault/explore | deferred | ballast-structure.sql |
| `commit_comment_edits` | issues_pull_requests | gitvault/commit_comment | deferred | issues-pull-requests-structure.sql |
| `commit_comment_edits_id_ks_idx` | issues_pull_requests | gitvault/commit_comment | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `commit_comment_edits_id_seq` | issues_pull_requests | gitvault/commit_comment | deferred | vt-structure.sql |
| `commit_comment_edits_on_user_content_edit_id_ks_idx` | issues_pull_requests | gitvault/commit_comment | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `commit_comment_reactions` | issues_pull_requests | gitvault/commit_comment | deferred | issues-pull-requests-structure.sql |
| `commit_comment_reactions_id_ks_idx` | issues_pull_requests | gitvault/commit_comment | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `commit_comment_reactions_id_seq` | issues_pull_requests | gitvault/commit_comment | deferred | vt-structure.sql |
| `commit_comments` | issues_pull_requests | gitvault/commit_comment | deferred | issues-pull-requests-structure.sql |
| `commit_comments_id_ks_idx` | issues_pull_requests | gitvault/commit_comment | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `commit_comments_id_seq` | issues_pull_requests | gitvault/commit_comment | deferred | vt-structure.sql |
| `commit_contribution_summaries` | repositories_collab | gitvault/profiles | deferred | collab-structure.sql |
| `commit_contributions` | repositories_collab | gitvault/profiles | deferred | collab-structure.sql |
| `commit_rollups` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `commit_rollups_id_keyspace_idx` | repositories_actions_checks | gitvault/checks_api | deferred | repositories-actions-checks-structure.sql |
| `commit_rollups_id_seq` | repositories_actions_checks | gitvault/checks_api | deferred | vt-structure.sql |
| `community_insights_daily_counts` | repositories_collab | gitvault/discussions | deferred | collab-structure.sql |
| `community_profiles` | repositories | gitvault/community_and_safety | deferred | repositories-structure.sql |
| `companies` | users | gitvault/billing_core | deferred | structure.sql |
| `companies_users` | users | gitvault/orgs | deferred | structure.sql |
| `compliance_reports` | users_collab | gitvault/compliance_reports | deferred | collab-structure.sql |
| `compromised_password_datasources` | compromised_passwords | gitvault/account_login | deferred | collab-structure.sql |
| `compromised_passwords` | compromised_passwords | gitvault/account_login | deferred | collab-structure.sql |
| `configuration_entries` | configuration_entries | gitvault/core_utilities | deferred | configurations-structure.sql |
| `connect_key_values` | users | gitvault/gitvault_connect | deferred | structure.sql |
| `contacts` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `content_reference_attachments` | repositories_ballast | gitvault/extensibility | deferred | ballast-structure.sql |
| `content_references` | repositories_ballast | gitvault/extensibility | deferred | ballast-structure.sql |
| `copilot_activities` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_activity_histories` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_administrative_blocks` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_agent_sessions` | copilot (from dump; not in schema-domains.yml) | gitvault/agent-control-plane | deferred | copilot-structure.sql |
| `copilot_anthropic_user_profiles` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_authentication_histories` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_authentications` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_business_trials` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_chat_attachments` | copilot | gitvault/copilot-dotcom-chat-vision | deferred | copilot-structure.sql |
| `copilot_code_review_comment_feedback_choices` | issues_pull_requests | gitvault/copilot-code-review | deferred | issues-pull-requests-structure.sql |
| `copilot_code_review_comment_feedback_choices_id_ks_idx` | issues_pull_requests | gitvault/copilot-code-review | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `copilot_code_review_comment_feedback_choices_id_seq` | issues_pull_requests | gitvault/copilot-code-review | deferred | vt-structure.sql |
| `copilot_code_review_comment_feedbacks` | issues_pull_requests | gitvault/copilot-code-review | deferred | issues-pull-requests-structure.sql |
| `copilot_code_review_comment_feedbacks_id_ks_idx` | issues_pull_requests | gitvault/copilot-code-review | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `copilot_code_review_comment_feedbacks_id_seq` | issues_pull_requests | gitvault/copilot-code-review | deferred | vt-structure.sql |
| `copilot_code_review_comments` | issues_pull_requests | gitvault/copilot-code-review | deferred | issues-pull-requests-structure.sql |
| `copilot_code_review_comments_id_ks_idx` | issues_pull_requests | gitvault/copilot-code-review | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `copilot_code_review_comments_id_seq` | issues_pull_requests | gitvault/copilot-code-review | deferred | vt-structure.sql |
| `copilot_code_review_firewall_allowlist_rules` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_firewall_allowlists` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_orchestrations` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `copilot_code_review_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `copilot_code_review_orchestrations_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `copilot_code_review_org_enablements` | copilot | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_repo_enablements` | copilot | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_repository_approval_settings` | copilot | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_repository_settings` | copilot | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_code_review_request_efforts` | copilot | gitvault/copilot-code-review | deferred | copilot-structure.sql |
| `copilot_coding_guideline_paths` | copilot | gitvault/copilot-dotcom-chat | deferred | copilot-structure.sql |
| `copilot_coding_guidelines` | copilot | gitvault/copilot-dotcom-chat | deferred | copilot-structure.sql |
| `copilot_completion_feedback` | copilot | gitvault/copilot-dotcom-chat | deferred | copilot-structure.sql |
| `copilot_complimentary_users` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_condition_expressions` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_configurations` | copilot | gitvault/copilot-policies | deferred | copilot-structure.sql |
| `copilot_custom_instructions` | copilot | gitvault/copilot-instructions | deferred | copilot-structure.sql |
| `copilot_custom_keys` | copilot (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | copilot-structure.sql |
| `copilot_custom_model_capabilities` | copilot (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | copilot-structure.sql |
| `copilot_custom_model_rules` | copilot (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | copilot-structure.sql |
| `copilot_custom_models` | copilot (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | copilot-structure.sql |
| `copilot_engaged_oss_repositories` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_engaged_oss_users` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_entity_memberships` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot_metrics | deferred | copilot-structure.sql |
| `copilot_extensions_agreement_signatures` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_firewall_allowlists` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `copilot_ide_notifications` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_ignores` | copilot | gitvault/copilot-controls | deferred | copilot-structure.sql |
| `copilot_indexed_repositories` | copilot | gitvault/blackbird | deferred | copilot-structure.sql |
| `copilot_insights_activities` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot_metrics | deferred | copilot-structure.sql |
| `copilot_key_values` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_limited_users` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_mcp_allowlists` | copilot | gitvault/copilot-ecosystem | deferred | copilot-structure.sql |
| `copilot_memory_repo_enablements` | copilot | gitvault/copilot-agentic-memory | deferred | copilot-structure.sql |
| `copilot_metric_summaries` | copilot | gitvault/copilot_metrics | deferred | copilot-structure.sql |
| `copilot_metrics_report_links` | copilot | gitvault/copilot_metrics | deferred | copilot-structure.sql |
| `copilot_monitored_users` | copilot | gitvault/copilot-content-safety | deferred | copilot-structure.sql |
| `copilot_plg_key_values` | copilot_plg | gitvault/copilot_plg | deferred | copilot-structure.sql |
| `copilot_policies` | copilot | gitvault/copilot-policies | deferred | copilot-structure.sql |
| `copilot_premium_interactions` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_product_license_snapshot_projections` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_public_users` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_required_authorizations` | copilot | gitvault/billing_core | deferred | copilot-structure.sql |
| `copilot_runner_allowlist_rules` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `copilot_runner_allowlists` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `copilot_seat_assignments` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_seat_emissions` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_seat_histories` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_seats` | copilot | gitvault/copilot-access | deferred | copilot-structure.sql |
| `copilot_setting_rules` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_settings` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_shared_threads` | copilot_plg | gitvault/copilot_plg | deferred | copilot-structure.sql |
| `copilot_swe_agent_configuration` | copilot | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `copilot_swe_agent_repo_enablements` | copilot | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `copilot_tech_preview_users` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_usage_metrics` | copilot | gitvault/copilot | deferred | copilot-structure.sql |
| `copilot_user_data_eligibilities` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot | deferred | copilot-structure.sql |
| `coupon_batches` | billing (from dump; not in schema-domains.yml) | gitvault/billing_core | deferred | billing-structure.sql |
| `coupon_product_targets` | billing (from dump; not in schema-domains.yml) | gitvault/billing_core | deferred | billing-structure.sql |
| `coupon_redemptions` | users | gitvault/billing_core | deferred | structure.sql |
| `coupons` | users | gitvault/billing_core | deferred | structure.sql |
| `credit_checks` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `cross_references` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `cross_references_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `cross_references_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `custom_copilot_resources` | copilot | gitvault/copilot-spaces | deferred | copilot-structure.sql |
| `custom_copilots` | copilot | gitvault/copilot-spaces | deferred | copilot-structure.sql |
| `custom_inboxes` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `custom_keys` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `custom_messages` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `custom_models` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `custom_property_definitions` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `custom_property_values` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `customer_accounts` | users | gitvault/billing_core | deferred | structure.sql |
| `customers` | users | gitvault/billing_core | deferred | structure.sql |
| `cve_epss` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `cwe_references` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `cwes` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `dashboard_notices` | users | gitvault/account_management | deferred | structure.sql |
| `dashboard_surface_preferences` | signup_flow (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | signup-flow-structure.sql |
| `datacenters` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `deceased_users` | users_collab | gitvault/community_and_safety | deferred | collab-structure.sql |
| `default_integration_permissions` | users | gitvault/apps | deferred | structure.sql |
| `deleted_discussions` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `deleted_issues` | repositories_collab | gitvault/issues | deferred | collab-structure.sql |
| `demo_repositories` | repositories | gitvault/growth_onboarding | deferred | repositories-structure.sql |
| `dependabot_alerts_states` | notify (from dump; not in schema-domains.yml) | gitvault/security_alerts | deferred | notify-structure.sql |
| `dependabot_autofix_annotations` | repositories_actions_checks | gitvault/dependabot | deferred | repositories-actions-checks-structure.sql |
| `dependabot_autofix_annotations_id_keyspace_idx` | repositories_actions_checks | gitvault/dependabot | deferred | repositories-actions-checks-structure.sql |
| `dependabot_autofix_annotations_id_seq` | repositories_actions_checks | gitvault/dependabot | deferred | vt-structure.sql |
| `dependabot_key_values` | repositories_notify | gitvault/dependabot | deferred | notify-structure.sql |
| `deployment_statuses` | issues_pull_requests | gitvault/deployments | deferred | issues-pull-requests-structure.sql |
| `deployment_statuses_id_ks_idx` | issues_pull_requests | gitvault/deployments | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `deployment_statuses_id_seq` | issues_pull_requests | gitvault/deployments | deferred | vt-structure.sql |
| `deployments` | issues_pull_requests | gitvault/deployments | deferred | issues-pull-requests-structure.sql |
| `deployments_id_ks_idx` | issues_pull_requests | gitvault/deployments | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `deployments_id_seq` | issues_pull_requests | gitvault/deployments | deferred | vt-structure.sql |
| `developer_program_memberships` | users | gitvault/profiles | deferred | structure.sql |
| `device_authorization_grants` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `disabled_access_reasons` | disabled_access_reasons | gitvault/repos_platform | deferred | structure.sql |
| `disabled_backups` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `discussion_categories` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_category_pins` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_comment_edits` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_comment_reactions` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_comment_votes` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_comments` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_edits` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_events` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_poll_options` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_poll_votes` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_polls` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_reactions` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_sections` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_spotlights` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_transfers` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussion_votes` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussions` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `discussions_key_values` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `disk_attachments` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `dotcom_app_owner_metadata` | integrations | gitvault/apps | deferred | structure.sql |
| `dotcom_users` | users | gitvault/gitvault_connect | deferred | structure.sql |
| `draft_issues` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `dry_run_scan_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `duplicate_issues` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `duplicate_issues_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `duplicate_issues_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `early_access_memberships` | users | gitvault/feature_management | deferred | structure.sql |
| `education_developer_pack_application_metadata` | users | gitvault/education-web | deferred | structure.sql |
| `elastic_search_key_values` | search | gitvault/es_index_management | deferred | structure.sql |
| `elastomer_index_memos` | search | gitvault/es_index_management | deferred | structure.sql |
| `elm_exporter_authentications` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `elm_exporter_backfill_checkpoints` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `elm_exporter_messages` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `elm_exporter_migrations` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `elm_exporter_repositories` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `elm_exporter_work_items` | migrations | gitvault/migrations_vnext | deferred | migrations-structure.sql |
| `email_domain_reputation_records` | emails | gitvault/email_domain_reputation | deferred | collab-structure.sql |
| `email_roles` | usersd | gitvault/user | deferred | structure.sql |
| `enterprise_accounts_key_values` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `enterprise_agreements` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `enterprise_banner_dismissals` | users_collab | gitvault/repos_application | deferred | collab-structure.sql |
| `enterprise_banners` | users_collab | gitvault/repos_application | deferred | collab-structure.sql |
| `enterprise_contact_requests` | site | gitvault/marketing_integrations | deferred | structure.sql |
| `enterprise_contributions` | users_collab | gitvault/gitvault_connect | deferred | collab-structure.sql |
| `enterprise_credential_authorization_delegations` | authnd (from dump; not in schema-domains.yml) | gitvault/external_auth | deferred | authnd-structure.sql |
| `enterprise_installation_user_account_emails` | users_collab | gitvault/licensing | deferred | collab-structure.sql |
| `enterprise_installation_user_accounts` | users_collab | gitvault/licensing | deferred | collab-structure.sql |
| `enterprise_installation_user_accounts_uploads` | users_collab | gitvault/licensing | deferred | collab-structure.sql |
| `enterprise_installations` | users | gitvault/gitvault_connect | deferred | structure.sql |
| `enterprise_oidc_issuer_url_customisations` | oidc | gitvault/actions_oidc | deferred | collab-structure.sql |
| `enterprise_public_monitoring_alert_sequences` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `enterprise_public_monitoring_alerts` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `enterprise_team_assignments` | users | gitvault/enterprise_teams | deferred | structure.sql |
| `enterprise_team_group_mappings` | usersd | gitvault/enterprise_teams | deferred | structure.sql |
| `enterprise_team_memberships` | usersd | gitvault/enterprise_teams | ported | structure.sql |
| `enterprise_team_migrations` | accounts | gitvault/enterprise_teams | ported | accounts-structure.sql |
| `enterprise_team_organization_mappings` | users | gitvault/enterprise_teams | deferred | structure.sql |
| `enterprise_teams` | usersd | gitvault/enterprise_teams | ported | structure.sql |
| `entity_problems` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `environments` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `event_action_ref_updates` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-pushes-structure.sql |
| `event_action_ref_updates_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `event_action_repository_operations` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-pushes-structure.sql |
| `event_action_repository_operations_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `exemption_requests` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `exemption_requests_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `exemption_responses` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `exemption_responses_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `experiments` | experiments | gitvault/devtools | deferred | structure.sql |
| `explore_key_values` | explore | gitvault/explore | deferred | ballast-structure.sql |
| `external_group_teams` | usersd | gitvault/external_identities | deferred | structure.sql |
| `external_groups` | usersd | gitvault/external_identities | deferred | structure.sql |
| `external_identities` | usersd | gitvault/external_auth | deferred | structure.sql |
| `external_identities_key_values` | authentication | gitvault/external_identities | deferred | authnd-structure.sql, structure.sql |
| `external_identity_attribute_mappings` | users_collab | gitvault/external_auth | deferred | collab-structure.sql |
| `external_identity_attributes` | usersd | gitvault/external_auth | deferred | structure.sql |
| `external_identity_group_memberships` | usersd | gitvault/external_auth | deferred | structure.sql |
| `external_identity_refresh_tokens` | usersd | gitvault/external_auth | deferred | structure.sql |
| `external_identity_sessions` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `favorite_spark_workbenches` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `feature_enrollments` | feature_previews | gitvault/feature_management | deferred | collab-structure.sql |
| `feature_management_key_values` | feature_previews | gitvault/feature_management | deferred | collab-structure.sql |
| `features` | feature_previews | gitvault/feature_management | deferred | collab-structure.sql |
| `federated_credential_trust_policies` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `feed_filter_settings` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `feed_post_comments` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `feed_post_embeds` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `feed_post_references` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `feed_posts` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `feeds_key_values` | users_ballast | gitvault/explore | deferred | ballast-structure.sql |
| `fileservers` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `fine_grained_permissions` | iam | gitvault/roles_and_permissions | ported | abilities-structure.sql, iam-structure.sql |
| `followers` | usersd | gitvault/profiles | ported | structure.sql |
| `for_you_feed_filter_settings` | users | gitvault/feeds | deferred | structure.sql |
| `fraud_flagged_sponsors` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `gate_approval_logs` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `gate_approvals` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `gate_approvers` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `gate_branch_policies` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `gate_requests` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `gates` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `geocoded_profile_locations` | users | gitvault/marketing_integrations | deferred | structure.sql |
| `ghas_unbundle_transitions` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `gist_bases` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `gist_comment_edits` | gists | gitvault/gist | deferred | structure.sql |
| `gist_comments` | gists | gitvault/gist | deferred | structure.sql |
| `gist_disabled_backups` | gitbackups | gitvault/gitbackups | deferred | structure.sql |
| `gist_incrementals` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `gist_maintenance` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `gist_replicas` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `gist_token_scan_result_locations` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `gist_token_scan_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `gists` | gists | gitvault/gist | deferred | structure.sql |
| `git_signing_ssh_public_keys` | users_collab | gitvault/ssh_authentication | deferred | collab-structure.sql |
| `global_notices` | collab (from dump; not in schema-domains.yml) | gitvault/global_notice | deferred | collab-structure.sql |
| `global_stratocaster_indexes` | stratocaster | gitvault/stratocaster | deferred | mysql5-structure.sql |
| `google_subscriptions` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `gpg_authorizations` | users_collab | gitvault/codespaces | deferred | collab-structure.sql |
| `gpg_key_emails` | authentication | gitvault/ssh_authentication | deferred | authnd-structure.sql |
| `gpg_keys` | authentication | gitvault/ssh_authentication | deferred | authnd-structure.sql |
| `graceful_timeout_key_values` | users_ballast | gitvault/core_utilities | deferred | ballast-structure.sql |
| `graphql_client_operations` | api | gitvault/graphql_api | deferred | ballast-structure.sql |
| `graphql_clients` | api | gitvault/graphql_api | deferred | ballast-structure.sql |
| `graphql_index_entries` | api | gitvault/graphql_api | deferred | ballast-structure.sql |
| `graphql_index_references` | api | gitvault/graphql_api | deferred | ballast-structure.sql |
| `graphql_operations` | api | gitvault/graphql_api | deferred | ballast-structure.sql |
| `growth_last_activity_key_values` | users_collab | gitvault/growth_last_activity | deferred | collab-structure.sql |
| `growth_notice_key_values` | users_collab | gitvault/growth_notice | deferred | collab-structure.sql |
| `gves_actions_job_executions` | gves_actions | gitvault/gves_actions_usage | deferred | structure.sql |
| `gves_feature_flags` | feature_management | gitvault/feature_management | deferred | collab-structure.sql |
| `gves_licenses` | licensing_collab | gitvault/licensing | deferred | collab-structure.sql |
| `hidden_users` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `hook_config_attributes` | hooks | gitvault/webhooks | deferred | structure.sql |
| `hook_event_subscriptions` | hooks | gitvault/webhooks | deferred | structure.sql |
| `hooks` | hooks | gitvault/webhooks | deferred | structure.sql |
| `identity_tnt_key_values` | users | gitvault/teams | deferred | structure.sql |
| `ignored_users` | usersd | gitvault/community_and_safety | deferred | structure.sql |
| `immutable_actions_opt_outs` | users_ballast | gitvault/actions | deferred | ballast-structure.sql |
| `import_item_errors` | repositories | gitvault/import_export | deferred | repositories-structure.sql |
| `import_items` | repositories | gitvault/import_export | deferred | repositories-structure.sql |
| `imports` | imports | gitvault/import_export | deferred | collab-structure.sql |
| `in_app_purchase_claims` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `in_product_messaging_subscriptions` | structure.sql (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | structure.sql |
| `integration_agent_sources` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `integration_agents` | copilot | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `integration_aliases` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `integration_allowed_packages` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `integration_client_secrets` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `integration_content_references` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_features` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_install_triggers` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_installation_agent_consents` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-coding-agent | deferred | copilot-structure.sql |
| `integration_installation_request_repositories` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `integration_installation_requests` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `integration_installations` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `integration_keys` | authentication | gitvault/apps | deferred | authnd-structure.sql |
| `integration_listing_features` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_listing_language_names` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_listings` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_manifests` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `integration_single_files` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `integration_transfers` | integrations | gitvault/apps | deferred | structure.sql |
| `integration_versions` | integrations | gitvault/apps | deferred | structure.sql |
| `integrations` | integrations | gitvault/apps | deferred | structure.sql |
| `interaction_limits` | repositories_collab | gitvault/community_and_safety | deferred | collab-structure.sql |
| `interaction_settings` | users | gitvault/community_and_safety | deferred | structure.sql |
| `interactions` | users | gitvault/user | deferred | structure.sql |
| `internal_repositories` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `invoiced_sponsorship_transfer_reversals` | sponsors_ballast | gitvault/gitvault_sponsors | deferred | ballast-structure.sql |
| `invoiced_sponsorship_transfers` | sponsors_ballast | gitvault/gitvault_sponsors | deferred | ballast-structure.sql |
| `ip_allowlist_entries` | users_collab | gitvault/ip_allow_list | deferred | collab-structure.sql |
| `ipm_enterprise_matches` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `ipm_matches` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `ipm_organization_matches` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `ipm_repository_matches` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `ipr_key_values` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `ipr_live_migration_source_versions` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `ipr_live_migration_source_versions_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `issue_blob_references` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_blob_references_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_blob_references_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_comment_edits` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_comment_edits_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comment_edits_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_comment_edits_on_user_content_edit_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comment_meta_data_blobs` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_comment_meta_data_blobs_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comment_meta_data_blobs_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_comment_orchestrations` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_comment_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comment_orchestrations_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_comment_reactions` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_comment_reactions_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comment_reactions_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_comments` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_comments_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_comments_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_dependencies` | issues_pull_requests | gitvault/issue_dependencies | deferred | issues-pull-requests-structure.sql |
| `issue_dependencies_id_ks_idx` | issues_pull_requests | gitvault/issue_dependencies | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_dependencies_id_seq` | issues_pull_requests | gitvault/issue_dependencies | deferred | vt-structure.sql |
| `issue_dependency_lists` | issues_pull_requests | gitvault/issue_dependencies | deferred | issues-pull-requests-structure.sql |
| `issue_dependency_lists_id_ks_idx` | issues_pull_requests | gitvault/issue_dependencies | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_dependency_lists_id_seq` | issues_pull_requests | gitvault/issue_dependencies | deferred | vt-structure.sql |
| `issue_dependency_orchestrations_id_seq` | issues_pull_requests | gitvault/issue_dependencies | deferred | vt-structure.sql |
| `issue_edits` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_edits_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_edits_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_edits_on_user_content_edit_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_event_authors` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_event_authors_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_event_authors_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_event_details` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_event_details_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_event_details_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_events` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_events_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_events_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_field_options` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_field_options_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_field_options_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_field_values` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_field_values_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_field_values_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_fields` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_fields_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_fields_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_imports` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_imports_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_imports_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_links` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_links_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_links_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_mention_events` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_mention_events_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_mention_events_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_next_assignments` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `issue_orchestrations` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_orchestrations_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_priorities` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_priorities_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_priorities_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_reactions` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_reactions_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_reactions_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_summaries` | users_ballast | gitvault/issues | deferred | ballast-structure.sql |
| `issue_transfers` | repositories_collab | gitvault/issues | deferred | collab-structure.sql |
| `issue_types` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_types_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_types_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issue_update_intents` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issue_update_intents_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issue_update_intents_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issues` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issues_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issues_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `issues_labels` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `issues_labels_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `issues_labels_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `janitor_sweeper_entity_config` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `job_status_subscription_key_values` | users_ballast | gitvault/background_jobs | deferred | ballast-structure.sql |
| `key_links` | collab (from dump; not in schema-domains.yml) | gitvault/repos_platform | deferred | collab-structure.sql |
| `key_values` | key_values | gitvault/mysql | deferred | mysql5-structure.sql |
| `key_versions` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `labels` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `labels_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `labels_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `language_names` | language_names | gitvault/repos_platform | deferred | structure.sql |
| `languages` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `last_seen_pull_request_revisions` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `last_seen_pull_request_revisions_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `last_seen_pull_request_revisions_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `ldap_group_members` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `ldap_mappings` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `legal_holds` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `licensing_key_values` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `licensing_model_transitions` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `mannequin_claims` | users | gitvault/gitvault_enterprise_importer | deferred | structure.sql |
| `mannequin_emails` | users | gitvault/import_export | deferred | structure.sql |
| `mannequin_ownerships` | users | gitvault/import_export | deferred | structure.sql |
| `manual_dunning_periods` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `marketing_platform_key_values` | site | gitvault/marketing_integrations | deferred | structure.sql |
| `marketplace_agreement_signatures` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_agreements` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_blog_posts` | integrations_collab | gitvault/marketplace | deferred | collab-structure.sql |
| `marketplace_categories` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_categories_listings` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_categories_repository_actions` | repositories | gitvault/marketplace | deferred | repositories-structure.sql |
| `marketplace_key_values` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_featured_organizations` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_images` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_insights` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_plan_bullets` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_plans` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_screenshots` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listing_supported_languages` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_listings` | integrations | gitvault/marketplace | deferred | structure.sql |
| `marketplace_order_previews` | integrations | gitvault/marketplace | deferred | structure.sql |
| `mcp_server_configs` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-dotcom-chat | deferred | copilot-structure.sql |
| `mcp_servers` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-dotcom-chat | deferred | copilot-structure.sql |
| `media_blobs` | assets | gitvault/lfs | deferred | structure.sql |
| `media_transitions` | assets | gitvault/lfs | deferred | structure.sql |
| `member_budget_requests` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `member_feature_request_notifications` | users | gitvault/in_product_messaging | deferred | structure.sql |
| `member_feature_requests` | users | gitvault/in_product_messaging | deferred | structure.sql |
| `memex_agent_tasks` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_key_values` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_agent_workflow_states` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_charts` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_column_values` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_columns` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_elasticsearch_consistency` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_items` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_links` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_statuses` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_views` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_visits` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_workflow_actions` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_project_workflows` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_projects` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_releases` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `memex_templates` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `merge_commit_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `merge_group_stats` | repositories_collab | gitvault/merge_queue | deferred | collab-structure.sql |
| `merge_queue_entries` | repositories_collab | gitvault/merge_queue | deferred | collab-structure.sql |
| `merge_queue_entry_stats` | repositories_collab | gitvault/merge_queue | deferred | collab-structure.sql |
| `merge_queue_locked_refs` | repositories_collab | gitvault/merge_queue | deferred | collab-structure.sql |
| `merge_queues` | repositories_collab | gitvault/merge_queue | deferred | collab-structure.sql |
| `metered_usage_exports` | billing | gitvault/metered_billing_data | deferred | billing-structure.sql |
| `migratable_resource_reports` | migrations | gitvault/gitvault_enterprise_importer | deferred | migrations-structure.sql |
| `migratable_resources_v2` | migrations | gitvault/gitvault_enterprise_importer | deferred | migrations-structure.sql |
| `migration_export_batches` | migrations | gitvault/import_export | deferred | migrations-structure.sql |
| `migration_files` | migrations | gitvault/gitvault_enterprise_importer | deferred | migrations-structure.sql |
| `migration_repositories` | migrations | gitvault/gitvault_enterprise_importer | deferred | migrations-structure.sql |
| `migration_timings` | migrations | gitvault/gitvault_enterprise_importer | deferred | migrations-structure.sql |
| `migrations` | migrations | gitvault/import_export | deferred | migrations-structure.sql |
| `migrations_key_values` | migrations | gitvault/import_export | deferred | migrations-structure.sql |
| `milestones` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `milestones_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `milestones_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `mirrors` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `mobile_key_values` | users_collab | gitvault/client_apps_platform | deferred | collab-structure.sql |
| `mobile_push_notification_schedules` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `mobile_push_notification_settings` | notifications | gitvault/mobile_push_notifications | deferred | mysql2-structure.sql |
| `mobile_store_notifications` | billing (from dump; not in schema-domains.yml) | gitvault/billing_core | deferred | billing-structure.sql |
| `model_registry_cache` | copilot (from dump; not in schema-domains.yml) | gitvault/copilot-model-registry | deferred | copilot-structure.sql |
| `models` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_blocks` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_key_values` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_multipliers` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_organization_access_rules` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_presets` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_prompts` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_publishers` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_run_results` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `models_usage_details` | github_models (from dump; not in schema-domains.yml) | gitvault/gitvault_models | deferred | github-models-structure.sql |
| `move_work_items` | repositories_collab | gitvault/move_work | deferred | collab-structure.sql |
| `move_works` | repositories_collab | gitvault/move_work | deferred | collab-structure.sql |
| `multi_tenant_provisioning_requests` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `network_privileges` | repositories | gitvault/community_and_safety | ported | repositories-structure.sql |
| `network_replicas` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `newsletter_preferences` | users | gitvault/security_alerts | deferred | structure.sql |
| `newsletter_subscriptions` | users | gitvault/security_alerts | deferred | structure.sql |
| `notices_key_values` | feature_management | gitvault/feature_management | deferred | collab-structure.sql |
| `notification_entries` | notifications_entries | gitvault/notifications | deferred | notifications-entries-structure.sql |
| `notification_entries_seq` | notifications_entries | gitvault/notifications | deferred | vt-structure.sql |
| `notification_key_values` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `notification_subscription_events` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `notification_subscriptions` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `notification_summaries` | notifications_summaries | gitvault/notifications | deferred | notifications-summaries-structure.sql |
| `notification_thread_subscriptions` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `notification_thread_type_subscriptions` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `notification_user_settings` | notifications | gitvault/notifications | deferred | mysql2-structure.sql |
| `oauth_accesses` | authentication | gitvault/oauth | deferred | authnd-structure.sql |
| `oauth_application_approvals` | users | gitvault/oauth | deferred | structure.sql |
| `oauth_application_client_secrets` | integrations | gitvault/oauth | deferred | structure.sql |
| `oauth_application_logos` | integrations | gitvault/oauth | deferred | structure.sql |
| `oauth_application_transfers` | integrations | gitvault/oauth | deferred | structure.sql |
| `oauth_applications` | integrations | gitvault/oauth | deferred | structure.sql |
| `oauth_authorizations` | authentication | gitvault/oauth | deferred | authnd-structure.sql |
| `oauth_enterprise_limits` | authentication | gitvault/authnd | deferred | authnd-structure.sql |
| `octoshift_migration_archives` | migrations | gitvault/import_export | deferred | migrations-structure.sql |
| `ofac_downgrades` | users_collab | gitvault/trade_controls | deferred | collab-structure.sql |
| `oidc_custom_property_inclusions` | oidc_setting | gitvault/actions_oidc | deferred | actions-environments-structure.sql |
| `onboarding_events` | users | gitvault/growth_onboarding | deferred | structure.sql |
| `orcid_records` | users | gitvault/education-web | deferred | structure.sql |
| `org_in_product_messaging_subscriptions` | in_product_targeting (from dump; not in schema-domains.yml) | gitvault/in_product_messaging | deferred | in-product-targeting-structure.sql |
| `org_invites_key_values` | users | gitvault/orgs | deferred | structure.sql |
| `org_owned_private_networks_with_forks` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `organization_collaborators` | users_collab | gitvault/orgs | deferred | collab-structure.sql |
| `organization_credential_authorizations` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `organization_custom_property_definitions` | repositories | gitvault/orgs | deferred | repositories-structure.sql |
| `organization_custom_property_values` | repositories | gitvault/orgs | deferred | repositories-structure.sql |
| `organization_discussion_post_edits` | users | gitvault/discussions | deferred | structure.sql |
| `organization_discussion_post_replies` | users_collab | gitvault/discussions | deferred | collab-structure.sql |
| `organization_discussion_post_reply_edits` | users | gitvault/discussions | deferred | structure.sql |
| `organization_discussion_posts` | users_collab | gitvault/discussions | deferred | collab-structure.sql |
| `organization_discussion_repositories` | discussions | gitvault/discussions | deferred | collab-structure.sql |
| `organization_domains` | users_ballast | gitvault/verifiable_domains | deferred | ballast-structure.sql |
| `organization_feed_filter_settings` | users_ballast | gitvault/feeds | deferred | ballast-structure.sql |
| `organization_invitation_opt_outs` | users | gitvault/org_invites | deferred | structure.sql |
| `organization_invitations` | usersd | gitvault/org_invites | ported | structure.sql |
| `organization_members_exports` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `organization_membership_entries` | usersd | gitvault/external_identities | ported | structure.sql |
| `organization_oidc_sub_claim_templates` | oidc | gitvault/actions_oidc | deferred | collab-structure.sql |
| `organization_orchestrations` | usersd | gitvault/orgs | ported | structure.sql |
| `organization_profile_emails` | users | gitvault/marketplace | deferred | structure.sql |
| `organization_profiles` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `organization_programmatic_access_grant_requests` | permissions | gitvault/programmatic_access | ported | permissions-structure.sql |
| `organization_programmatic_access_grants` | permissions | gitvault/programmatic_access | ported | permissions-structure.sql |
| `organization_saml_provider_test_settings` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `organization_saml_providers` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `organization_terms_of_service_acceptances` | users | gitvault/community_and_safety | deferred | structure.sql |
| `organization_terms_of_service_upgrade_prompts` | users | gitvault/community_and_safety | deferred | structure.sql |
| `organizations_key_values` | users | gitvault/orgs | deferred | structure.sql |
| `otp_sms_timings` | users_collab | gitvault/account_login | deferred | collab-structure.sql |
| `owner_scopes` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `package_download_activities` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `package_files` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `package_storage_utilizations` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `package_version_package_files` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `package_versions` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `packages_migration` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `page_builds` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `page_certificates` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `page_deployments` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `page_updates` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_embargoed_cnames` | repositories_ballast | gitvault/pages | deferred | ballast-structure.sql |
| `pages_fileservers` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_key_values` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_migrations` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_partitions` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_protected_domains` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_replicas` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `pages_routes` | pages (from dump; not in schema-domains.yml) | gitvault/pages | deferred | pages-structure.sql |
| `partner_organization_action_images` | users | gitvault/marketplace | deferred | structure.sql |
| `patreon_webhooks` | users_ballast | gitvault/gitvault_sponsors | deferred | ballast-structure.sql |
| `payment_methods` | users | gitvault/billing_core | deferred | structure.sql |
| `paypal_webhooks` | billing (from dump; not in schema-domains.yml) | gitvault/billing_core | deferred | billing-structure.sql |
| `pending_automatic_installations` | repositories_collab | gitvault/apps | deferred | collab-structure.sql |
| `pending_partner_token_notifications` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `pending_plan_changes` | integrations | gitvault/billing_core | deferred | structure.sql |
| `pending_subscription_item_changes` | integrations | gitvault/billing_core | deferred | structure.sql |
| `permissions` | permissions | gitvault/apps | ported | permissions-structure.sql |
| `personal_reminders` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `photo_dna_hits` | asset_objects | gitvault/community_and_safety | deferred | collab-structure.sql |
| `pinned_environments` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `pinned_feeds` | users | gitvault/feeds | deferred | structure.sql |
| `pinned_issue_comments` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `pinned_issue_comments_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pinned_issue_comments_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `pinned_issues` | repositories_collab | gitvault/issues | deferred | collab-structure.sql |
| `pinned_workflows` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `pinned_workflows_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `pinned_workflows_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `plan_subscriptions` | users | gitvault/billing_core | deferred | structure.sql |
| `plan_trials` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `planning_templates` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `planning_templates_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `planning_templates_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `planning_templates_pinned_fields` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `planning_templates_pinned_fields_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `planning_templates_pinned_fields_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `planning_templates_type_fields_mapping_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `planning_templates_type_fields_mapping_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `planning_templates_type_fields_mappings` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `policy_constraints` | policies | gitvault/codespaces | deferred | collab-structure.sql |
| `policy_group_memberships` | policies | gitvault/codespaces | deferred | collab-structure.sql |
| `policy_groups` | policies | gitvault/codespaces | deferred | collab-structure.sql |
| `potential_sponsorships` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `pre_code_quality_trial_enablement_targeting_rules` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `pre_ghas_sku_trial_enabled_repositories` | security_products_enablement | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `pre_ghas_trial_default_private_repo_security_configurations` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `pre_receive_environments` | pre_receive | gitvault/gves_pre_receive_hooks_config | deferred | structure.sql |
| `pre_receive_hook_targets` | pre_receive | gitvault/gves_pre_receive_hooks_config | deferred | structure.sql |
| `pre_receive_hooks` | pre_receive | gitvault/gves_pre_receive_hooks_config | deferred | structure.sql |
| `preferred_files` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `prepaid_enrollments` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `prerelease_program_members` | users | gitvault/enterprise_accounts | deferred | structure.sql |
| `primary_avatars` | users | gitvault/data_infrastructure | deferred | structure.sql |
| `private_registry_configurations` | repositories_notify | gitvault/dependabot | deferred | notify-structure.sql |
| `product_uuids` | users | gitvault/billing_core | deferred | structure.sql |
| `profile_highlight_contributions` | repositories_collab | gitvault/profiles | deferred | collab-structure.sql |
| `profile_highlights` | repositories_collab | gitvault/profiles | deferred | collab-structure.sql |
| `profile_pins` | users | gitvault/profiles | deferred | structure.sql |
| `profiles` | users | gitvault/profiles | deferred | structure.sql |
| `profiles_key_values` | users | gitvault/profiles | deferred | structure.sql |
| `profiles_munger_key_values` | profiles | gitvault/profiles | deferred | profiles-structure.sql |
| `project_cards` | projects | gitvault/projects_classic | deferred | structure.sql |
| `project_columns` | projects | gitvault/projects_classic | deferred | structure.sql |
| `project_migrations` | memexes | gitvault/memex | deferred | memex-structure.sql |
| `project_repository_links` | projects | gitvault/projects_classic | deferred | structure.sql |
| `project_workflow_actions` | projects | gitvault/projects_classic | deferred | structure.sql |
| `project_workflows` | projects | gitvault/projects_classic | deferred | structure.sql |
| `projects` | projects | gitvault/projects_classic | deferred | structure.sql |
| `protected_branches` | repositories | gitvault/branch_protection_rule | ported | repositories-structure.sql |
| `proxima_app_synchronizations` | integrations | gitvault/apps | deferred | structure.sql |
| `proxima_attributable_domains` | ballast (from dump; not in schema-domains.yml) | gitvault/secret_scanning | deferred | ballast-structure.sql |
| `proxima_public_monitoring_alert_details` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `proxima_public_monitoring_alert_locations` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `proxima_public_monitoring_deliveries` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `proxima_service_identities` | integrations | gitvault/rest_api | deferred | structure.sql |
| `public_keys` | authentication | gitvault/ssh_authentication | deferred | authnd-structure.sql |
| `public_org_members` | usersd | gitvault/orgs | ported | structure.sql |
| `pull_request_conflicts` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_conflicts_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_conflicts_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_copilot_attributions` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_copilot_attributions_id_ks_idx` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_copilot_attributions_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_groups` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_groups_id_ks_idx` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_groups_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_imports` | imports | gitvault/gitvault_enterprise_importer | deferred | collab-structure.sql |
| `pull_request_last_pushes` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_last_pushes_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_last_pushes_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_orchestrations` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_orchestrations_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_comment_edits` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_comment_edits_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_comment_edits_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_comment_edits_on_user_content_edit_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_comment_orchestrations` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_comment_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_comment_orchestrations_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_comment_reactions` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_comment_reactions_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_comment_reactions_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_comments` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_comments_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_comments_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_edits` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_edits_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_edits_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_edits_on_user_content_edit_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_orchestrations` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_orchestrations_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_orchestrations_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_points` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_points_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_points_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_reactions` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_reactions_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_reactions_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_review_threads` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_review_threads_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_review_threads_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_reviews` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_reviews_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_reviews_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_reviews_review_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_reviews_review_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_reviews_review_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_sources` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_sources_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_sources_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_stack_entries` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_stack_entries_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_stack_entries_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_stacks` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_stacks_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_stacks_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_request_updates` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_request_updates_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_request_updates_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pull_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `pull_requests_head_repository_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `pull_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `pushes` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/repos_platform | deferred | repositories-pushes-structure.sql |
| `pushes_id_seq` | repositories_pushes | gitvault/repos_platform | deferred | vt-structure.sql |
| `reachability_analyses` | vulnerabilities | gitvault/reachability | deferred | notify-structure.sql |
| `reachability_analysis_status_updates` | vulnerabilities | gitvault/reachability | deferred | notify-structure.sql |
| `reactions` | repositories | gitvault/release | deferred | repositories-structure.sql |
| `ref_pushes` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/repos_security | deferred | repositories-pushes-structure.sql |
| `ref_pushes_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/repos_platform | deferred | vt-structure.sql |
| `ref_update_requests` | issues_pull_requests (from dump; not in schema-domains.yml) | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `refresh_tokens` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `registry_owner_migration` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `registry_package_dependencies` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `registry_package_files` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `registry_package_metadata` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `registry_package_tags` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `registry_packages` | packages | gitvault/package_registry | deferred | repositories-structure.sql |
| `release_assets` | asset_objects | gitvault/release | deferred | structure.sql |
| `release_immutable_tags` | repositories | gitvault/release | deferred | repositories-structure.sql |
| `release_mentions` | repositories | gitvault/release | deferred | repositories-structure.sql |
| `releases` | repositories | gitvault/release | deferred | repositories-structure.sql |
| `reminder_delivery_times` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminder_event_subscriptions` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminder_repository_links` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminder_slack_workspace_memberships` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminder_slack_workspaces` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminder_team_memberships` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `reminders` | reminders | gitvault/scheduled_reminders | deferred | collab-structure.sql |
| `repositories` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repositories_key_values` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_action_releases` | repositories | gitvault/marketplace | deferred | repositories-structure.sql |
| `repository_actions` | repositories | gitvault/marketplace | deferred | repositories-structure.sql |
| `repository_actions_oidc_configs` | oidc | gitvault/actions_oidc | deferred | collab-structure.sql |
| `repository_advisories` | repositories_collab | gitvault/repo_advisories | deferred | collab-structure.sql |
| `repository_advisories_key_values` | repositories_collab | gitvault/advisory_database | deferred | collab-structure.sql |
| `repository_advisory_affected_products` | repositories_collab | gitvault/repo_advisories | deferred | collab-structure.sql |
| `repository_advisory_comment_edits` | repositories | gitvault/repo_advisories | deferred | repositories-structure.sql |
| `repository_advisory_comments` | repositories_collab | gitvault/repo_advisories | deferred | collab-structure.sql |
| `repository_advisory_edits` | repositories | gitvault/repo_advisories | deferred | repositories-structure.sql |
| `repository_advisory_events` | repositories_collab | gitvault/repo_advisories | deferred | collab-structure.sql |
| `repository_advisory_trusted_submitters` | repositories_notify | gitvault/repo_advisories | deferred | notify-structure.sql |
| `repository_auth_versions` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_bases` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `repository_branch_renames` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `repository_checksums` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `repository_clones` | repositories_collab | gitvault/repos_platform | deferred | collab-structure.sql |
| `repository_contribution_graph_statuses` | repositories_collab | gitvault/repos_platform | deferred | collab-structure.sql |
| `repository_custom_property_usages` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_dependency_updates` | repositories_notify | gitvault/dependabot | deferred | notify-structure.sql |
| `repository_disabled_backups` | gitbackups | gitvault/gitbackups | deferred | structure.sql |
| `repository_external_property_definitions` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_external_property_namespaces` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_external_property_values` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_files` | asset_objects | gitvault/data_infrastructure | deferred | structure.sql |
| `repository_group_maps` | repositories | gitvault/repos_security | deferred | repositories-structure.sql |
| `repository_group_settings` | repositories | gitvault/repos_security | deferred | repositories-structure.sql |
| `repository_groups` | repositories | gitvault/repos_security | deferred | repositories-structure.sql |
| `repository_images` | asset_objects | gitvault/repos_platform | deferred | structure.sql |
| `repository_imports` | imports | gitvault/gitvault_enterprise_importer | deferred | collab-structure.sql |
| `repository_incrementals` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `repository_invitations` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_issue_types` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `repository_issue_types_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `repository_issue_types_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `repository_latest_releases` | repositories | gitvault/release | deferred | repositories-structure.sql |
| `repository_licenses` | repositories | gitvault/community_and_safety | deferred | repositories-structure.sql |
| `repository_maintenance` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `repository_milestones_sequences` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `repository_milestones_sequences_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `repository_milestones_sequences_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `repository_network_graphs` | repositories_collab | gitvault/repos_security | deferred | collab-structure.sql |
| `repository_networks` | repositories | gitvault/repos_security | ported | repositories-structure.sql |
| `repository_orchestrations` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_recommendation_opt_outs` | users | gitvault/explore | deferred | structure.sql |
| `repository_redirects` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_replicas` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `repository_rule_conditions` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `repository_rule_configurations` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `repository_rule_runs` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-pushes-structure.sql |
| `repository_rule_runs_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `repository_rule_suite_source_results` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-pushes-structure.sql |
| `repository_rule_suite_source_results_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `repository_rule_suites` | repositories_pushes (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-pushes-structure.sql |
| `repository_rule_suites_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | vt-structure.sql |
| `repository_ruleset_bypass_actors` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `repository_ruleset_histories` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `repository_rulesets` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `repository_search_shortcuts` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `repository_search_shortcuts_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `repository_search_shortcuts_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `repository_security_center_configs` | repositories_notify | gitvault/security_center | deferred | notify-structure.sql |
| `repository_security_center_statuses` | repositories_notify | gitvault/security_center | deferred | notify-structure.sql |
| `repository_security_configurations` | repositories_notify | gitvault/security_products_enablement | deferred | notify-structure.sql |
| `repository_security_settings` | security_products_enablement | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `repository_sequences` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_sponsorables` | repositories | gitvault/gitvault_sponsors | deferred | repositories-structure.sql |
| `repository_stack_releases` | repositories | gitvault/stacks | deferred | repositories-structure.sql |
| `repository_stacks` | repositories | gitvault/stacks | deferred | repositories-structure.sql |
| `repository_system_property_values` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_tag_protection_states` | repositories | gitvault/repos_security | deferred | repositories-structure.sql |
| `repository_tech_project_stacks` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `repository_tech_projects` | actions_environments (from dump; not in schema-domains.yml) | gitvault/actions | deferred | actions-environments-structure.sql |
| `repository_topics` | repositories | gitvault/repos_application | deferred | repositories-structure.sql |
| `repository_transfers` | repositories | gitvault/repos_platform | ported | repositories-structure.sql |
| `repository_unlocks` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `repository_vulnerability_alert_assignments` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_alert_configs` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_alert_events` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_alert_reachability` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_alert_sequences` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_alerts` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerability_exposure_updates` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_vulnerable_function_references` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `repository_wiki_disabled_backups` | gitbackups | gitvault/gitbackups | deferred | structure.sql |
| `repository_wikis` | repositories | gitvault/wikis | ported | repositories-structure.sql |
| `required_deployments` | repositories (from dump; not in schema-domains.yml) | gitvault/branch_protection_rule | deferred | repositories-structure.sql |
| `required_status_checks` | repositories | gitvault/branch_protection_rule | ported | repositories-structure.sql |
| `reserved_logins` | users_ballast | gitvault/community_and_safety | deferred | ballast-structure.sql |
| `restorable_custom_email_routings` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_custom_watched_repositories` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_issue_assignments` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_ldap_team_sync_users` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_memberships` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_organization_users` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_repositories` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_repository_stars` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_type_states` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_visibility_changed_repositories` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_watched_repositories` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorable_watched_repository_threads` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `restorables` | structure.sql (from dump; not in schema-domains.yml) | gitvault/profiles | deferred | structure.sql |
| `retired_namespaces` | users_ballast | gitvault/community_and_safety | deferred | ballast-structure.sql |
| `review_dismissal_allowances` | repositories | gitvault/branch_protection_rule | ported | repositories-structure.sql |
| `review_request_delegation_excluded_members` | users_collab | gitvault/pull_requests | deferred | collab-structure.sql |
| `review_request_reasons` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `review_request_reasons_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `review_request_reasons_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `review_requests` | issues_pull_requests | gitvault/pull_requests | deferred | issues-pull-requests-structure.sql |
| `review_requests_id_ks_idx` | issues_pull_requests | gitvault/pull_requests | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `review_requests_id_seq` | issues_pull_requests | gitvault/pull_requests | deferred | vt-structure.sql |
| `role_permissions` | iam_abilities | gitvault/roles_and_permissions | ported | abilities-structure.sql |
| `roles` | iam_abilities | gitvault/roles_and_permissions | ported | abilities-structure.sql |
| `runtime_app_deploys` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `runtime_app_owners` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `runtime_apps` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `runtime_key_values` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `sales_serve_subscription_change_request_items` | billing | gitvault/salesforce_integration | deferred | billing-structure.sql |
| `sales_serve_subscription_change_requests` | billing | gitvault/salesforce_integration | deferred | billing-structure.sql |
| `salesforce_accounts` | users | gitvault/helphub | deferred | structure.sql |
| `saml_mappings` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `saml_sessions` | authentication | gitvault/external_auth | deferred | authnd-structure.sql |
| `saved_collections` | users_collab | gitvault/dashboard_filters | deferred | collab-structure.sql |
| `saved_notification_entries` | notifications_entries | gitvault/notifications | deferred | notifications-entries-structure.sql |
| `saved_notification_entries_seq` | notifications_entries | gitvault/notifications | deferred | vt-structure.sql |
| `saved_replies` | users | gitvault/issues | deferred | structure.sql |
| `saved_views` | users_collab | gitvault/dashboard_filters | deferred | collab-structure.sql |
| `schema_migrations` | internal | gitvault/mysql | dropped (Rails-only) | structure.sql |
| `science_events` | experiments | gitvault/devtools | deferred | collab-structure.sql |
| `scoped_integration_installations` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `scoped_vulnerabilities` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `search_custom_scopes` | users_collab | gitvault/blackbird | deferred | collab-structure.sql |
| `search_index_template_configurations` | search | gitvault/search_muddle | deferred | mysql5-structure.sql |
| `search_shortcuts` | users_collab | gitvault/dashboard_filters | deferred | collab-structure.sql |
| `secret_scan_custom_patterns` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_assessment_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_assessment_sequences` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_assessments` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_bypass_reviewers` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_config_files` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_dry_run_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_encrypted_secrets` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_encryption_key_hashes` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_gist_encrypted_secrets` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_incremental_scan_ref_updates` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_job_groups` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_key_values` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_oidc_roles` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_pattern_config2owners` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_pattern_config_sequences` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_pattern_configs` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_pattern_override_dbs` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_pattern_overrides` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_public_leaks` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_push_protection_blocks` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_push_protections_bypass` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_push_protections_bypass_placeholders` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_repos` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_repositories` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_scans` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_token_remediation_events` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_tombstone_jobs` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_validation_multipart_continuations` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_validation_multipart_group_members` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_validation_multipart_groups` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scanning_validation_resets` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `secret_scans` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `security_campaign_issues` | security_campaigns | gitvault/code_scanning | deferred | notify-structure.sql |
| `security_campaign_team_managers` | security_campaigns | gitvault/code_scanning | deferred | notify-structure.sql |
| `security_campaign_user_managers` | security_campaigns | gitvault/code_scanning | deferred | notify-structure.sql |
| `security_campaign_users` | security_campaigns | gitvault/code_scanning | deferred | notify-structure.sql |
| `security_campaigns` | security_campaigns | gitvault/code_scanning | deferred | notify-structure.sql |
| `security_center_key_values` | security_overview_analytics | gitvault/security_center | deferred | security-overview-analytics-structure.sql |
| `security_configuration_attachments` | security_products_enablement | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `security_configuration_bulk_attachments` | security_products_enablement | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `security_configuration_defaults` | repositories_notify | gitvault/security_products_enablement | deferred | notify-structure.sql |
| `security_configuration_policies` | repositories_notify | gitvault/security_products_enablement | deferred | notify-structure.sql |
| `security_configurations` | repositories_notify | gitvault/security_products_enablement | deferred | notify-structure.sql |
| `security_products_enablement_key_values` | repositories_notify | gitvault/security_products_enablement | deferred | notify-structure.sql |
| `security_products_enablement_repositories` | security_products_enablement | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `self_serve_banners` | copilot_plg | gitvault/copilot_plg | deferred | copilot-structure.sql |
| `sequences` | sequences | gitvault/mysql | deferred | structure.sql |
| `showcase_collections` | showcases | gitvault/explore | deferred | structure.sql |
| `showcase_items` | showcases | gitvault/explore | deferred | structure.sql |
| `signup_flow_key_values` | signup_flow | gitvault/signup_flow | deferred | signup-flow-structure.sql |
| `site_scoped_integration_installations` | integrations_collab | gitvault/apps | deferred | collab-structure.sql |
| `sites` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `sku_trials` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `slotted_counters` | repositories_ballast | gitvault/release | deferred | ballast-structure.sql |
| `sms_registrations` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `soa_code_scanning_alert_revisions` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_code_scanning_pull_request_alerts` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_dates` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_dependabot_alert_revisions` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_feature_status_revisions` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_feature_statuses` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_repositories` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `soa_secret_scanning_alert_revisions` | security_overview_analytics | gitvault/security_overview_analytics | deferred | security-overview-analytics-structure.sql |
| `spam_corpus` | spam | gitvault/spam_checks | deferred | structure.sql |
| `spam_datasource_entries` | spam | gitvault/spam_checks | deferred | structure.sql |
| `spam_datasources` | spam | gitvault/spam_checks | deferred | structure.sql |
| `spam_key_values` | spam | gitvault/spam_checks | deferred | structure.sql |
| `spam_patterns` | spam | gitvault/spam_checks | deferred | structure.sql |
| `spam_queue_entries` | spam | gitvault/deprecated_spam_tools | deferred | structure.sql |
| `spam_queues` | spam | gitvault/deprecated_spam_tools | deferred | structure.sql |
| `spammy_notification_entries` | notifications_entries | gitvault/notifications | deferred | notifications-entries-structure.sql |
| `spark_model_rate_limits` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `spark_workbench_iterations` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `spark_workbenches` | copilot | gitvault/copilot-workbench | deferred | copilot-structure.sql |
| `spokes_key_values` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `sponsors_activities` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_activity_metrics` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_agreements` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_business_tax_identifiers` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_criteria` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_fraud_reviews` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_goal_contributions` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_goals` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_invoiced_agreement_signatures` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_key_values` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_listing_featured_items` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_listing_stafftools_metadata` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_listings` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_memberships_criteria` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_patreon_campaign_webhooks` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_patreon_tiers` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_patreon_users` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsors_tiers` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorship_match_bans` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorship_newsletter_tiers` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorship_newsletters` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorship_repositories` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorship_stripe_radar_risk_scores` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `sponsorships` | sponsors | gitvault/gitvault_sponsors | deferred | collab-structure.sql |
| `ssh_certificate_authorities` | users_collab | gitvault/ssh_authentication | deferred | collab-structure.sql |
| `stacks_allowlists` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_analytics` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_flows` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_instances` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_plans` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_statuses` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `stacks_steps` | stacks | gitvault/stacks | deferred | collab-structure.sql |
| `staff_access_grants` | users | gitvault/stafftools | deferred | structure.sql |
| `staff_access_requests` | users | gitvault/stafftools | deferred | structure.sql |
| `staff_notes` | users | gitvault/stafftools | deferred | structure.sql |
| `stafftools_roles` | users_ballast | gitvault/stafftools | deferred | ballast-structure.sql |
| `starred_custom_copilots` | copilot | gitvault/copilot-spaces | deferred | copilot-structure.sql |
| `starred_gists` | gists | gitvault/gist | deferred | structure.sql |
| `stars` | structure.sql (from dump; not in schema-domains.yml) | gitvault/star | deferred | structure.sql |
| `stars_key_values` | structure.sql (from dump; not in schema-domains.yml) | gitvault/star | deferred | structure.sql |
| `status_retention` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `status_retention_id_ks_idx` | repositories_actions_checks | gitvault/actions | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `status_retention_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `statuses` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `statuses_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `statuses_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `storage_blobs` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `storage_file_servers` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `storage_partitions` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `storage_purges` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `storage_references` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `storage_replicas` | storage | gitvault/data_infrastructure | deferred | structure.sql |
| `store_replicas` | spokes | gitvault/spokes | deferred | spokes-structure.sql |
| `stores` | repositories (from dump; not in schema-domains.yml) | gitvault/repos_platform | deferred | repositories-structure.sql |
| `stratocaster_events` | stratocaster | gitvault/stratocaster | deferred | profiles-structure.sql, stratocaster-structure.sql |
| `stratocaster_indexes` | stratocaster | gitvault/stratocaster | deferred | mysql5-structure.sql |
| `stripe_connect_accounts` | billing | gitvault/gitvault_sponsors | deferred | billing-structure.sql |
| `stripe_webhooks` | users_ballast | gitvault/billing_core | deferred | ballast-structure.sql |
| `sub_issue_lists` | issues_pull_requests | gitvault/sub_issues | deferred | issues-pull-requests-structure.sql |
| `sub_issue_lists_id_ks_idx` | issues_pull_requests | gitvault/sub_issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `sub_issue_lists_id_seq` | issues_pull_requests | gitvault/sub_issues | deferred | vt-structure.sql |
| `sub_issues` | issues_pull_requests | gitvault/sub_issues | deferred | issues-pull-requests-structure.sql |
| `sub_issues_id_ks_idx` | issues_pull_requests | gitvault/sub_issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `sub_issues_id_seq` | issues_pull_requests | gitvault/sub_issues | deferred | vt-structure.sql |
| `subscription_items` | users | gitvault/billing_core | deferred | structure.sql |
| `subscription_sync_statuses` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `successor_invitations` | users_collab | gitvault/community_and_safety | deferred | collab-structure.sql |
| `survey_answers` | surveys | gitvault/signup_flow | deferred | structure.sql |
| `survey_choices` | surveys | gitvault/signup_flow | deferred | structure.sql |
| `survey_groups` | surveys | gitvault/signup_flow | deferred | structure.sql |
| `survey_questions` | surveys | gitvault/signup_flow | deferred | structure.sql |
| `surveys` | surveys | gitvault/signup_flow | deferred | structure.sql |
| `tabs` | repositories | gitvault/repos_platform | deferred | repositories-structure.sql |
| `tax_exemption_statuses` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `team_change_parent_requests` | users | gitvault/teams | deferred | structure.sql |
| `team_dashboards` | users | gitvault/dashboard_filters | deferred | structure.sql |
| `team_external_groups` | usersd | gitvault/external_identities | deferred | structure.sql |
| `team_group_mappings` | users_notify | gitvault/teams | deferred | notify-structure.sql |
| `team_invitations` | usersd | gitvault/teams | ported | structure.sql |
| `team_member_delegated_review_requests` | users_collab | gitvault/pull_requests | deferred | collab-structure.sql |
| `team_membership_requests` | users | gitvault/teams | deferred | structure.sql |
| `team_orchestrations` | accounts | gitvault/teams | ported | accounts-structure.sql |
| `team_search_shortcuts` | users | gitvault/dashboard_filters | deferred | structure.sql |
| `team_sync_business_tenants` | users_notify | gitvault/teams | deferred | notify-structure.sql |
| `team_sync_tenants` | users_notify | gitvault/teams | deferred | notify-structure.sql |
| `teams` | usersd | gitvault/teams | ported | structure.sql |
| `tech_stack_names` | tech_stack_names | gitvault/actions | deferred | structure.sql |
| `token_scan_location_migration_statuses` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_result_locations_v2` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_result_sequences` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_results_metadata` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_results_validation` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `token_scan_supplementary_results` | token_scanning_service | gitvault/secret_scanning | deferred | token-scanning-service-structure.sql |
| `topic_relations` | topics | gitvault/repos_application | deferred | structure.sql |
| `topic_sources` | users_ballast | gitvault/repos_application | deferred | ballast-structure.sql |
| `topics` | topics | gitvault/repos_application | deferred | structure.sql |
| `tos_acceptances` | users | gitvault/community_and_safety | deferred | structure.sql |
| `totp_app_registrations` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `trade_compliance_key_values` | users_collab | gitvault/trade_controls | deferred | collab-structure.sql |
| `trade_controls_restrictions` | users_collab | gitvault/trade_controls | deferred | collab-structure.sql |
| `transactions` | users | gitvault/billing_core | deferred | structure.sql |
| `trial_enabled_private_repositories` | security_products_enablement (from dump; not in schema-domains.yml) | gitvault/security_products_enablement | deferred | security-products-enablement-structure.sql |
| `trust_safety_key_values` | spam | gitvault/trust_safety_engineering | deferred | structure.sql |
| `trusted_device_client_registrations` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `two_factor_credentials` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `two_factor_recovery_requests` | users_collab | gitvault/account_login | deferred | collab-structure.sql |
| `two_factor_requirement_metadata` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `u2f_registrations` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `ui_manifests` | ballast (from dump; not in schema-domains.yml) | gitvault/frontend_systems | deferred | ballast-structure.sql |
| `upload_manifest_files` | asset_objects | gitvault/data_infrastructure | deferred | structure.sql |
| `upload_manifests` | repositories | gitvault/data_infrastructure | deferred | repositories-structure.sql |
| `usage_line_items` | billing | gitvault/metered_billing_data | deferred | billing-structure.sql |
| `user_assets` | asset_objects | gitvault/data_infrastructure | deferred | structure.sql |
| `user_breadth_adoption_metrics` | users | gitvault/growth_onboarding | deferred | structure.sql |
| `user_content_edits` | user_content_edits | gitvault/community_and_safety | deferred | structure.sql |
| `user_dashboard_pins` | users_collab | gitvault/dashboard | deferred | collab-structure.sql |
| `user_dashboard_teams` | users | gitvault/dashboard_filters | deferred | structure.sql |
| `user_dashboards` | users_collab | gitvault/client_apps_platform | deferred | collab-structure.sql |
| `user_emails` | usersd | gitvault/user | ported | structure.sql |
| `user_labels` | users_collab | gitvault/issues | deferred | collab-structure.sql |
| `user_list_items` | users_collab | gitvault/lists | deferred | collab-structure.sql |
| `user_lists` | users_collab | gitvault/lists | deferred | collab-structure.sql |
| `user_marketing_consents` | signup_flow (from dump; not in schema-domains.yml) | gitvault/signup_flow | deferred | signup-flow-structure.sql |
| `user_metadata` | users | gitvault/profiles | deferred | structure.sql |
| `user_orchestrations` | lodge (from dump; not in schema-domains.yml) | gitvault/user | deferred | lodge-structure.sql |
| `user_personal_profiles` | users_collab | gitvault/trade_controls | deferred | collab-structure.sql |
| `user_programmatic_access_grant_requests` | permissions | gitvault/programmatic_access | ported | permissions-structure.sql |
| `user_programmatic_access_grants` | permissions | gitvault/programmatic_access | ported | permissions-structure.sql |
| `user_programmatic_accesses` | permissions | gitvault/programmatic_access | ported | permissions-structure.sql |
| `user_reviewed_files` | repositories_collab | gitvault/pull_requests | deferred | collab-structure.sql |
| `user_roles` | iam_abilities | gitvault/roles_and_permissions | ported | abilities-structure.sql |
| `user_seen_features` | feature_previews | gitvault/feature_management | deferred | collab-structure.sql |
| `user_selectable_usages` | issues_pull_requests | gitvault/issues | deferred | issues-pull-requests-structure.sql |
| `user_selectable_usages_id_ks_idx` | issues_pull_requests | gitvault/issues | dropped (Vitess lookup vindex table; regenerate from schema.toml) | issues-pull-requests-structure.sql |
| `user_selectable_usages_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `user_sessions` | authentication | gitvault/account_login | deferred | authnd-structure.sql |
| `user_settings` | users | gitvault/user | deferred | structure.sql |
| `user_stafftools_roles` | users_ballast | gitvault/stafftools | deferred | ballast-structure.sql |
| `user_statuses` | users | gitvault/profiles | deferred | structure.sql |
| `user_whitelistings` | users | gitvault/monolith_rate_limiter | deferred | structure.sql |
| `users` | usersd | gitvault/user | ported | structure.sql |
| `users_key_values` | users | gitvault/user | deferred | structure.sql |
| `view_placements` | memexes | gitvault/issues | deferred | memex-structure.sql |
| `views` | memexes | gitvault/issues | deferred | memex-structure.sql |
| `views_id_seq` | issues_pull_requests | gitvault/issues | deferred | vt-structure.sql |
| `virtual_networks` | users | gitvault/codespaces | deferred | structure.sql |
| `vss_subscription_events` | billing | gitvault/licensing | deferred | billing-structure.sql |
| `vulnerabilities` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `vulnerability_alert_rule_overrides` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `vulnerability_alert_rules` | repositories_notify | gitvault/security_alerts | deferred | notify-structure.sql |
| `vulnerability_alerting_event_subscriptions` | vulnerabilities | gitvault/security_alerts | deferred | notify-structure.sql |
| `vulnerability_alerting_events` | vulnerabilities | gitvault/security_alerts | deferred | notify-structure.sql |
| `vulnerability_references` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `vulnerable_version_range_alerting_processes` | vulnerabilities | gitvault/security_alerts | deferred | notify-structure.sql |
| `vulnerable_version_ranges` | vulnerabilities | gitvault/advisory_database | deferred | notify-structure.sql |
| `wal` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `watched_repositories` | users | gitvault/profiles | deferred | structure.sql |
| `webauthn_user_handles` | users_collab | gitvault/account_login | deferred | collab-structure.sql |
| `weekly_commit_contribution_summaries` | repositories_collab | gitvault/repos_security | deferred | collab-structure.sql |
| `wiki_bases` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `wiki_incrementals` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `wiki_maintenance` | gitbackups | gitvault/gitbackups | deferred | gitbackups-structure.sql |
| `windbeam_exports` | windbeam | gitvault/windbeam | deferred | structure.sql |
| `workflow_job_run_debugger_sessions` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_job_run_debugger_sessions_id_ks_idx` | repositories_actions_checks | gitvault/actions | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `workflow_job_run_debugger_sessions_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_job_runs` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_job_runs_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_job_runs_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_run_action_required_reasons` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_run_action_required_reasons_id_ks_idx` | repositories_actions_checks | gitvault/actions | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `workflow_run_action_required_reasons_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_run_debugger_sessions` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_run_debugger_sessions_id_ks_idx` | repositories_actions_checks | gitvault/actions | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `workflow_run_debugger_sessions_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_run_executions` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_run_executions_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_run_executions_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_runs` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_runs_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_runs_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workflow_sequences` | repositories_actions_checks (from dump; not in schema-domains.yml) | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflow_sequences_id_ks_idx` | repositories_actions_checks (from dump; not in schema-domains.yml) | gitvault/actions | dropped (Vitess lookup vindex table; regenerate from schema.toml) | repositories-actions-checks-structure.sql |
| `workflow_sequences_id_seq` | vt (from dump; not in schema-domains.yml) | gitvault/actions | deferred | vt-structure.sql |
| `workflows` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflows_id_keyspace_idx` | repositories_actions_checks | gitvault/actions | deferred | repositories-actions-checks-structure.sql |
| `workflows_id_seq` | repositories_actions_checks | gitvault/actions | deferred | vt-structure.sql |
| `workspace_plans` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `workspaces` | codespaces | gitvault/codespaces | deferred | collab-structure.sql |
| `workstreams` | memex (from dump; not in schema-domains.yml) | gitvault/workstreams | deferred | memex-structure.sql |
| `zuora_rate_plan_charges` | billing | gitvault/billing_core | deferred | billing-structure.sql |
| `zuora_webhooks` | users_ballast | gitvault/billing_core | deferred | ballast-structure.sql |
