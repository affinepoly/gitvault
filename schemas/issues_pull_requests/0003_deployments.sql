-- Deployments of schema domain `issues_pull_requests` (db/schema-domains.yml),
-- read and written by the checks adapter's DeploymentStore.
-- Generated from legacy db/issues-pull-requests-structure.sql.
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dump; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `deployments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `description` blob,
  `payload` mediumblob,
  `sha` varchar(64) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `creator_id` bigint unsigned NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `ref` varbinary(1024) DEFAULT NULL,
  `environment` varchar(255) DEFAULT 'production',
  `task` varchar(128) DEFAULT 'deploy',
  `transient_environment` tinyint(1) NOT NULL DEFAULT '0',
  `production_environment` tinyint(1) NOT NULL DEFAULT '0',
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `latest_deployment_status_id` bigint unsigned DEFAULT NULL,
  `latest_environment` varchar(255) DEFAULT NULL,
  `latest_status_state` varchar(25) DEFAULT NULL,
  `check_run_id` bigint DEFAULT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  `latest_environment_id` bigint unsigned DEFAULT NULL,
  `tree_oid` varchar(64) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_deployments_on_repository_environment_prod_and_transient` (`repository_id`,`environment`,`production_environment`,`transient_environment`),
  KEY `index_deployments_on_repository_latest_env_created_at` (`repository_id`,`latest_environment`,`created_at`),
  KEY `index_deployments_on_sha_repository_latest_env_created_at` (`repository_id`,`sha`,`latest_environment`,`created_at`),
  KEY `index_deployments_on_repository_latest_status_state` (`repository_id`,`latest_environment`,`latest_status_state`),
  KEY `index_deployments_on_check_run_id` (`check_run_id`),
  KEY `index_deployments_on_repo_id_created_and_latest_environment` (`repository_id`,`created_at`,`latest_environment`),
  KEY `index_deployments_on_repository_id_and_tree_oid` (`repository_id`,`tree_oid`),
  KEY `index_deployments_on_repository_id_latest_status_and_created` (`repository_id`,`latest_status_state`,`created_at`),
  KEY `index_deployments_on_repository_id_ref_and_created` (`repository_id`,`ref`,`created_at`),
  KEY `index_deployments_on_repository_id_creator_id_and_created` (`repository_id`,`creator_id`,`created_at`),
  KEY `index_deployments_on_repository_id_environment_and_created` (`repository_id`,`environment`,`created_at`),
  KEY `index_deployments_on_repository_id_latest_status_transient` (`repository_id`,`latest_environment`,`latest_status_state`,`transient_environment`),
  KEY `index_deployments_on_repository_id_environment_and_sha` (`repository_id`,`environment`,`sha`),
  KEY `index_check_run_id_repository_id_created_at` (`check_run_id`,`repository_id`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `deployment_statuses` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `state` varchar(25) NOT NULL DEFAULT 'unknown',
  `description` text,
  `target_url` varbinary(1024) DEFAULT NULL,
  `deployment_id` bigint unsigned NOT NULL,
  `creator_id` bigint unsigned NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `environment_url` text,
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `environment` varchar(255) DEFAULT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_deployment_statuses_on_deployment_id` (`deployment_id`),
  KEY `index_deployment_statuses_on_deployment_id_and_environment` (`deployment_id`,`environment`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
