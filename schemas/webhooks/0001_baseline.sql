-- Baseline for schema domain `hooks` (fundamental 03, decision 2), directory
-- `schemas/webhooks`. The first three tables are copied verbatim from legacy
-- db/structure.sql (lines 1542-1580); only AUTO_INCREMENT counters and DROP
-- TABLE statements were removed. The remaining tables are NEW (no legacy
-- table exists) and follow fundamental 03: bigint unsigned keys, utf8mb4.

CREATE TABLE `hook_config_attributes` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `hook_id` bigint unsigned NOT NULL,
  `key` varchar(255) NOT NULL,
  `value` blob NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_hooks_on_hook_id_and_key` (`hook_id`,`key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `hook_event_subscriptions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `subscriber_id` bigint unsigned NOT NULL,
  `subscriber_type` varchar(255) NOT NULL,
  `name` varchar(255) NOT NULL,
  `created_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `by_subscriber_and_name` (`subscriber_id`,`subscriber_type`,`name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `hooks` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varchar(100) DEFAULT NULL,
  `active` tinyint(1) DEFAULT '0',
  `confirmed` tinyint(1) DEFAULT '0',
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `installation_target_type` varchar(40) NOT NULL,
  `installation_target_id` bigint unsigned NOT NULL,
  `creator_id` bigint unsigned DEFAULT NULL,
  `oauth_application_id` bigint unsigned DEFAULT NULL,
  `pinned_api_version` varchar(15) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_hooks_installation_target` (`installation_target_id`,`installation_target_type`),
  KEY `index_hooks_on_oauth_application_id` (`oauth_application_id`),
  KEY `index_hooks_on_name` (`name`),
  KEY `index_hooks_on_active` (`active`),
  KEY `index_hooks_on_installation_target_type` (`installation_target_type`),
  KEY `index_hooks_on_pinned_api_version` (`pinned_api_version`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- NEW. Delivery attempts. Legacy has no table: Hookshot (an external Go
-- service) owned delivery records (hookshot/delivery.rb:53-124 reads them
-- over HTTP). One row per attempt; a redelivery is a new row with
-- redelivery = 1. A crash between send and the processed marker re-sends
-- with the same derived guid and appends a second row (at-least-once).
-- `payload` is the envelope payload JSON, kept for redelivery; headers are
-- JSON arrays of [name, value] pairs, in order.
CREATE TABLE `hook_deliveries` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `hook_id` bigint unsigned NOT NULL,
  `guid` varchar(64) NOT NULL,
  `event` varchar(64) NOT NULL,
  `action` varchar(64) DEFAULT NULL,
  `redelivery` tinyint(1) NOT NULL DEFAULT '0',
  `url` varchar(2048) NOT NULL,
  `status_code` smallint unsigned NOT NULL,
  `status` varchar(1024) NOT NULL,
  `payload` json NOT NULL,
  `request_headers` json NOT NULL,
  `request_body` mediumblob NOT NULL,
  `response_headers` json NOT NULL,
  `response_body` mediumblob NOT NULL,
  `response_truncated` tinyint(1) NOT NULL DEFAULT '0',
  `duration_us` bigint unsigned NOT NULL,
  `delivered_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_hook_deliveries_on_hook_id_and_id` (`hook_id`,`id`),
  KEY `index_hook_deliveries_on_guid` (`guid`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

-- NEW. Fundamental 08, decision 4: outbox ids each consumer has processed,
-- written in the same transaction as the consumer's effect when the effect
-- lives in this database. Any keyspace hosting a consumer may carry its own
-- copy of this table.
CREATE TABLE `processed_events` (
  `consumer` varchar(64) NOT NULL,
  `event_id` bigint unsigned NOT NULL,
  `processed_at` datetime(6) NOT NULL,
  PRIMARY KEY (`consumer`,`event_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

-- NEW. Fundamental 08, decisions 8-9: dead-lettered outbox rows. Not unique
-- per event: several handlers may dead-letter the same row. `replayed_at`
-- is for the replay tool.
CREATE TABLE `outbox_dead_letters` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `event_id` bigint unsigned NOT NULL,
  `reason` text NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `replayed_at` datetime(6) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_outbox_dead_letters_on_event_id` (`event_id`),
  KEY `index_outbox_dead_letters_on_replayed_at_and_id` (`replayed_at`,`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
