-- NEW (no legacy equivalent). State of the background worker
-- (`gitvault-jobs`, fundamentals 01 decision 6, 05 and 08).
--
-- Times the workers compare are Unix milliseconds (`*_ms`) from the worker's
-- clock, so leases and backoff do not depend on the session time zone.
-- `updated_at` columns are for operators only.

-- Partition leases. One row per partition (`repo:<id>`, `event:<id>`); a
-- lease is free when `expires_at_ms <= now` or `owner` is the caller.
-- Workers lock rows with `SELECT ... FOR UPDATE SKIP LOCKED`, so a row
-- another worker is taking is skipped, not waited for. Released leases keep
-- their row (owner '', expiry 0); `MysqlJobState::prune` deletes old ones.
CREATE TABLE `job_leases` (
  `partition_key` varchar(64) NOT NULL,
  `owner` varchar(128) NOT NULL,
  `expires_at_ms` bigint unsigned NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`partition_key`),
  KEY `index_job_leases_on_expires_at_ms` (`expires_at_ms`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

-- Failed attempts per outbox event (`outbox.id`). Only the holder of the
-- event's partition lease writes a row; it is deleted once the event is
-- published or dead-lettered.
CREATE TABLE `job_attempts` (
  `event_id` bigint unsigned NOT NULL,
  `partition_key` varchar(64) NOT NULL,
  `attempts` int unsigned NOT NULL,
  `next_attempt_at_ms` bigint unsigned NOT NULL,
  `last_error` text NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`event_id`),
  KEY `index_job_attempts_on_partition_key` (`partition_key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

-- Ref writes whose git compare-and-swap succeeded but whose database commit
-- failed (fundamental 01, decision 6). Written by `UpdateRefService` through
-- `ReconcileQueue::enqueue`, worked off by the reconciler. Rows are kept
-- after they finish (`status` 1 done, 2 dead) for audit; `status` 0 is
-- pending. `ref_name` and the oids mirror `ref_history`.
CREATE TABLE `reconcile_queue` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `ref_name` varbinary(1024) NOT NULL,
  `expected_old_oid` varchar(64) NOT NULL,
  `new_oid` varchar(64) NOT NULL,
  `enqueued_at_ms` bigint unsigned NOT NULL,
  `status` tinyint unsigned NOT NULL DEFAULT 0,
  `attempts` int unsigned NOT NULL DEFAULT 0,
  `next_attempt_at_ms` bigint unsigned NOT NULL,
  `lease_owner` varchar(128) DEFAULT NULL,
  `lease_expires_at_ms` bigint unsigned DEFAULT NULL,
  `outcome` varchar(64) DEFAULT NULL,
  `last_error` text,
  `created_at` datetime(6) NOT NULL,
  `updated_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `index_reconcile_queue_on_status_and_next_attempt_at_ms` (`status`, `next_attempt_at_ms`, `id`),
  KEY `index_reconcile_queue_on_repository_id` (`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
