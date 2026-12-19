-- Projectors take order from the event, not the bus.
--
-- An input is identified by (topology, partition, message id) and ordered by
-- its stream version: an aggregate's sequence and publication ordinal, or an
-- external producer's position for one entity. Broker cursors, delivery
-- aliases, source capabilities and source epochs are gone.
--
-- Upgrading drops the old input evidence: receipts, cursors and every
-- terminal-failure record. Records, observations, ownership and the change
-- log are kept.
--
-- - Receipts start empty, so an input applied before the upgrade and
--   delivered again after it applies again: a snapshot program's rows are
--   fenced by their stored versions and ignore it, a stream-ordered program
--   applies it a second time. Rebuild stream-ordered read models that cannot
--   tolerate that.
-- - Stopped partitions are released, and a repair waiting for its retried
--   input is cancelled, since their failure rows are dropped. The input that
--   stopped one is delivered again and fails again if its cause remains.
-- - Repair lineage names failures, so it goes with them: every partition is
--   back at generation 1, and no generation names a dropped failure.
-- - A command waiting on read-your-writes for an input whose failure was
--   recorded before the upgrade no longer sees that input as failed: it waits
--   until the input applies, or until its own timeout.

DROP TABLE IF EXISTS projection_input_delivery_aliases;
DROP TABLE IF EXISTS projection_input_identities;
DROP TABLE IF EXISTS projection_input_cursors;
DROP TABLE IF EXISTS projection_source_capabilities;
DROP TABLE IF EXISTS projection_input_receipts;
DROP TABLE IF EXISTS projection_failures;

-- A stopped partition names its failure in `stop_failure_id`, and the failure
-- row holds the input. The table is rebuilt without the old `stopped_*`
-- columns and their checks. Other tables reference it by name, and renaming
-- it would rewrite those references, so its rows are copied aside, the table
-- is dropped and created again under its name, and the rows come back.
-- `defer_foreign_keys` lets the references dangle inside this transaction
-- only; the commit checks that every one resolves again.
DELETE FROM projection_generations WHERE generation > 1;
DROP INDEX IF EXISTS projection_partitions_stopped_idx;
PRAGMA defer_foreign_keys = ON;
CREATE TEMP TABLE projection_partitions_v19 AS
  SELECT topology_bytes, topology_hash, partition_bytes, partition_hash,
    change_epoch, change_head, compacted_through
  FROM projection_partitions;
DROP TABLE projection_partitions;
CREATE TABLE projection_partitions (
  topology_bytes BLOB NOT NULL,
  topology_hash BLOB NOT NULL,
  partition_bytes BLOB NOT NULL,
  partition_hash BLOB NOT NULL,
  active_generation INTEGER NOT NULL DEFAULT 1,
  change_epoch TEXT NOT NULL,
  change_head INTEGER NOT NULL DEFAULT 0,
  compacted_through INTEGER NOT NULL DEFAULT 0,
  pending_retry_failure_id TEXT,
  stop_failure_id TEXT,
  PRIMARY KEY (topology_hash, partition_hash),
  CHECK (typeof(topology_bytes) = 'blob'
    AND length(topology_bytes) BETWEEN 1 AND 4096),
  CHECK (typeof(topology_hash) = 'blob' AND length(topology_hash) = 32),
  CHECK (typeof(partition_bytes) = 'blob'
    AND length(partition_bytes) BETWEEN 1 AND 4096),
  CHECK (typeof(partition_hash) = 'blob' AND length(partition_hash) = 32),
  CHECK (active_generation > 0),
  CHECK (typeof(change_epoch) = 'text'
    AND length(change_epoch) BETWEEN 1 AND 128),
  CHECK (change_head >= 0),
  CHECK (compacted_through >= 0 AND compacted_through <= change_head),
  CHECK (pending_retry_failure_id IS NULL
    OR length(pending_retry_failure_id) BETWEEN 1 AND 255),
  CHECK (stop_failure_id IS NULL
    OR (length(stop_failure_id) BETWEEN 1 AND 255
      AND pending_retry_failure_id IS NULL))
);
INSERT INTO projection_partitions (topology_bytes, topology_hash,
  partition_bytes, partition_hash, active_generation, change_epoch,
  change_head, compacted_through)
SELECT topology_bytes, topology_hash, partition_bytes, partition_hash, 1,
  change_epoch, change_head, compacted_through
FROM temp.projection_partitions_v19;
DROP TABLE temp.projection_partitions_v19;

CREATE INDEX projection_partitions_stopped_idx
  ON projection_partitions (topology_hash, stop_failure_id)
  WHERE stop_failure_id IS NOT NULL;

-- One receipt per applied message id in a partition, whatever generation
-- applied it. A repeated delivery of the same input is a duplicate, and the same
-- id with another fingerprint or causation is message-id reuse. The change
-- cursor survives change-log compaction, so it has no foreign key.
CREATE TABLE projection_input_receipts (
  topology_hash BLOB NOT NULL,
  partition_hash BLOB NOT NULL,
  message_id TEXT NOT NULL,
  input_hash BLOB NOT NULL,
  causation_id TEXT NOT NULL,
  change_epoch TEXT NOT NULL,
  change_position INTEGER NOT NULL,
  PRIMARY KEY (topology_hash, partition_hash, message_id),
  FOREIGN KEY (topology_hash, partition_hash)
    REFERENCES projection_partitions (topology_hash, partition_hash),
  CHECK (typeof(topology_hash) = 'blob' AND length(topology_hash) = 32),
  CHECK (typeof(partition_hash) = 'blob' AND length(partition_hash) = 32),
  CHECK (length(message_id) BETWEEN 1 AND 255),
  CHECK (typeof(input_hash) = 'blob' AND length(input_hash) = 32),
  CHECK (length(causation_id) BETWEEN 1 AND 128),
  CHECK (typeof(change_epoch) = 'text'
    AND length(change_epoch) BETWEEN 1 AND 128),
  CHECK (change_position > 0)
);

-- The newest position a partition applied from each stream it has seen.
CREATE TABLE projection_stream_heads (
  topology_hash BLOB NOT NULL,
  partition_hash BLOB NOT NULL,
  stream_hash BLOB NOT NULL,
  stream_bytes BLOB NOT NULL,
  sequence INTEGER NOT NULL,
  publication_ordinal INTEGER NOT NULL,
  PRIMARY KEY (topology_hash, partition_hash, stream_hash),
  FOREIGN KEY (topology_hash, partition_hash)
    REFERENCES projection_partitions (topology_hash, partition_hash),
  CHECK (typeof(topology_hash) = 'blob' AND length(topology_hash) = 32),
  CHECK (typeof(partition_hash) = 'blob' AND length(partition_hash) = 32),
  CHECK (typeof(stream_hash) = 'blob' AND length(stream_hash) = 32),
  CHECK (typeof(stream_bytes) = 'blob'
    AND length(stream_bytes) BETWEEN 1 AND 4096),
  CHECK (sequence >= 0),
  CHECK (publication_ordinal >= 0)
);

-- An input's terminal failure in one generation. Repair creates a later
-- generation and never rewrites this row. `stream_version` is the input's
-- version as JSON, absent for an input that never decoded.
CREATE TABLE projection_failures (
  topology_hash BLOB NOT NULL,
  partition_hash BLOB NOT NULL,
  failure_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  input_hash BLOB NOT NULL,
  causation_id TEXT NOT NULL,
  generation INTEGER NOT NULL,
  stream_version TEXT,
  failure_code TEXT NOT NULL,
  failure_bytes BLOB NOT NULL,
  failure_hash BLOB NOT NULL,
  change_epoch TEXT NOT NULL,
  change_position INTEGER NOT NULL,
  PRIMARY KEY (failure_id),
  UNIQUE (topology_hash, partition_hash, generation, message_id),
  FOREIGN KEY (topology_hash, partition_hash)
    REFERENCES projection_partitions (topology_hash, partition_hash),
  FOREIGN KEY (topology_hash, partition_hash, generation)
    REFERENCES projection_generations (
      topology_hash,
      partition_hash,
      generation
    ),
  CHECK (typeof(topology_hash) = 'blob' AND length(topology_hash) = 32),
  CHECK (typeof(partition_hash) = 'blob' AND length(partition_hash) = 32),
  CHECK (length(failure_id) BETWEEN 1 AND 255),
  CHECK (length(message_id) BETWEEN 1 AND 255),
  CHECK (typeof(input_hash) = 'blob' AND length(input_hash) = 32),
  CHECK (length(causation_id) BETWEEN 1 AND 128),
  CHECK (generation > 0),
  CHECK (stream_version IS NULL
    OR length(stream_version) BETWEEN 1 AND 16384),
  CHECK (length(failure_code) BETWEEN 1 AND 255),
  CHECK (typeof(failure_bytes) = 'blob'
    AND length(failure_bytes) BETWEEN 1 AND 1048576),
  CHECK (typeof(failure_hash) = 'blob' AND length(failure_hash) = 32),
  CHECK (typeof(change_epoch) = 'text'
    AND length(change_epoch) BETWEEN 1 AND 128),
  CHECK (change_position > 0)
);

CREATE INDEX projection_failures_topology_causation_idx
  ON projection_failures (topology_hash, causation_id);
