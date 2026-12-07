-- `releases` and `repository_latest_releases` of schema domain
-- `repositories` (db/schema-domains.yml), read and written by
-- gitvault_store_mysql::releases::MysqlReleaseStore.
-- Generated from legacy db/repositories-structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `releases` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varbinary(1024) DEFAULT NULL,
  `tag_name` varbinary(1024) NOT NULL,
  `body` mediumtext COLLATE utf8mb4_unicode_520_ci,
  `author_id` bigint unsigned NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `state` int DEFAULT '0',
  `pending_tag` varbinary(1024) DEFAULT NULL,
  `prerelease` tinyint(1) NOT NULL DEFAULT '0',
  `target_commitish` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `published_at` datetime DEFAULT NULL,
  `formatter` varchar(20) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `attestation_id` bigint unsigned DEFAULT NULL,
  `immutable` tinyint(1) NOT NULL DEFAULT '0',
  `deleted_at` datetime(6) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `by_published` (`repository_id`,`published_at`),
  KEY `by_repo_and_tag` (`repository_id`,`tag_name`(50)),
  KEY `by_repo_and_state_and_prerelease_and_created_at_and_updated_at` (`repository_id`,`state`,`prerelease`,`created_at`,`updated_at`),
  KEY `index_releases_on_author_id` (`author_id`),
  KEY `by_repo_and_pending_tag` (`repository_id`,`pending_tag`(50))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `repository_latest_releases` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `release_id` bigint unsigned NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_latest_releases_on_release_id` (`release_id`),
  UNIQUE KEY `index_repository_latest_releases_on_repository_id` (`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
