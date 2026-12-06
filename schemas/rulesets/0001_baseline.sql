-- Baseline for the repository ruleset tables (fundamental 03, decision 2).
-- Generated from legacy db/repositories-structure.sql. Column types, indexes, unique keys,
-- charsets and collations are kept verbatim from the dump; only
-- DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- These tables live in the legacy `repositories` keyspace next to the tables in
-- schemas/repositories/0001_baseline.sql (repositories, repository_networks, ...),
-- which this file does not repeat. Apply that baseline first.
-- Owner in legacy db/tableowners.yaml: gitvault/branch_protection_rule.
-- Online: n/a (creates empty tables).

CREATE TABLE `repository_rulesets` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varchar(255) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `source_id` bigint unsigned NOT NULL,
  `source_type` varchar(100) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `enforcement` tinyint unsigned NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `bypass_prohibited` tinyint unsigned NOT NULL DEFAULT '0',
  `target` tinyint unsigned NOT NULL DEFAULT '0',
  `deploy_key_bypass` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_rulesets_on_source_id_and_source_type_and_name` (`source_id`,`source_type`,`name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `repository_rule_configurations` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `parameters` json DEFAULT NULL,
  `rule_type` varchar(100) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `created_by_id` bigint unsigned DEFAULT NULL,
  `updated_by_id` bigint unsigned DEFAULT NULL,
  `repository_ruleset_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_rule_configurations_ruleset_id` (`repository_ruleset_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `repository_rule_conditions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `parameters` json NOT NULL,
  `target` tinyint unsigned NOT NULL,
  `condition_type` varchar(100) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `repository_ruleset_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_repository_rule_conditions_on_repository_ruleset_id` (`repository_ruleset_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `repository_ruleset_bypass_actors` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_ruleset_id` bigint unsigned NOT NULL,
  `actor_id` bigint unsigned DEFAULT NULL,
  `actor_type` varchar(100) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `bypass_mode` tinyint unsigned NOT NULL DEFAULT '0',
  `type` varchar(100) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_ruleset_actor` (`repository_ruleset_id`,`actor_id`,`actor_type`),
  KEY `index_repository_ruleset_type_actor` (`repository_ruleset_id`,`type`,`actor_id`,`actor_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

