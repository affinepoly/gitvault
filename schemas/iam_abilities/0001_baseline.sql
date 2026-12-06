-- Baseline for schema domain `iam_abilities` (fundamental 03, decision 2).
-- Generated from legacy db/abilities-structure.sql. Column types, indexes, unique keys,
-- charsets and collations are kept verbatim from the dump; only
-- DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Collation normalisation (fundamental 03, open question 2) is left to a
-- later forward migration so this file stays diffable against legacy.
-- fine_grained_permissions also appears in abilities-structure.sql but schema-domains.yml assigns it to iam; ported there.
-- Online: n/a (creates empty tables).

CREATE TABLE `abilities` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `actor_id` bigint unsigned NOT NULL,
  `actor_type` varchar(40) NOT NULL,
  `action` tinyint unsigned NOT NULL,
  `subject_id` bigint unsigned NOT NULL,
  `subject_type` varchar(60) NOT NULL,
  `priority` tinyint unsigned NOT NULL DEFAULT '1',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `parent_id` bigint unsigned NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_abilities_by_identity` (`actor_id`,`subject_id`,`actor_type`,`subject_type`,`priority`,`parent_id`),
  KEY `index_abilities_on_parent_id` (`parent_id`),
  KEY `subject_and_actor_and_priority_and_action` (`subject_id`,`subject_type`,`actor_type`,`actor_id`,`priority`,`action`),
  KEY `actor_and_subject_and_priority_and_action` (`actor_id`,`actor_type`,`subject_type`,`subject_id`,`priority`,`action`),
  KEY `subject_and_action_and_actor_type_and_priority_and_actor_id` (`subject_id`,`subject_type`,`action`,`actor_type`,`priority`,`actor_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `roles` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varbinary(255) NOT NULL,
  `owner_id` bigint unsigned DEFAULT NULL,
  `owner_type` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `base_role_id` bigint unsigned DEFAULT NULL,
  `description` varbinary(608) DEFAULT NULL,
  `target_type` varchar(60) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_roles_on_name_and_owner_id_and_owner_type` (`name`,`owner_id`,`owner_type`),
  KEY `index_roles_on_owner_id_and_owner_type` (`owner_id`,`owner_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `role_permissions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `role_id` bigint unsigned NOT NULL,
  `fine_grained_permission_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `action` varchar(60) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_role_perms_by_role_and_fgp` (`fine_grained_permission_id`,`role_id`),
  KEY `index_role_permissions_on_role_id_and_action` (`role_id`,`action`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `user_roles` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `role_id` bigint unsigned NOT NULL,
  `target_id` bigint unsigned NOT NULL,
  `target_type` varchar(60) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `actor_type` varchar(60) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `actor_id` bigint unsigned NOT NULL,
  `conditions` json DEFAULT NULL,
  `conditions_target` varchar(16) COLLATE utf8mb4_unicode_520_ci GENERATED ALWAYS AS (coalesce(json_unquote(json_extract(`conditions`,_utf8mb4'$.target')),_utf8mb4'direct')) VIRTUAL,
  `conditions_target_ids` json GENERATED ALWAYS AS (coalesce(json_extract(`conditions`,_utf8mb4'$.target_ids'))) VIRTUAL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_user_roles_on_role_target_type_actor` (`role_id`,`target_id`,`target_type`,`actor_type`,`actor_id`),
  KEY `idx_user_roles_actor_role_and_target` (`actor_id`,`actor_type`,`role_id`,`target_id`,`target_type`),
  KEY `index_user_roles_on_role_id_and_actor_type_and_actor_id` (`role_id`,`actor_type`,`actor_id`),
  KEY `index_user_roles_on_actor_and_target` (`actor_id`,`actor_type`,`target_id`,`target_type`),
  KEY `index_user_roles_on_target_id_and_target_type_actor_conditions` (`target_id`,`target_type`,`actor_type`,`conditions_target`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `apps_key_values` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `key` varchar(255) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `value` blob NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `expires_at` datetime(6) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_apps_key_values_on_key` (`key`),
  KEY `index_apps_key_values_on_expires_at` (`expires_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

