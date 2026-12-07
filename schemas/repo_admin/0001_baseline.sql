-- Baseline for schema domain `repo_admin` (roadmap item 1): repository
-- administration and Git LFS metadata.
-- Generated from legacy db/authnd-structure.sql (public_keys; keyspace
-- authentication), db/structure.sql (stars, topics, media_blobs) and
-- db/repositories-structure.sql (repository_topics), db/collab-structure.sql (key_links).
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dumps; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `public_keys` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `key` blob NOT NULL,
  `username` varchar(255) NOT NULL,
  `title` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `verified_at` datetime DEFAULT NULL,
  `creator_id` bigint unsigned DEFAULT NULL,
  `verifier_id` bigint unsigned DEFAULT NULL,
  `accessed_at` datetime DEFAULT NULL,
  `created_by` varchar(255) NOT NULL DEFAULT 'user',
  `read_only` tinyint(1) DEFAULT NULL,
  `unverification_reason` varchar(255) DEFAULT NULL,
  `oauth_authorization_id` bigint unsigned DEFAULT NULL,
  `oauth_application_id` bigint unsigned DEFAULT NULL,
  `fingerprint_sha256` varbinary(96) NOT NULL,
  `bypasses_policy` tinyint(1) DEFAULT '0' COMMENT 'Access allowed even if the deploy key policy is disabled',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_public_keys_on_fingerprint_sha256` (`fingerprint_sha256`),
  KEY `index_public_keys_on_oauth_authorization_id` (`oauth_authorization_id`),
  KEY `index_public_keys_on_user_id` (`user_id`),
  KEY `index_public_keys_on_repository_id` (`repository_id`),
  KEY `index_public_keys_on_accessed_at_and_created_at` (`accessed_at`,`created_at`),
  KEY `index_public_keys_on_repository_id_oauth_application_id` (`repository_id`,`oauth_application_id`),
  KEY `index_public_keys_on_verifier_id_and_created_at` (`verifier_id`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `stars` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `user_id` bigint NOT NULL,
  `starrable_id` bigint NOT NULL,
  `starrable_type` enum('Repository','Topic') COLLATE utf8mb3_general_ci DEFAULT NULL,
  `created_at` datetime NOT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_stars_on_user_id_starrable_id_and_starrable_type` (`user_id`,`starrable_id`,`starrable_type`),
  KEY `index_stars_on_starrable_type_and_created_at` (`starrable_type`,`created_at`),
  KEY `index_stars_on_starrable_id_starrable_type_user_hidden` (`starrable_id`,`starrable_type`,`user_hidden`),
  KEY `index_stars_on_starrable_id_and_created_at` (`starrable_id`,`created_at`),
  KEY `index_stars_on_user_id_and_created_at` (`user_id`,`created_at`),
  KEY `index_stars_on_created_at` (`created_at`),
  KEY `index_stars_on_starrable_id_and_user_hidden` (`starrable_id`,`user_hidden`),
  KEY `index_stars_on_user_hidden_and_user_id` (`user_hidden`,`user_id`),
  KEY `index_stars_on_starrable_id_type_created_user_hidden` (`starrable_id`,`starrable_type`,`created_at`,`user_hidden`),
  KEY `index_stars_on_starrable_id_starrable_type_user_and_user_hidden` (`starrable_id`,`starrable_type`,`user_id`,`user_hidden`),
  KEY `index_stars_on_user_id_and_starrable_id` (`user_id`,`starrable_id`),
  KEY `starrable_type_and_user_hidden_and_created_at_and_starrable_id` (`starrable_type`,`user_hidden`,`created_at`,`starrable_id`),
  KEY `index_stars_on_starrable_id_starrable_type_created_at_user_id` (`starrable_id`,`starrable_type`,`created_at`,`user_id`,`user_hidden`),
  KEY `user_id_and_starrable_type_and_created_at_and_starrable_id` (`user_id`,`starrable_type`,`created_at`,`starrable_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `topics` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `flagged` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `short_description` varchar(255) DEFAULT NULL,
  `description` blob,
  `created_by` varchar(100) DEFAULT NULL,
  `display_name` varchar(50) DEFAULT NULL,
  `released` varchar(25) DEFAULT NULL,
  `wikipedia_url` text,
  `url` text,
  `gitvault_url` text,
  `logo_url` text,
  `has_logo_url` tinyint(1) GENERATED ALWAYS AS ((`logo_url` is not null)) VIRTUAL NOT NULL,
  `featured` tinyint(1) NOT NULL DEFAULT '0',
  `stargazer_count` int NOT NULL DEFAULT '0',
  `applied_count` int NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_topics_on_name` (`name`),
  KEY `index_topics_on_flagged_and_name_and_applied_count` (`flagged`,`name`,`applied_count`),
  KEY `index_topics_on_short_description_and_name` (`short_description`,`name`),
  KEY `index_topics_on_featured_and_name` (`featured`,`name`),
  KEY `index_topics_on_flagged_featured_has_logo_url_short_description` (`flagged`,`featured`,`has_logo_url`,`short_description`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `media_blobs` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `oid` varchar(64) DEFAULT NULL,
  `asset_id` bigint unsigned DEFAULT NULL,
  `repository_network_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `size` bigint NOT NULL DEFAULT '0',
  `charset` varchar(255) DEFAULT NULL,
  `originating_repository_id` bigint unsigned DEFAULT NULL,
  `pusher_id` bigint unsigned DEFAULT NULL,
  `last_downloaded_at` datetime DEFAULT NULL,
  `state` int DEFAULT '0',
  `storage_blob_id` bigint unsigned DEFAULT NULL,
  `storage_provider` varchar(30) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_media_blobs_on_oid_and_network_repository_id` (`oid`,`repository_network_id`),
  KEY `index_media_blobs_on_repo_network_id_and_last_downloaded_at` (`repository_network_id`,`last_downloaded_at`),
  KEY `index_media_blobs_on_repository_network_id` (`repository_network_id`),
  KEY `index_media_blobs_on_size_and_oid_and_repository_network_id` (`size`,`oid`,`repository_network_id`),
  KEY `index_media_blobs_on_state_repo_network_id_created_at_and_size` (`state`,`repository_network_id`,`created_at`,`size`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `repository_topics` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `topic_id` bigint unsigned NOT NULL,
  `state` int NOT NULL DEFAULT '0',
  `user_id` bigint unsigned NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_topics_on_repository_id_and_topic_id` (`repository_id`,`topic_id`),
  KEY `index_repository_topics_on_topic_id_and_state_and_repository_id` (`topic_id`,`state`,`repository_id`),
  KEY `index_repository_topics_on_repository_id_and_state_and_topic_id` (`repository_id`,`state`,`topic_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `key_links` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `key_prefix` varchar(32) NOT NULL,
  `url_template` text NOT NULL,
  `owner_type` varchar(255) NOT NULL,
  `owner_id` bigint unsigned NOT NULL,
  `is_alphanumeric` tinyint(1) NOT NULL DEFAULT '1',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_key_links_on_owner_id_and_owner_type_and_key_prefix` (`owner_id`,`owner_type`,`key_prefix`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
