-- Review comment reactions of schema domain `issues_pull_requests` (owner
-- `pull_requests`, as 0002). Generated from legacy
-- db/issues-pull-requests-structure.sql: column types, indexes, the identity
-- unique key, charset and collation are kept verbatim from the dump.
-- Read and written by crates/adapters/gitvault-store-mysql (review_comments).
-- Online: n/a (creates an empty table).

CREATE TABLE `pull_request_review_comment_reactions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `pull_request_review_comment_id` bigint unsigned NOT NULL,
  `content` varchar(30) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `user_id` bigint unsigned NOT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_pull_request_review_comment_reactions_identity` (`user_id`,`pull_request_review_comment_id`,`content`),
  KEY `index_on_comment_id_content_created_at` (`pull_request_review_comment_id`,`content`,`created_at`),
  KEY `index_on_user_hidden_user_id` (`user_hidden`,`user_id`),
  KEY `index_on_comment_id_user_hidden_created_at` (`pull_request_review_comment_id`,`user_hidden`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
