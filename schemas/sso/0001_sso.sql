-- Organization and enterprise SSO sign-in state (roadmap item 3), owned by
-- the rewrite. Times are Unix seconds. Browser-held values are never
-- stored: `state_hash`, `browser_hash`, `nonce_hash`, the replay keys and
-- recovery codes are SHA-256 hashes (base64, 44 characters). OIDC client
-- secrets are sealed by the SecretCodec port (AES-256-GCM, bound to the
-- column and the enterprise id) before they reach `client_secret`.
-- `target_type` is 0 for an organization, 1 for an enterprise.

CREATE TABLE `sso_pending_requests` (
  `state_hash` varbinary(44) NOT NULL,
  `protocol` tinyint unsigned NOT NULL,
  `browser_hash` varbinary(44) NOT NULL,
  `request_id` varbinary(64) DEFAULT NULL,
  `nonce_hash` varbinary(44) DEFAULT NULL,
  `code_verifier` varbinary(128) DEFAULT NULL,
  `target_type` tinyint unsigned NOT NULL,
  `target_id` bigint unsigned NOT NULL,
  `return_to` varbinary(2048) DEFAULT NULL,
  `expires_at` bigint NOT NULL,
  PRIMARY KEY (`state_hash`),
  KEY `index_sso_pending_requests_on_expires_at` (`expires_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `sso_assertion_replays` (
  `assertion_key` varbinary(44) NOT NULL,
  `expires_at` bigint NOT NULL,
  PRIMARY KEY (`assertion_key`),
  KEY `index_sso_assertion_replays_on_expires_at` (`expires_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `sso_recovery_codes` (
  `target_type` tinyint unsigned NOT NULL,
  `target_id` bigint unsigned NOT NULL,
  `code_hash` varbinary(44) NOT NULL,
  PRIMARY KEY (`target_type`,`target_id`,`code_hash`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `business_oidc_providers` (
  `business_id` bigint unsigned NOT NULL,
  `issuer` varbinary(255) NOT NULL,
  `client_id` varbinary(255) NOT NULL,
  `client_secret` varbinary(1024) DEFAULT NULL,
  `subject_claim` varbinary(64) NOT NULL,
  `created_at` bigint NOT NULL,
  `updated_at` bigint NOT NULL,
  PRIMARY KEY (`business_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
