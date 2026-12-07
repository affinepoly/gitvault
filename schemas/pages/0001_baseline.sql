-- Baseline for schema domain `pages` (roadmap item 1): Pages sites, builds
-- and deployment records.
-- Generated from legacy db/pages-structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `pages` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `repository_id` bigint DEFAULT NULL,
  `cname` varchar(255) DEFAULT NULL,
  `four_oh_four` tinyint(1) DEFAULT '0',
  `status` varchar(20) DEFAULT NULL,
  `has_public_search` tinyint(1) DEFAULT '0',
  `built_revision` varchar(64) DEFAULT NULL,
  `https_redirect` tinyint(1) NOT NULL DEFAULT '0',
  `hsts_max_age` int DEFAULT NULL,
  `source` varchar(255) DEFAULT NULL,
  `source_ref_name` varbinary(1024) DEFAULT NULL,
  `source_subdir` varbinary(1024) DEFAULT NULL,
  `hsts_include_sub_domains` tinyint(1) NOT NULL DEFAULT '0',
  `hsts_preload` tinyint(1) NOT NULL DEFAULT '0',
  `public` tinyint(1) NOT NULL DEFAULT '1',
  `subdomain` varchar(130) DEFAULT NULL,
  `parent_domain` varchar(255) DEFAULT NULL COMMENT 'subdomains track the name of their parent domain',
  `www_parent_domain` varchar(255) DEFAULT NULL,
  `build_type` tinyint unsigned NOT NULL DEFAULT '0' COMMENT 'default value (0) builds with Jekyll. Other values defined by application.',
  `custom_subdomain` varchar(96) DEFAULT NULL COMMENT 'custom_subdomain is 63 characters + _{tenant shortcode}',
  `deleted_at` datetime(6) DEFAULT NULL,
  `deleted_cname` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_pages_on_repository_id` (`repository_id`),
  UNIQUE KEY `index_pages_on_unique_cname` (`cname`),
  UNIQUE KEY `index_pages_on_subdomain` (`subdomain`),
  UNIQUE KEY `index_pages_on_unique_custom_subdomain` (`custom_subdomain`),
  KEY `index_pages_on_parent_domain` (`parent_domain`),
  KEY `index_pages_on_www_parent_domain` (`www_parent_domain`),
  KEY `index_pages_on_deleted_at` (`deleted_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `page_builds` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `page_id` bigint unsigned DEFAULT NULL,
  `page_deployment_id` bigint unsigned DEFAULT NULL,
  `pages_deployment_id` bigint unsigned DEFAULT NULL,
  `raw_data` blob,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `pusher_id` bigint unsigned DEFAULT NULL,
  `commit` varchar(64) DEFAULT NULL,
  `status` varchar(255) DEFAULT NULL,
  `error` text,
  `backtrace` text,
  `duration` bigint unsigned DEFAULT NULL,
  `workflow_run_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_page_builds_on_updated_at` (`updated_at`),
  KEY `index_page_builds_on_page_id_and_updated_at` (`page_id`,`updated_at`),
  KEY `index_page_builds_on_pages_deployment_id_and_updated_at` (`pages_deployment_id`,`updated_at`),
  KEY `index_page_builds_on_page_deployment_id_and_updated_at` (`page_deployment_id`,`updated_at`),
  KEY `index_page_builds_on_page_id_and_commit` (`page_id`,`commit`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `page_deployments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `page_id` bigint unsigned NOT NULL,
  `ref_name` varbinary(1024) NOT NULL,
  `revision` varchar(64) DEFAULT NULL,
  `status` varchar(255) DEFAULT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `token` varchar(25) DEFAULT NULL,
  `final_deployment_status` smallint DEFAULT NULL,
  `check_run_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_page_deployments_on_page_id_and_ref_name` (`page_id`,`ref_name`(767)),
  UNIQUE KEY `index_page_deployments_on_page_id_and_token` (`page_id`,`token`),
  KEY `index_page_deployments_on_page_id_and_revision` (`page_id`,`revision`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
