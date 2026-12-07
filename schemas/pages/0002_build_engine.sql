-- The rewrite's Pages build engine (gitvault-pages `engine`), which
-- replaces the legacy builder and `pages-deployer` services.
-- * `page_builds.warning`: build warnings, one per line (legacy mails them
--   and keeps no column).
-- * `pages_build_jobs`: the build queue (`BuildQueue`): one waiting job per
--   site, leases for the worker that runs it; times are Unix milliseconds.
-- * `pages_build_dedupe_keys`: enqueue keys already seen (the outbox event
--   of a push), so a redelivered event does not build twice.
-- * `pages_deployment_statuses`: status per repository and deployment id
--   (`DeploymentStatuses`); legacy keeps these in the deployer service.
-- Online: `ADD COLUMN` of a nullable column is instant in MySQL 8; the rest
-- creates empty tables.

ALTER TABLE `page_builds` ADD COLUMN `warning` text;

CREATE TABLE `pages_build_jobs` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `page_id` bigint unsigned NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `ref_name` varbinary(1024) DEFAULT NULL,
  `commit_oid` varchar(64) DEFAULT NULL,
  `pusher_id` bigint unsigned DEFAULT NULL,
  `attempts` int unsigned NOT NULL DEFAULT '0',
  `due_at_ms` bigint unsigned NOT NULL,
  `lease_owner` varchar(255) DEFAULT NULL,
  `lease_until_ms` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_pages_build_jobs_on_page_id` (`page_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `pages_build_dedupe_keys` (
  `dedupe_key` varbinary(255) NOT NULL,
  `created_at_ms` bigint unsigned NOT NULL,
  PRIMARY KEY (`dedupe_key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `pages_deployment_statuses` (
  `repository_id` bigint unsigned NOT NULL,
  `deployment_id` varbinary(64) NOT NULL,
  `status` varchar(64) NOT NULL,
  `in_progress` tinyint(1) NOT NULL DEFAULT '0',
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`repository_id`,`deployment_id`),
  KEY `index_pages_deployment_statuses_on_repository_id_and_in_progress` (`repository_id`,`in_progress`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
