-- Baseline for schema domain `notifications_summaries` (fundamental 03, decision 2).
-- Generated from legacy db/notifications-summaries-structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `notification_summaries` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `list_type` varchar(64) COLLATE utf8mb4_unicode_520_ci NOT NULL DEFAULT 'Repository',
  `list_id` bigint unsigned NOT NULL,
  `raw_data` blob,
  `thread_key` varchar(80) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `unique_notification_summaries_list_id_list_type_thread_key` (`list_id`,`list_type`,`thread_key`),
  KEY `idx_updated_at_id_list_id_list_type_thread_key` (`updated_at`,`id`,`list_id`,`list_type`,`thread_key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
