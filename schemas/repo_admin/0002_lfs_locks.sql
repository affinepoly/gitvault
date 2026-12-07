-- Git LFS file locks (Git LFS locking API), owned by the rewrite: legacy
-- keeps locks outside MySQL. One lock per repository and path.
-- Online: n/a (creates an empty table).

CREATE TABLE `lfs_locks` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `path` varbinary(1024) NOT NULL,
  `ref_name` varbinary(1024) DEFAULT NULL,
  `owner_id` bigint unsigned NOT NULL,
  `locked_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_lfs_locks_on_repository_id_and_path` (`repository_id`,`path`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
