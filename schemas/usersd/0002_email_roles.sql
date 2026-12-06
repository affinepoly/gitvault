-- `email_roles` of schema domain `usersd` (db/schema-domains.yml), read and written
-- by the users adapter (primary/backup/notification email roles).
-- Generated from legacy db/structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `email_roles` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `email_id` bigint unsigned NOT NULL,
  `role` varchar(255) NOT NULL,
  `public` tinyint(1) DEFAULT '1',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_email_roles_on_email_id_and_role` (`email_id`,`role`),
  KEY `index_email_roles_on_user_id_and_role_and_email_id` (`user_id`,`role`,`email_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
