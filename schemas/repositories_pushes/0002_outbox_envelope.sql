-- Fundamental 08: the outbox carries a versioned, typed envelope.
-- `payload` is the JSON form of `gitvault_core::outbox::OutboxEnvelope`
-- (`{"v":1,"repo":..,"occurred_at_ms":..,"actor":..,"type":..,"data":{..}}`).
-- `kind` mirrors the envelope `type`; `schema_version` mirrors `v`, so the
-- relay can filter or alert without parsing JSON. `ref_name` and `new_oid`
-- are kept, nullable, for ref events only (operator queries); the payload is
-- the source of truth.
--
-- Rollout: drain the outbox (every row published) before applying. Rows
-- written before 0002 have no `before` oid and cannot be turned into an
-- envelope; the relay dead-letters any unpublished row whose payload is NULL.

ALTER TABLE outbox
  MODIFY COLUMN ref_name VARBINARY(1024)   NULL,
  MODIFY COLUMN new_oid  VARCHAR(64)       NULL,
  ADD COLUMN schema_version SMALLINT UNSIGNED NOT NULL DEFAULT 1 AFTER kind,
  ADD COLUMN actor_id       BIGINT UNSIGNED   NULL AFTER schema_version,
  ADD COLUMN occurred_at    DATETIME(6)       NULL AFTER actor_id,
  ADD COLUMN payload        JSON              NULL AFTER occurred_at,
  ADD KEY index_outbox_on_repository_id_and_id (repository_id, id);
