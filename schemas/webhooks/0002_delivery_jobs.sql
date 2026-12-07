-- NEW (no legacy equivalent; Hookshot queued deliveries itself). The
-- webhook delivery queue (`gitvault_webhooks::queue`, roadmap item 4).
--
-- One row per queued delivery: the hook id and the envelope (event, guid,
-- payload), never the hook's URL or secret, which the worker reads from the
-- hook when it sends. Workers claim due rows with `SELECT ... FOR UPDATE
-- SKIP LOCKED` and lease them until `lease_expires_at_ms`; a row whose
-- lease expired is claimed again (at-least-once). `finished_at_ms` is set
-- when the delivery succeeded or was given up; finished rows are kept so a
-- first delivery of the same (hook, guid) is not queued twice
-- (`dedupe_key`, NULL for redeliveries) and may be pruned later. Times are
-- Unix milliseconds from the worker's clock.
CREATE TABLE `hook_delivery_jobs` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `hook_id` bigint unsigned NOT NULL,
  `guid` varchar(64) NOT NULL,
  `event` varchar(64) NOT NULL,
  `action` varchar(64) DEFAULT NULL,
  `payload` json NOT NULL,
  `redelivery` tinyint(1) NOT NULL DEFAULT '0',
  `dedupe_key` varchar(96) DEFAULT NULL,
  `failures` int unsigned NOT NULL DEFAULT '0',
  `due_at_ms` bigint unsigned NOT NULL,
  `lease_owner` varchar(128) NOT NULL DEFAULT '',
  `lease_expires_at_ms` bigint unsigned NOT NULL DEFAULT '0',
  `finished_at_ms` bigint unsigned NOT NULL DEFAULT '0',
  `created_at` datetime(6) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_hook_delivery_jobs_on_dedupe_key` (`dedupe_key`),
  KEY `index_hook_delivery_jobs_on_finished_and_due` (`finished_at_ms`,`due_at_ms`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
