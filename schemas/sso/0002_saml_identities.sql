-- Legacy SAML SSO state for schema domain `sso` (roadmap item 1), read
-- and written by gitvault-store-mysql's `MysqlSsoStore`.
-- Generated from legacy db/authnd-structure.sql (organization_saml_providers,
-- business_saml_providers, external_identity_sessions,
-- organization_credential_authorizations; keyspace authentication) and
-- db/structure.sql (external_identities, external_identity_attributes,
-- external_groups, external_identity_group_memberships; keyspace usersd).
-- Column types, indexes, unique keys, charsets and collations are kept verbatim
-- from the dumps; only DROP TABLE statements and AUTO_INCREMENT counters were removed.
-- Online: n/a (creates empty tables).

CREATE TABLE `organization_saml_providers` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `organization_id` bigint unsigned NOT NULL,
  `sso_url` varchar(255) NOT NULL,
  `issuer` varchar(255) DEFAULT NULL,
  `idp_certificate` text NOT NULL,
  `disable_admin_demote` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `enforced` tinyint(1) NOT NULL DEFAULT '0',
  `digest_method` bigint unsigned NOT NULL DEFAULT '0',
  `signature_method` bigint unsigned NOT NULL DEFAULT '0',
  `secret` varchar(255) NOT NULL,
  `recovery_secret` varchar(255) NOT NULL,
  `recovery_used_bitfield` bigint NOT NULL DEFAULT '0',
  `recovery_codes_viewed` tinyint(1) NOT NULL DEFAULT '0',
  `encrypted_assertions` tinyint(1) NOT NULL DEFAULT '0',
  `encryption_method` bigint unsigned NOT NULL DEFAULT '0',
  `key_transport_method` bigint unsigned NOT NULL DEFAULT '0',
  `encrypted_key` varbinary(2048) NOT NULL DEFAULT '',
  `session_length_in_minutes` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_organization_saml_providers_on_organization_id` (`organization_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `business_saml_providers` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `business_id` bigint unsigned NOT NULL,
  `sso_url` varchar(255) NOT NULL,
  `issuer` varchar(255) DEFAULT NULL,
  `idp_certificate` text NOT NULL,
  `disable_admin_demote` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `digest_method` bigint unsigned NOT NULL DEFAULT '0',
  `signature_method` bigint unsigned NOT NULL DEFAULT '0',
  `secret` varchar(255) NOT NULL,
  `recovery_secret` varchar(255) NOT NULL,
  `recovery_used_bitfield` bigint NOT NULL DEFAULT '0',
  `recovery_codes_viewed` tinyint(1) NOT NULL DEFAULT '0',
  `provisioning_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `scim_deprovisioning_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `saml_deprovisioning_enabled` tinyint(1) NOT NULL DEFAULT '0',
  `scim_provisioning_state` tinyint NOT NULL DEFAULT '0',
  `encrypted_assertions` tinyint(1) NOT NULL DEFAULT '0',
  `encryption_method` bigint unsigned NOT NULL DEFAULT '0',
  `key_transport_method` bigint unsigned NOT NULL DEFAULT '0',
  `encrypted_key` varbinary(4096) NOT NULL DEFAULT '',
  PRIMARY KEY (`id`),
  KEY `index_business_saml_providers_on_business_id` (`business_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `external_identity_sessions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_session_id` bigint unsigned NOT NULL,
  `external_identity_id` bigint unsigned NOT NULL,
  `expires_at` datetime NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_external_sessions_on_expires_at` (`expires_at`),
  KEY `index_external_sessions_on_user_session_id_and_expires_at` (`user_session_id`,`expires_at`),
  KEY `index_external_identity_sessions_on_external_identity_id` (`external_identity_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `organization_credential_authorizations` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `organization_id` bigint unsigned NOT NULL,
  `credential_id` bigint unsigned NOT NULL,
  `credential_type` varchar(30) NOT NULL,
  `integration_id` bigint unsigned DEFAULT NULL,
  `actor_id` bigint unsigned NOT NULL,
  `actor_type` varchar(30) NOT NULL,
  `jti` varbinary(16) DEFAULT NULL,
  `expires_at_timestamp` bigint DEFAULT NULL,
  `token_last_eight` varchar(8) DEFAULT NULL,
  `hashed_token` varchar(44) DEFAULT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `revoked_at` datetime DEFAULT NULL,
  `revoked_by_id` bigint unsigned DEFAULT NULL,
  `enterprise_delegation_id` bigint unsigned DEFAULT NULL,
  `fingerprint_sha256` varbinary(96) DEFAULT NULL,
  `is_application` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_org_cred_auth_on_org_id_and_fingerprint_sha256` (`organization_id`,`fingerprint_sha256`),
  KEY `index_org_cred_authorizations_on_org_and_cred_and_revoked_by` (`organization_id`,`credential_id`,`credential_type`,`revoked_by_id`),
  KEY `index_org_credential_authorizations_on_org_id_and_actor_id` (`organization_id`,`actor_id`),
  KEY `index_on_credential_id_and_credential_type_and_revoked_by_id` (`credential_id`,`credential_type`,`revoked_by_id`),
  KEY `index_org_cred_auth_on_fingerprint_sha_256_and_cred_type` (`fingerprint_sha256`,`credential_type`),
  KEY `index_org_cred_auth_on_actor_id_and_actor_type` (`actor_id`,`actor_type`),
  KEY `index_on_organization_id_revoked_by_id_is_application_cred_type` (`organization_id`,`revoked_by_id`,`is_application`,`credential_type`),
  KEY `idx_on_jti_credential_type_revoked_by_id_dc475c35f8` (`jti`,`credential_type`,`revoked_by_id`),
  KEY `idx_on_expires_at_timestamp_integration_id_7c2a080d3a` (`expires_at_timestamp`,`integration_id`),
  KEY `idx_on_enterprise_delegation_id_revoked_by_id_ac83f1ef11` (`enterprise_delegation_id`,`revoked_by_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `external_identities` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned DEFAULT NULL,
  `provider_id` bigint unsigned NOT NULL,
  `provider_type` varchar(40) NOT NULL,
  `guid` varchar(36) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `disabled_at` datetime DEFAULT NULL,
  `deleted_at` datetime DEFAULT NULL,
  `external_id` varchar(128) DEFAULT NULL,
  `external_id_attr` varchar(128) DEFAULT NULL,
  `user_name` varchar(255) DEFAULT NULL,
  `user_name_attr` varchar(128) DEFAULT NULL,
  `name_id` varchar(255) DEFAULT NULL,
  `restricted_user` tinyint(1) NOT NULL DEFAULT '0',
  `saml_external_id` varchar(128) DEFAULT NULL,
  `active` tinyint(1) GENERATED ALWAYS AS (if(((`disabled_at` is null) and (`deleted_at` is null)),1,0)) STORED,
  `business_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_external_identities_on_guid` (`guid`),
  UNIQUE KEY `index_on_provider_and_user` (`provider_id`,`provider_type`,`user_id`),
  UNIQUE KEY `index_on_external_id_and_provider_id_and_provider_type` (`external_id`,`provider_id`,`provider_type`),
  KEY `index_external_identities_on_user_id` (`user_id`),
  KEY `index_on_user_name_and_provider_id_and_provider_type` (`user_name`,`provider_id`,`provider_type`),
  KEY `index_on_name_id_and_provider_id_and_provider_type` (`name_id`,`provider_id`,`provider_type`),
  KEY `idx_on_saml_external_id_provider_id_provider_type_e7d13d152d` (`saml_external_id`,`provider_id`,`provider_type`),
  KEY `index_on_provider_id_and_provider_type_and_active` (`provider_id`,`provider_type`,`active`),
  KEY `idx_external_identities_by_provider_and_deleted` (`provider_id`,`provider_type`,`deleted_at`),
  KEY `idx_external_identities_by_provider_and_disabled` (`provider_id`,`provider_type`,`disabled_at`),
  KEY `index_external_identities_on_business_id` (`business_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `external_identity_attributes` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `external_identity_id` bigint unsigned NOT NULL,
  `scheme` varchar(4) NOT NULL,
  `name` varchar(255) NOT NULL,
  `value` varchar(255) NOT NULL,
  `metadata_json` text,
  `raw_value` blob,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_attributes_on_external_identity_name_and_value` (`external_identity_id`,`scheme`,`name`,`value`),
  KEY `external_identity_attributes_id_name_value_index` (`external_identity_id`,`name`,`value`),
  KEY `index_on_value_and_name_and_scheme_and_external_identity_id` (`value`,`name`,`scheme`,`external_identity_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `external_groups` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `provider_id` bigint unsigned NOT NULL,
  `provider_type` varchar(40) NOT NULL,
  `external_id` varchar(128) NOT NULL,
  `external_id_attr` varchar(128) DEFAULT NULL,
  `display_name` varchar(128) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `deleted_at` datetime DEFAULT NULL,
  `guid` varchar(36) NOT NULL,
  `business_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `["index_external_groups_on_provider_and_external_identity"]` (`external_id`,`provider_id`,`provider_type`),
  UNIQUE KEY `index_external_groups_on_guid` (`guid`),
  KEY `["index_external_groups_on_provider_and_display_name"]` (`display_name`,`provider_id`,`provider_type`),
  KEY `index_external_groups_provider_id_type_deleted_at_display_name` (`provider_id`,`provider_type`,`deleted_at`,`display_name`),
  KEY `index_external_groups_on_business_id` (`business_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `external_identity_group_memberships` (
  `id` int NOT NULL AUTO_INCREMENT,
  `external_group_id` int NOT NULL,
  `external_identity_id` int NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `["index_EI_group_memberships_on_group_and_identity"]` (`external_group_id`,`external_identity_id`),
  KEY `index_on_external_identity_id` (`external_identity_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
