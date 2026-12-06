-- Fundamental 01 (single transaction) and 08 (outbox).
-- repository_id is the sharding key on every table (fundamental 02).
-- Types follow fundamental 03: bigint unsigned keys, utf8mb4 text.

CREATE TABLE ref_history (
  id            BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  repository_id BIGINT UNSIGNED NOT NULL,
  ref_name      VARBINARY(1024) NOT NULL,
  before_oid    VARCHAR(64)     NOT NULL,
  after_oid     VARCHAR(64)     NOT NULL,
  pushed_at     DATETIME(6)     NOT NULL,
  PRIMARY KEY (id),
  KEY index_ref_history_on_repository_id_and_ref_name (repository_id, ref_name(255), pushed_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

CREATE TABLE outbox (
  id            BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  repository_id BIGINT UNSIGNED NOT NULL,
  kind          VARCHAR(64)     NOT NULL,
  ref_name      VARBINARY(1024) NOT NULL,
  new_oid       VARCHAR(64)     NOT NULL,
  created_at    DATETIME(6)     NOT NULL,
  published_at  DATETIME(6)     NULL,
  PRIMARY KEY (id),
  KEY index_outbox_on_published_at_and_id (published_at, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
