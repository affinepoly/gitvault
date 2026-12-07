-- Commit comments and their reactions, of schema domain
-- `issues_pull_requests` (db/schema-domains.yml). Generated from legacy
-- db/issues-pull-requests-structure.sql: column types, indexes, unique keys,
-- charsets and collations are kept verbatim from the dump; only DROP TABLE
-- statements and AUTO_INCREMENT counters were removed.
-- Read and written by gitvault_store_mysql::commit_comments::MysqlCommitCommentStore.
-- Online: n/a (creates empty tables).

CREATE TABLE `commit_comments` (
  `id` int NOT NULL AUTO_INCREMENT,
  `body` mediumblob,
  `commit_id` varchar(64) NOT NULL,
  `path` varbinary(1024) DEFAULT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `user_id` int DEFAULT NULL,
  `line` int DEFAULT NULL,
  `position` int DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `formatter` varchar(30) DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `comment_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `comment_hidden_reason` varbinary(1024) DEFAULT NULL,
  `comment_hidden_classifier` varchar(50) DEFAULT NULL,
  `comment_hidden_by` int DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_commit_comments_on_repository_id_and_user_id` (`repository_id`,`user_id`),
  KEY `index_commit_comments_on_user_hidden_and_user_id` (`user_hidden`,`user_id`),
  KEY `index_commit_comments_on_repo_commit_ids_and_user_hidden` (`repository_id`,`commit_id`,`user_hidden`),
  KEY `index_commit_comments_on_repo_id_and_user_hidden_and_user_id` (`repository_id`,`user_hidden`,`user_id`),
  KEY `index_commit_comments_on_commit_id` (`commit_id`),
  KEY `index_commit_comments_on_user_id_and_created_at` (`user_id`,`created_at`),
  KEY `index_commit_comments_on_user_id_and_updated_at` (`user_id`,`updated_at`),
  KEY `index_commit_comments_on_user_id_and_repository_id` (`user_id`,`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `commit_comment_reactions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `commit_comment_id` bigint unsigned NOT NULL,
  `content` varchar(30) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `user_id` bigint unsigned NOT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_commit_comment_reactions_identity` (`user_id`,`commit_comment_id`,`content`),
  KEY `index_on_comment_id_content_created_at` (`commit_comment_id`,`content`,`created_at`),
  KEY `index_on_user_hidden_user_id` (`user_hidden`,`user_id`),
  KEY `index_on_comment_id_user_hidden_created_at` (`commit_comment_id`,`user_hidden`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
