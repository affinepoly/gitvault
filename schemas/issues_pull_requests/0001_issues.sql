-- Baseline for schema domain `issues_pull_requests` (fundamental 03, decision 2), issue side.
-- Generated from legacy db/issues-pull-requests-structure.sql, except
--   `pinned_issues` from legacy db/collab-structure.sql (`PinnedIssue < ApplicationRecord::Collab`),
-- moved into this domain so pins share the issue tables' keyspace.
-- Issue/PR numbers come from `repository_sequences` (schemas/repositories).
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dumps; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Pull request tables are added by 0002.
-- Online: n/a (creates empty tables).

CREATE TABLE `issues` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `user_id` bigint unsigned DEFAULT NULL,
  `issue_comments_count` int DEFAULT '0',
  `number` int DEFAULT '0',
  `position` float DEFAULT '1',
  `title` varbinary(1024) DEFAULT NULL,
  `state` enum('closed','open') COLLATE utf8mb3_general_ci DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `closed_at` datetime DEFAULT NULL,
  `pull_request_id` bigint unsigned DEFAULT NULL,
  `milestone_id` bigint unsigned DEFAULT NULL,
  `assignee_id` bigint unsigned DEFAULT NULL,
  `contributed_at_timestamp` bigint DEFAULT NULL,
  `contributed_at_offset` mediumint DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `has_pull_request` tinyint(1) GENERATED ALWAYS AS ((`pull_request_id` is not null)) VIRTUAL NOT NULL,
  `locked_at` datetime(6) DEFAULT NULL,
  `compressed_body` mediumblob,
  `state_reason` tinyint unsigned DEFAULT NULL,
  `issue_type_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issues_on_pull_request_id_unique` (`pull_request_id`),
  KEY `index_issues_on_milestone_id` (`milestone_id`),
  KEY `index_issues_on_user_id_and_state_and_pull_request_id` (`user_id`,`state`,`pull_request_id`),
  KEY `index_issues_on_repository_id_and_number` (`repository_id`,`number`),
  KEY `index_issues_on_user_id_and_user_hidden` (`user_id`,`user_hidden`),
  KEY `index_issues_on_repository_id_and_user_id` (`repository_id`,`user_id`),
  KEY `index_issues_on_repository_id_and_state_and_user_hidden` (`repository_id`,`state`,`user_hidden`),
  KEY `repository_id_and_state_and_pull_request_id_and_user` (`repository_id`,`state`,`pull_request_id`,`user_hidden`,`user_id`),
  KEY `index_issues_on_repository_id_and_pull_request_id_and_created_at` (`repository_id`,`pull_request_id`,`created_at`),
  KEY `index_issues_on_repository_id_and_pull_request_id_and_closed_at` (`repository_id`,`pull_request_id`,`closed_at`),
  KEY `index_issues_on_user_id_and_repository_id` (`user_id`,`repository_id`),
  KEY `index_issues_on_repository_id_and_user_hidden_and_user_id` (`repository_id`,`user_hidden`,`user_id`),
  KEY `repository_id_and_updated_at_and_state_and_pr_id_and_user` (`repository_id`,`updated_at`,`state`,`pull_request_id`,`user_hidden`,`user_id`),
  KEY `repository_id_and_created_at_and_state_and_pr_id_and_user` (`repository_id`,`created_at`,`state`,`pull_request_id`,`user_hidden`,`user_id`,`updated_at`),
  KEY `index_issues_on_user_id_and_created_at_and_pull_request_id` (`user_id`,`created_at`,`pull_request_id`),
  KEY `issues_on_repository_id_state_created_at_id_user_hidden_user_id` (`repository_id`,`state`,`created_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`,`updated_at`),
  KEY `issues_on_repository_id_state_updated_at_id_user_hidden_user_id` (`repository_id`,`state`,`updated_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`,`created_at`),
  KEY `index_issues_on_issue_type_id` (`issue_type_id`),
  KEY `repo_id_and_state_and_has_pr_and_created_at_and_user_and_pr_id` (`repository_id`,`state`,`has_pull_request`,`created_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`),
  KEY `index_issues_repo_updated_at_id_pr_state_user_hidden_user` (`repository_id`,`updated_at`,`id`,`has_pull_request`,`state`,`user_hidden`,`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `labels` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varbinary(1024) NOT NULL,
  `color` varchar(10) DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `lowercase_name` varbinary(1024) DEFAULT NULL,
  `description` varbinary(400) DEFAULT NULL,
  `label_name` varchar(256) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `archived_at` datetime(6) DEFAULT NULL COMMENT 'Timestamp (datetime) when the label was archived. NULL indicates an active label',
  `archived_by_id` bigint unsigned DEFAULT NULL COMMENT 'User ID of the actor who archived the label. NULL if never archived',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_labels_on_repository_id_and_label_name` (`repository_id`,`label_name`),
  KEY `index_labels_on_name` (`name`),
  KEY `index_labels_on_repository_id_and_name` (`repository_id`,`name`),
  KEY `index_labels_on_repository_id_and_lowercase_name` (`repository_id`,`lowercase_name`(15)),
  KEY `index_labels_on_label_name` (`label_name`),
  KEY `index_labels_on_updated_at` (`updated_at`),
  KEY `index_labels_on_repository_id_and_archived_at` (`repository_id`,`archived_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `issues_labels` (
  `issue_id` bigint unsigned DEFAULT NULL,
  `label_id` bigint DEFAULT NULL,
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issues_labels_on_issue_id_and_label_id` (`issue_id`,`label_id`),
  KEY `index_issues_labels_on_label_id_and_issue_id` (`label_id`,`issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `milestones` (
  `id` int unsigned NOT NULL AUTO_INCREMENT,
  `title` mediumblob,
  `description` mediumblob,
  `due_on` datetime DEFAULT NULL,
  `created_by_id` int unsigned NOT NULL,
  `repository_id` int unsigned NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `state` varchar(30) DEFAULT NULL,
  `number` int unsigned DEFAULT '0',
  `open_issue_count` int unsigned DEFAULT '0',
  `closed_issue_count` int unsigned DEFAULT '0',
  `closed_at` timestamp NULL DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  KEY `index_milestones_on_created_by_id` (`created_by_id`),
  KEY `index_milestones_on_number` (`number`),
  KEY `index_milestones_on_repository_id` (`repository_id`),
  KEY `index_milestones_on_user_hidden_and_created_by_id` (`user_hidden`,`created_by_id`),
  KEY `index_milestones_on_repository_id_and_updated_at` (`repository_id`,`updated_at`),
  KEY `index_milestones_on_repository_id_and_state_and_updated_at` (`repository_id`,`state`,`updated_at`),
  KEY `index_milestones_on_repository_id_and_due_on` (`repository_id`,`due_on`),
  KEY `index_milestones_on_repository_id_and_state_and_due_on` (`repository_id`,`state`,`due_on`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `repository_milestones_sequences` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint NOT NULL,
  `number` int NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_milestones_sequences_on_repository_id` (`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `assignments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `assignee_id` bigint unsigned NOT NULL,
  `assignee_type` varchar(255) DEFAULT NULL,
  `issue_id` bigint unsigned NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_assignments_on_issue_id_and_assignee_id` (`issue_id`,`assignee_id`),
  KEY `index_assignments_on_assignee_and_issue_id` (`assignee_id`,`issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `issue_comments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_id` bigint unsigned NOT NULL,
  `user_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `formatter` varchar(20) DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `comment_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `comment_hidden_reason` varbinary(1024) DEFAULT NULL,
  `comment_hidden_classifier` varchar(50) DEFAULT NULL,
  `comment_hidden_by` int DEFAULT NULL,
  `compressed_body` mediumblob,
  PRIMARY KEY (`id`),
  KEY `index_issue_comments_on_repository_id_and_created_at` (`repository_id`,`created_at`),
  KEY `index_issue_comments_on_repository_id_and_issue_id_and_user_id` (`repository_id`,`issue_id`,`user_id`),
  KEY `index_issue_comments_on_user_hidden_and_user_id` (`user_hidden`,`user_id`),
  KEY `index_issue_comments_on_repo_user_id_user_hidden_and_issue_id` (`repository_id`,`user_id`,`user_hidden`,`issue_id`),
  KEY `index_issue_comments_on_user_id_and_created_at` (`user_id`,`created_at`),
  KEY `index_issue_comments_on_user_id_and_updated_at` (`user_id`,`updated_at`),
  KEY `index_issue_comments_on_user_id_repo_id_user_hidden_updated_at` (`user_id`,`repository_id`,`user_hidden`,`updated_at`),
  KEY `index_issue_comments_on_issue_id_and_user_hidden_user_id` (`issue_id`,`user_hidden`,`user_id`),
  KEY `index_on_issue_id_and_user_id_user_hidden_created_at` (`issue_id`,`user_id`,`user_hidden`,`created_at`),
  KEY `index_issue_comments_on_repo_updated_id_user_hidden_user_issue` (`repository_id`,`updated_at`,`id`,`user_hidden`,`user_id`,`issue_id`),
  KEY `idx_ic_repo_created_updated_userhidden_user_id_issue_id` (`repository_id`,`created_at`,`updated_at`,`user_hidden`,`user_id`,`issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `issue_comment_edits` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_comment_id` bigint unsigned NOT NULL,
  `edited_at` datetime NOT NULL,
  `editor_id` bigint unsigned NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `deleted_at` datetime DEFAULT NULL,
  `deleted_by_id` bigint unsigned DEFAULT NULL,
  `user_content_edit_id` bigint unsigned DEFAULT NULL,
  `compressed_diff` mediumblob,
  `repository_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issue_comment_edits_on_user_content_edit_id` (`user_content_edit_id`),
  KEY `index_issue_comment_edits_on_issue_comment_id` (`issue_comment_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `issue_reactions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_id` bigint unsigned NOT NULL,
  `content` varchar(30) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `user_id` bigint unsigned NOT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issue_reactions_identity` (`user_id`,`issue_id`,`content`),
  KEY `index_on_issue_id_content_created_at` (`issue_id`,`content`,`created_at`),
  KEY `index_on_user_hidden_user_id` (`user_hidden`,`user_id`),
  KEY `index_on_issue_id_user_hidden_created_at` (`issue_id`,`user_hidden`,`created_at`),
  KEY `idx_issue_id_user_hidden_content_created_at` (`issue_id`,`user_hidden`,`content`,`created_at`),
  KEY `idx_issue_id_content_user_hidden_created_at_id_user_id` (`issue_id`,`content`,`user_hidden`,`created_at`,`id`,`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `issue_comment_reactions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_comment_id` bigint unsigned NOT NULL,
  `content` varchar(30) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `user_id` bigint unsigned NOT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issue_comment_reactions_identity` (`user_id`,`issue_comment_id`,`content`),
  KEY `index_on_comment_id_content_created_at` (`issue_comment_id`,`content`,`created_at`),
  KEY `index_on_user_hidden_user_id` (`user_hidden`,`user_id`),
  KEY `index_on_comment_id_user_hidden_created_at` (`issue_comment_id`,`user_hidden`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `issue_events` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_id` bigint unsigned DEFAULT NULL,
  `actor_id` bigint unsigned DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `event` enum('abandoned_review','added_to_merge_queue','added_to_project','assigned','auto_merge_disabled','auto_merge_enabled','auto_rebase_enabled','auto_squash_enabled','automatic_base_change_failed','automatic_base_change_succeeded','base_ref_changed','base_ref_deleted','base_ref_force_pushed','closed','comment_deleted','connected','convert_to_draft','converted_note_to_issue','converted_to_discussion','demilestoned','deployed','deployment_environment_changed','disconnected','head_ref_cleaned','head_ref_deleted','head_ref_force_pushed','head_ref_restored','labeled','locked','marked_as_duplicate','mentioned','merged','milestoned','moved_columns_in_project','pinned','ready_for_review','referenced','removed_from_merge_queue','removed_from_project','renamed','reopened','reverted','review_abandoned','review_dismissed','review_request_removed','review_requested','review_unrequested','signoff','signoff_canceled','slash_command_executed','subscribed','transferred','unassigned','unlabeled','unlocked','unmarked_as_duplicate','unpinned','unsubscribed','user_blocked','converted_from_draft','added_to_project_v2','removed_from_project_v2','project_v2_item_status_changed','sub_issue_added','sub_issue_removed','parent_issue_added','parent_issue_removed','issue_type_added','issue_type_removed','issue_type_changed','copilot_work_started','copilot_work_finished','copilot_work_finished_failure','blocked_by_added','blocked_by_removed','blocking_added','blocking_removed','issue_field_added','issue_field_removed','issue_field_changed','issue_comment_pinned','issue_comment_unpinned','archived','unarchived','copilot_pull_request_created','added_to_stack','removed_from_stack','relates_to_added','relates_to_removed') COLLATE utf8mb3_general_ci NOT NULL,
  `commit_id` varchar(64) COLLATE utf8mb3_general_ci DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `commit_repository_id` bigint unsigned DEFAULT NULL,
  `referencing_issue_id` bigint unsigned DEFAULT NULL,
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `source_id` varchar(36) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issue_events_on_issue_id_and_event_and_commit_id` (`issue_id`,`event`,`commit_id`),
  UNIQUE KEY `index_issue_events_on_issue_id_and_ref_issue_id` (`issue_id`,`event`,`referencing_issue_id`),
  UNIQUE KEY `idx_issue_events_event_source_id_issue_id` (`event`,`source_id`,`issue_id`),
  KEY `index_issue_events_on_repository_id_event` (`repository_id`,`event`),
  KEY `index_issue_events_on_repo_id_issue_id_and_event` (`repository_id`,`issue_id`,`event`),
  KEY `index_issue_events_on_actor_id_and_event_and_created_at` (`actor_id`,`event`,`created_at`),
  KEY `index_issue_events_on_repository_id_and_created_at` (`repository_id`,`created_at`),
  KEY `index_issue_events_on_issue_id_and_event_and_created_at` (`issue_id`,`event`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `issue_event_details` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `issue_event_id` bigint unsigned NOT NULL,
  `label_id` bigint DEFAULT NULL,
  `label_name` varbinary(1024) DEFAULT NULL,
  `label_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `label_text_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `milestone_title` varbinary(1024) DEFAULT NULL,
  `subject_id` bigint unsigned DEFAULT NULL,
  `subject_type` varchar(20) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `title_was` varbinary(1024) DEFAULT NULL,
  `title_is` varbinary(1024) DEFAULT NULL,
  `deployment_id` bigint unsigned DEFAULT NULL,
  `ref` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `before_commit_oid` char(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `after_commit_oid` char(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `pull_request_review_state_was` int DEFAULT NULL,
  `message` mediumblob,
  `pull_request_review_id` bigint unsigned DEFAULT NULL,
  `column_name` varbinary(1024) DEFAULT NULL,
  `previous_column_name` varbinary(1024) DEFAULT NULL,
  `card_id` bigint unsigned DEFAULT NULL,
  `review_request_id` bigint unsigned DEFAULT NULL,
  `performed_by_project_workflow_action_id` bigint unsigned DEFAULT NULL,
  `lock_reason` varchar(30) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `milestone_id` bigint unsigned DEFAULT NULL,
  `deployment_status_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `block_duration_days` int DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `state_reason` tinyint unsigned DEFAULT NULL,
  `project_id` bigint unsigned DEFAULT NULL,
  `project_previous_status` text COLLATE utf8mb4_unicode_520_ci,
  `project_status` text COLLATE utf8mb4_unicode_520_ci,
  `issue_type_id` bigint unsigned DEFAULT NULL,
  `issue_type_name` varchar(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `issue_type_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `prev_issue_type_id` bigint unsigned DEFAULT NULL,
  `prev_issue_type_name` varchar(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `prev_issue_type_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `trigger_source_type` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `trigger_source_url` text COLLATE utf8mb4_unicode_520_ci,
  `issue_field_id` bigint unsigned DEFAULT NULL,
  `issue_field_name` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `issue_field_data_type` tinyint DEFAULT NULL,
  `issue_field_value` json DEFAULT NULL,
  `prev_issue_field_value` json DEFAULT NULL,
  `issue_field_value_color` int DEFAULT NULL,
  `prev_issue_field_value_color` int DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_issue_event_details_on_issue_event_id_and_subject_type` (`issue_event_id`,`subject_type`),
  KEY `index_issue_event_details_on_subject_id_and_subject_type` (`subject_id`,`subject_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `sub_issues` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `source_issue_id` bigint unsigned NOT NULL,
  `source_repository_id` bigint unsigned NOT NULL,
  `target_issue_id` bigint unsigned NOT NULL,
  `priority` bigint unsigned NOT NULL,
  `actor_id` bigint unsigned NOT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_sub_issues_on_source_issue_id_and_priority` (`source_issue_id`,`priority`),
  UNIQUE KEY `index_sub_issues_on_source_issue_id_and_target_issue_id` (`source_issue_id`,`target_issue_id`),
  KEY `index_sub_issues_on_source_repository_id_and_source_issue_id` (`source_repository_id`,`source_issue_id`),
  KEY `index_sub_issues_on_target_issue_id` (`target_issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `sub_issue_lists` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_id` bigint unsigned NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `total` int NOT NULL,
  `completed` int NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `height` tinyint unsigned NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_sub_issue_lists_on_issue_id` (`issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `pinned_issues` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `issue_id` bigint unsigned NOT NULL,
  `pinned_by_id` bigint unsigned NOT NULL,
  `sort` varchar(126) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_pinned_issues_on_repository_id_and_issue_id` (`repository_id`,`issue_id`),
  KEY `index_pinned_issues_on_repository_id_and_sort` (`repository_id`,`sort`),
  KEY `index_pinned_issues_on_issue_id` (`issue_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

