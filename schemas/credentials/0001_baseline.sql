-- Baseline for schema domain `credentials` (fundamental 03, decision 2).
-- Tables read and written by crates/adapters/gitvault-store-mysql-credentials
-- that are not already in schemas/. Copied verbatim from the legacy dumps
-- named before each table; only DROP TABLE statements were removed.
-- The programmatic access grant tables and `permissions` are NOT here: they
-- belong to schemas/permissions and are referenced, not duplicated. `users`
-- (for the User/Organization STI type) belongs to schemas/usersd.
-- Collation normalisation is left to a later forward migration.
--
-- The one exception is `programmatic_access_tokens` at the end: legacy keeps
-- fine-grained token hashes in the external Authnd service
-- (packages/programmatic_access/app/models/user_programmatic_access.rb:74-75),
-- so no legacy DDL exists. That table is new and marked as such.
--
-- Online: n/a (creates empty tables).

-- legacy db/authnd-structure.sql
CREATE TABLE `oauth_accesses` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint NOT NULL,
  `application_id` bigint NOT NULL,
  `code` varchar(20) DEFAULT NULL,
  `raw_data` blob,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `accessed_at` datetime DEFAULT NULL,
  `hashed_token` varbinary(44) DEFAULT NULL,
  `token_last_eight` varchar(8) DEFAULT NULL,
  `fingerprint` varchar(255) DEFAULT NULL,
  `authorization_id` bigint DEFAULT NULL,
  `application_type` varchar(16) DEFAULT NULL,
  `expires_at_timestamp` bigint DEFAULT NULL,
  `installation_id` bigint DEFAULT NULL,
  `installation_type` varchar(33) DEFAULT NULL,
  `is_application` tinyint(1) GENERATED ALWAYS AS (((0 <> `application_id`) and (0 <> 1))) STORED NOT NULL,
  `last_issued_at` datetime(6) DEFAULT NULL,
  `code_challenge` varchar(44) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_oauth_accesses_on_hashed_token` (`hashed_token`),
  UNIQUE KEY `index_oauth_accesses_on_appl_id_and_code_and_appl_type` (`application_id`,`code`,`application_type`),
  UNIQUE KEY `index_oauth_accesses_on_user_id_and_appl_id_and_fingerprint` (`user_id`,`application_id`,`fingerprint`),
  UNIQUE KEY `index_oauth_accesses_on_installation_id_and_installation_type` (`installation_id`,`installation_type`),
  KEY `index_oauth_accesses_on_user_id` (`user_id`),
  KEY `index_oauth_accesses_on_authorization_id` (`authorization_id`),
  KEY `index_oauth_accesses_on_accessed_at_and_created_at` (`accessed_at`,`created_at`),
  KEY `index_oauth_accesses_on_application_id_and_created_at` (`application_id`,`created_at`),
  KEY `index_oauth_accesses_on_expires_at_timestamp` (`expires_at_timestamp`),
  KEY `index_oauth_accesses_on_is_application_accessed_at_created_at` (`is_application`,`accessed_at`,`created_at`),
  KEY `index_oauth_accesses_on_expires_at_timestamp_and_application_id` (`expires_at_timestamp`,`application_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/authnd-structure.sql
CREATE TABLE `integration_installations` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `integration_id` bigint unsigned NOT NULL,
  `target_id` bigint unsigned NOT NULL,
  `target_type` varchar(30) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `integration_version_id` bigint unsigned NOT NULL,
  `outdated` tinyint(1) NOT NULL DEFAULT '0',
  `rate_limit` int DEFAULT NULL,
  `temporary_rate_limit` int DEFAULT NULL,
  `temporary_rate_limit_expires_at` datetime DEFAULT NULL,
  `dynamic_rate_limit` int DEFAULT NULL,
  `contact_email_id` bigint unsigned DEFAULT NULL,
  `subscription_item_id` bigint unsigned DEFAULT NULL,
  `integration_install_trigger_id` bigint unsigned DEFAULT NULL,
  `integration_version_number` int NOT NULL,
  `permissions_cache` json DEFAULT NULL,
  `repository_selection_cache` varchar(8) DEFAULT NULL,
  `user_suspended_by_id` bigint unsigned DEFAULT NULL,
  `user_suspended_at` bigint DEFAULT NULL,
  `integrator_suspended` tinyint(1) NOT NULL DEFAULT '0',
  `integrator_suspended_at` bigint DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_installations_on_integration_id_and_target_id` (`integration_id`,`target_id`,`target_type`),
  KEY `index_integration_installations_on_target_id_and_target_type` (`target_id`,`target_type`),
  KEY `index_integration_installations_on_contact_email_id` (`contact_email_id`),
  KEY `index_integration_installations_on_integration_version_id` (`integration_version_id`),
  KEY `index_integration_installations_on_integration_version_number` (`integration_version_number`),
  KEY `index_integration_installations_on_user_suspended_by_id` (`user_suspended_by_id`),
  KEY `index_integration_installations_on_integrator_suspended` (`integrator_suspended`),
  KEY `index_on_integration_id_and_version_number` (`integration_id`,`integration_version_number`),
  KEY `index_integration_id_and_created_at` (`integration_id`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/authnd-structure.sql
CREATE TABLE `integration_keys` (
  `id` int NOT NULL AUTO_INCREMENT,
  `integration_id` int NOT NULL,
  `creator_id` int NOT NULL,
  `public_pem` text NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_integration_keys_on_integration_id` (`integration_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/structure.sql
CREATE TABLE `integrations` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `owner_id` bigint unsigned NOT NULL,
  `owner_type` varchar(32) NOT NULL DEFAULT 'User',
  `bot_id` bigint unsigned NOT NULL,
  `name` varchar(255) NOT NULL,
  `url` text NOT NULL,
  `description` mediumblob,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `public` tinyint(1) NOT NULL DEFAULT '0',
  `slug` varchar(255) NOT NULL DEFAULT '',
  `key` varchar(20) DEFAULT NULL,
  `setup_url` text,
  `bgcolor` varchar(6) NOT NULL DEFAULT 'ffffff',
  `setup_on_update` tinyint(1) NOT NULL DEFAULT '0',
  `deleted_at` datetime DEFAULT NULL,
  `request_oauth_on_install` tinyint(1) NOT NULL DEFAULT '0',
  `marketplace_category_id` bigint unsigned DEFAULT NULL,
  `user_token_expiration` tinyint(1) NOT NULL DEFAULT '0',
  `state` int NOT NULL DEFAULT '0',
  `suspended_at` datetime(6) DEFAULT NULL,
  `user_suspended_by_id` bigint unsigned DEFAULT NULL,
  `pinned_api_version` varchar(15) DEFAULT NULL,
  `device_flow_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `suspended_reason` varchar(255) DEFAULT NULL,
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `proxima_availability` tinyint NOT NULL DEFAULT '0',
  `visibility` tinyint NOT NULL DEFAULT '1',
  `allow_inherited_installations` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_integrations_on_owner_id_and_owner_type_and_slug` (`owner_id`,`owner_type`,`slug`),
  UNIQUE KEY `index_integrations_on_key` (`key`),
  KEY `index_integrations_on_bot_id` (`bot_id`),
  KEY `index_integrations_on_name` (`name`),
  KEY `index_integrations_on_owner_id_and_owner_type_and_deleted_at` (`owner_id`,`owner_type`,`deleted_at`),
  KEY `index_integrations_on_marketplace_category_id` (`marketplace_category_id`),
  KEY `index_integrations_on_user_suspended_by_id` (`user_suspended_by_id`),
  KEY `index_integrations_on_state` (`state`),
  KEY `index_integrations_on_pinned_api_version` (`pinned_api_version`),
  KEY `index_integrations_on_slug` (`slug`),
  KEY `index_user_hidden_and_owner_id_and_owner_type` (`user_hidden`,`owner_id`,`owner_type`),
  KEY `index_integrations_on_proxima_availability` (`proxima_availability`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/structure.sql
CREATE TABLE `integration_versions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `note` text,
  `number` int DEFAULT '0',
  `integration_id` bigint unsigned NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_integration_versions_on_integration_id_and_number` (`integration_id`,`number`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/structure.sql
CREATE TABLE `default_integration_permissions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `resource` varchar(60) NOT NULL,
  `action` int NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `integration_id` bigint unsigned NOT NULL,
  `integration_version_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_integration_permissions_on_version_and_resource` (`integration_version_id`,`resource`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/structure.sql
CREATE TABLE `oauth_applications` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `name` varchar(255) DEFAULT NULL,
  `url` text,
  `callback_url` text,
  `key` varchar(20) DEFAULT NULL,
  `user_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `domain` varchar(100) DEFAULT NULL,
  `rate_limit` int unsigned DEFAULT NULL,
  `description` text,
  `logo_id` bigint unsigned DEFAULT NULL,
  `state` int DEFAULT '0',
  `raw_data` blob,
  `temporary_rate_limit` mediumint DEFAULT NULL,
  `temporary_rate_limit_expires_at` datetime DEFAULT NULL,
  `bgcolor` varchar(6) NOT NULL DEFAULT 'ffffff',
  `pinned_api_version` varchar(15) DEFAULT NULL,
  `device_flow_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `user_hidden` tinyint(1) NOT NULL DEFAULT '0',
  `proxima_availability` tinyint NOT NULL DEFAULT '0',
  `token_expiration` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_oauth_applications_on_key` (`key`),
  KEY `index_oauth_applications_on_user_id_and_name` (`user_id`,`name`),
  KEY `index_oauth_applications_on_pinned_api_version` (`pinned_api_version`),
  KEY `index_oauth_applications_on_name` (`name`),
  KEY `index_user_hidden_and_user_id` (`user_hidden`,`user_id`),
  KEY `index_oauth_applications_on_proxima_availability` (`proxima_availability`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/lodge-structure.sql
CREATE TABLE `authentication_tokens` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `authenticatable_id` bigint NOT NULL,
  `authenticatable_type` enum('IntegrationInstallation','ScopedIntegrationInstallation','SiteScopedIntegrationInstallation') COLLATE utf8mb3_general_ci NOT NULL,
  `hashed_value` varbinary(44) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `token_last_eight` char(8) DEFAULT NULL,
  `expires_at_timestamp` bigint DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_authentication_tokens_on_hashed_value` (`hashed_value`),
  KEY `index_authentication_tokens_on_authenticatable_id_and_type` (`authenticatable_id`,`authenticatable_type`),
  KEY `index_authentication_tokens_on_expires_at_timestamp` (`expires_at_timestamp`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

-- legacy db/collab-structure.sql
CREATE TABLE `scoped_integration_installations` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `integration_installation_id` bigint NOT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  `expires_at` bigint DEFAULT NULL,
  `authorization_details` json DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_scoped_installations_on_integration_installation_id` (`integration_installation_id`),
  KEY `index_scoped_integration_installations_on_created_at` (`created_at`),
  KEY `index_scoped_integration_installations_on_expires_at` (`expires_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

-- NEW (no legacy DDL; see header). Hash of a fine-grained personal access
-- token, one per `user_programmatic_accesses` row (schemas/permissions).
-- Column types follow `oauth_accesses` (hashed_token varbinary(44),
-- token_last_eight, expires_at_timestamp bigint).
CREATE TABLE `programmatic_access_tokens` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_programmatic_access_id` bigint unsigned NOT NULL,
  `hashed_token` varbinary(44) NOT NULL,
  `token_last_eight` varchar(8) DEFAULT NULL,
  `expires_at_timestamp` bigint DEFAULT NULL,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_programmatic_access_tokens_on_hashed_token` (`hashed_token`),
  UNIQUE KEY `index_programmatic_access_tokens_on_access_id` (`user_programmatic_access_id`),
  KEY `index_programmatic_access_tokens_on_expires_at_timestamp` (`expires_at_timestamp`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
