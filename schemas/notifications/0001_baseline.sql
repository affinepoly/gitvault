-- Baseline for schema domain `notifications` (fundamental 03, decision 2).
-- Generated from legacy db/mysql2-structure.sql. Column types, indexes, unique keys,
-- charsets and collations are kept verbatim from the dump; only
-- DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Only the newsies tables the notify adapter reads and writes are included;
-- the rest of the domain (custom_inboxes, hidden_users, mobile_push_*,
-- notification_key_values) is deferred.
-- notification_entries (keyspace notifications_entries) and
-- notification_summaries (keyspace notifications_summaries) are separate
-- schema domains and are not in this file.
-- Online: n/a (creates empty tables).

CREATE TABLE `notification_subscription_events` (
  `id` int NOT NULL AUTO_INCREMENT,
  `subscription_type` varchar(255) NOT NULL,
  `subscription_id` bigint NOT NULL,
  `event_name` varchar(32) NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_events_on_subscription_type_id_and_name` (`subscription_type`,`subscription_id`,`event_name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `notification_subscriptions` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `list_type` varchar(64) NOT NULL DEFAULT 'Repository',
  `list_id` bigint unsigned NOT NULL,
  `ignored` tinyint(1) NOT NULL,
  `created_at` datetime DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_notification_subscriptions_on_user_list_type_and_list_id` (`user_id`,`list_type`,`list_id`),
  KEY `index_notification_subscriptions_on_list_ignored_and_created_at` (`list_type`,`list_id`,`ignored`,`created_at`),
  KEY `index_notification_subscriptions_on_user_list_ignored_created_at` (`user_id`,`list_type`,`ignored`,`created_at`),
  KEY `index_notification_subscriptions_on_list_ignored_and_user` (`list_type`,`list_id`,`ignored`,`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `notification_thread_subscriptions` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `list_type` varchar(64) NOT NULL DEFAULT 'Repository',
  `list_id` bigint unsigned NOT NULL,
  `ignored` tinyint(1) NOT NULL,
  `reason` varchar(40) DEFAULT NULL,
  `thread_key` varchar(80) NOT NULL,
  `created_at` datetime DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_on_list_type_and_list_id_and_thread_key_and_user_id` (`list_type`,`list_id`,`thread_key`,`user_id`),
  KEY `index_notification_thread_subscriptions_on_lt_li_thrd_and_ignore` (`list_type`,`list_id`,`thread_key`,`ignored`),
  KEY `user_id_and_ignored_and_list_type_and_list_id_and_thread_key` (`user_id`,`ignored`,`list_type`,`list_id`,`thread_key`),
  KEY `index_on_list_id_user_id_reason_list_type_ignored` (`list_id`,`user_id`,`reason`,`list_type`,`ignored`),
  KEY `index_on_user_id_list_type_ignored` (`user_id`,`list_type`,`ignored`),
  KEY `index_on_list_id_user_id_list_type_ignored` (`list_id`,`user_id`,`list_type`,`ignored`),
  KEY `index_on_user_id_reason_list_type_ignored` (`user_id`,`reason`,`list_type`,`ignored`),
  KEY `index_list_type_reason_thread_key_11` (`list_type`,`reason`,`thread_key`(11))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `notification_thread_type_subscriptions` (
  `id` int NOT NULL AUTO_INCREMENT,
  `user_id` int NOT NULL,
  `list_id` int NOT NULL,
  `list_type` varchar(64) NOT NULL DEFAULT 'Repository',
  `thread_type` varchar(64) NOT NULL,
  `created_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_notification_tts_by_list_and_user` (`list_id`,`list_type`,`user_id`,`thread_type`),
  KEY `index_notification_thread_type_subscriptions_on_user_id` (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `notification_user_settings` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `raw_data` blob,
  `notify_own_via_email` tinyint(1) NOT NULL DEFAULT '0',
  `participating_web` tinyint(1) NOT NULL DEFAULT '0',
  `participating_email` tinyint(1) NOT NULL DEFAULT '1',
  `subscribed_web` tinyint(1) NOT NULL DEFAULT '0',
  `subscribed_email` tinyint(1) NOT NULL DEFAULT '1',
  `notify_comment_email` tinyint(1) NOT NULL DEFAULT '1',
  `notify_pull_request_review_email` tinyint(1) NOT NULL DEFAULT '1',
  `notify_pull_request_push_email` tinyint(1) NOT NULL DEFAULT '1',
  `vulnerability_web` tinyint(1) NOT NULL DEFAULT '0',
  `vulnerability_email` tinyint(1) NOT NULL DEFAULT '0',
  `vulnerability_cli` tinyint(1) NOT NULL DEFAULT '1',
  `continuous_integration_email` tinyint(1) NOT NULL DEFAULT '1',
  `continuous_integration_web` tinyint(1) NOT NULL DEFAULT '0',
  `continuous_integration_failures_only` tinyint(1) NOT NULL DEFAULT '1',
  `org_deploy_key_email` tinyint(1) NOT NULL DEFAULT '1',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

