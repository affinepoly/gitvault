-- Web sign-in state (roadmap item 3), owned by the rewrite.
-- Times are Unix seconds. Secrets are never stored in the clear: session
-- keys, pending handles, reset tokens and recovery codes are SHA-256
-- hashes (base64, 44 characters); passwords are Argon2id (or legacy
-- bcrypt) strings; TOTP seeds go through the SecretCodec port before they
-- reach `two_factor_credentials.otp_secret`.
-- Column names follow legacy `user_sessions` (/work/decoded/db) where the
-- concept is the same.

CREATE TABLE `user_password_hashes` (
  `user_id` bigint unsigned NOT NULL,
  `password_hash` varbinary(255) NOT NULL,
  `updated_at` bigint unsigned NOT NULL,
  PRIMARY KEY (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `user_sessions` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `hashed_key` varbinary(44) NOT NULL,
  `created_at` bigint unsigned NOT NULL,
  `accessed_at` bigint unsigned NOT NULL,
  `expires_at` bigint unsigned NOT NULL,
  `sudo_until` bigint unsigned DEFAULT NULL,
  `revoked_at` bigint unsigned DEFAULT NULL,
  `two_factor_verified` tinyint(1) NOT NULL DEFAULT '0',
  `ip` varbinary(64) NOT NULL,
  `last_ip` varbinary(64) NOT NULL,
  `user_agent` varbinary(1024) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_user_sessions_on_hashed_key` (`hashed_key`),
  KEY `index_user_sessions_on_user_id_and_revoked_at` (`user_id`,`revoked_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `pending_sign_ins` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `hashed_handle` varbinary(44) NOT NULL,
  `created_at` bigint unsigned NOT NULL,
  `expires_at` bigint unsigned NOT NULL,
  `failures` int unsigned NOT NULL DEFAULT '0',
  `return_to` varbinary(2048) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_pending_sign_ins_on_hashed_handle` (`hashed_handle`),
  KEY `index_pending_sign_ins_on_user_id` (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `password_reset_tokens` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `hashed_token` varbinary(44) NOT NULL,
  `created_at` bigint unsigned NOT NULL,
  `expires_at` bigint unsigned NOT NULL,
  `two_factor_at` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_password_reset_tokens_on_hashed_token` (`hashed_token`),
  KEY `index_password_reset_tokens_on_user_id` (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `two_factor_credentials` (
  `user_id` bigint unsigned NOT NULL,
  `otp_secret` varbinary(1024) NOT NULL,
  `enabled_at` bigint unsigned DEFAULT NULL,
  `last_step` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `two_factor_recovery_codes` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `hashed_code` varbinary(44) NOT NULL,
  `used_at` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_two_factor_recovery_codes_on_user_id_and_hashed_code` (`user_id`,`hashed_code`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `passkeys` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `nickname` varbinary(255) NOT NULL,
  `credential_id` varbinary(1024) NOT NULL,
  `created_at` bigint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_passkeys_on_user_id` (`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;

CREATE TABLE `sign_in_counters` (
  `counter_key` varbinary(128) NOT NULL,
  `count` int unsigned NOT NULL,
  `window_start` bigint unsigned NOT NULL,
  `banned_until` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`counter_key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
