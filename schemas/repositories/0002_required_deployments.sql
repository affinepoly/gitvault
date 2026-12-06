-- `required_deployments` of schema domain `repositories`: the branch protection
-- child table for required deployment environments, read by MysqlProtectionStore.
-- Generated from legacy db/repositories-structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `required_deployments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `protected_branch_id` bigint unsigned NOT NULL,
  `environment` varchar(255) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_required_deployments_on_protected_branch_and_environment` (`protected_branch_id`,`environment`),
  KEY `index_required_deployments_on_environment_id` (`environment_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
