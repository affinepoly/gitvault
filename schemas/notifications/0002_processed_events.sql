-- Rewrite-owned table (no legacy equivalent): the notify outbox consumer's
-- processed-event log (fundamental 08, decision 4). One row per outbox event
-- id, written in the same transaction as the consumer's effects in this
-- keyspace (thread subscriptions), and as its inbox writes when
-- notification_entries lives in the same database.
-- Types follow fundamental 03: bigint unsigned keys, utf8mb4.
-- Online: n/a (creates an empty table).

CREATE TABLE `notification_processed_events` (
  `event_id` bigint unsigned NOT NULL,
  `processed_at` datetime(6) NOT NULL,
  PRIMARY KEY (`event_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
