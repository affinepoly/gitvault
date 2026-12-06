-- Legacy `abilities` table, copied verbatim from
-- /work/decoded/db/abilities-structure.sql:2 (a different cluster from the
-- protected branch tables). Push restrictions ("authorized actors") are stored
-- here as rows with subject_type = 'ProtectedBranch' and priority = 1 (direct).

CREATE TABLE `abilities` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `actor_id` bigint unsigned NOT NULL,
  `actor_type` varchar(40) NOT NULL,
  `action` tinyint unsigned NOT NULL,
  `subject_id` bigint unsigned NOT NULL,
  `subject_type` varchar(60) NOT NULL,
  `priority` tinyint unsigned NOT NULL DEFAULT '1',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `parent_id` bigint unsigned NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_abilities_by_identity` (`actor_id`,`subject_id`,`actor_type`,`subject_type`,`priority`,`parent_id`),
  KEY `index_abilities_on_parent_id` (`parent_id`),
  KEY `subject_and_actor_and_priority_and_action` (`subject_id`,`subject_type`,`actor_type`,`actor_id`,`priority`,`action`),
  KEY `actor_and_subject_and_priority_and_action` (`actor_id`,`actor_type`,`subject_type`,`subject_id`,`priority`,`action`),
  KEY `subject_and_action_and_actor_type_and_priority_and_actor_id` (`subject_id`,`subject_type`,`action`,`actor_type`,`priority`,`actor_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
