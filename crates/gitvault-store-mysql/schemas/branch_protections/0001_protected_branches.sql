-- Legacy classic branch protection tables, copied verbatim from
-- /work/decoded/db/repositories-structure.sql (the `repositories` cluster).
-- Read by MysqlProtectionStore; the rewrite never writes them.
-- Line numbers: branch_actor_allowances 2, protected_branches 398,
-- required_deployments 1159, required_status_checks 1171,
-- review_dismissal_allowances 1182.

CREATE TABLE `branch_actor_allowances` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `protected_branch_id` bigint unsigned NOT NULL,
  `actor_id` bigint unsigned NOT NULL,
  `actor_type` varchar(40) COLLATE utf8mb4_unicode_520_ci NOT NULL,
  `policy` int NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_branch_actor_allowances_policy_actor` (`protected_branch_id`,`policy`,`actor_id`,`actor_type`,`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `protected_branches` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `name` varbinary(1024) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `creator_id` bigint unsigned NOT NULL,
  `required_status_checks_enforcement_level` int NOT NULL DEFAULT '0',
  `block_force_pushes_enforcement_level` int NOT NULL DEFAULT '2',
  `block_deletions_enforcement_level` int NOT NULL DEFAULT '2',
  `strict_required_status_checks_policy` tinyint(1) NOT NULL DEFAULT '1',
  `authorized_actors_only` tinyint(1) NOT NULL DEFAULT '0',
  `pull_request_reviews_enforcement_level` int NOT NULL DEFAULT '0',
  `authorized_dismissal_actors_only` tinyint(1) NOT NULL DEFAULT '0',
  `admin_enforced` tinyint(1) NOT NULL DEFAULT '0',
  `dismiss_stale_reviews_on_push` tinyint(1) NOT NULL DEFAULT '0',
  `require_code_owner_review` tinyint(1) NOT NULL DEFAULT '0',
  `signature_requirement_enforcement_level` int NOT NULL DEFAULT '0',
  `required_approving_review_count` tinyint NOT NULL DEFAULT '1',
  `linear_history_requirement_enforcement_level` int NOT NULL DEFAULT '0',
  `allow_force_pushes_enforcement_level` int NOT NULL DEFAULT '0',
  `allow_deletions_enforcement_level` int NOT NULL DEFAULT '0',
  `merge_queue_enforcement_level` int NOT NULL DEFAULT '0',
  `required_deployments_enforcement_level` int NOT NULL DEFAULT '0',
  `ignore_approvals_from_contributors` tinyint(1) NOT NULL DEFAULT '0',
  `required_review_thread_resolution_enforcement_level` int NOT NULL DEFAULT '0',
  `create_protected` tinyint(1) NOT NULL DEFAULT '0',
  `require_last_push_approval` tinyint(1) NOT NULL DEFAULT '0',
  `lock_branch_enforcement_level` int NOT NULL DEFAULT '0',
  `lock_allows_fetch_and_merge` tinyint(1) NOT NULL DEFAULT '0',
  `migration_stage` int NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_protected_branches_on_repository_id_and_name` (`repository_id`,`name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `required_deployments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `protected_branch_id` bigint unsigned NOT NULL,
  `environment` varchar(255) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_required_deployments_on_protected_branch_and_environment` (`protected_branch_id`,`environment`),
  KEY `index_required_deployments_on_environment_id` (`environment_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `required_status_checks` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `protected_branch_id` bigint unsigned NOT NULL,
  `context` varbinary(1024) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `integration_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_required_status_checks_on_id_and_context` (`protected_branch_id`,`context`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `review_dismissal_allowances` (
  `id` int NOT NULL AUTO_INCREMENT,
  `protected_branch_id` int NOT NULL,
  `actor_id` int NOT NULL,
  `actor_type` varchar(255) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_review_dismissal_allowances_on_branch_and_actor` (`protected_branch_id`,`actor_id`,`actor_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

