-- `release_assets` of schema domain `asset_objects` (db/schema-domains.yml),
-- read and written by gitvault_store_mysql::releases::MysqlAssetStore.
-- Generated from legacy db/structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `release_assets` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `release_id` bigint unsigned NOT NULL,
  `uploader_id` bigint unsigned NOT NULL,
  `name` varchar(255) NOT NULL,
  `content_type` varchar(255) NOT NULL,
  `size` int NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `uploaded` tinyint(1) DEFAULT NULL,
  `guid` varchar(255) DEFAULT NULL,
  `downloads` int DEFAULT '0',
  `state` int DEFAULT '0',
  `label` varchar(255) DEFAULT NULL,
  `storage_blob_id` bigint unsigned DEFAULT NULL,
  `oid` varchar(255) DEFAULT NULL,
  `storage_provider` varchar(30) DEFAULT NULL,
  `digest` varchar(256) DEFAULT NULL,
  `quarantined` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `by_name` (`release_id`,`name`),
  KEY `by_repository_id_and_guid` (`repository_id`,`guid`),
  KEY `index_release_assets_on_state_and_release_id` (`state`,`release_id`),
  KEY `index_release_assets_on_quarantined` (`quarantined`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
