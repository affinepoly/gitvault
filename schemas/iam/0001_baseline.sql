-- Baseline for schema domain `iam` (fundamental 03, decision 2).
-- Generated from legacy db/iam-structure.sql. Column types, indexes, unique keys,
-- charsets and collations are kept verbatim from the dump; only
-- DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Collation normalisation (fundamental 03, open question 2) is left to a
-- later forward migration so this file stays diffable against legacy.
-- 
-- Online: n/a (creates empty tables).

CREATE TABLE `fine_grained_permissions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `action` varchar(255) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `custom_roles_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `target_type` varchar(60) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_fine_grained_permissions_on_action` (`action`),
  KEY `index_fine_grained_permissions_on_custom_roles_enabled` (`custom_roles_enabled`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `abilities_permissions_routing` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `cluster` int NOT NULL DEFAULT '0',
  `subject_type` varchar(60) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_abilities_permissions_routing_by_cluster` (`cluster`,`subject_type`),
  KEY `index_abilities_permissions_routing_by_subject_type` (`subject_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

