-- An aggregate's outbox rows reach the bus in the stream's order.
--
-- A row of a stream (source_aggregate_type, source_aggregate_id and
-- destination, no destination being one value) is claimed only once every
-- earlier row of that stream, by source sequence
-- and then publication ordinal, has left the outbox (published), unless the
-- same claim takes the earlier row first. A row released for a retry, held
-- by a worker, or failed for good therefore holds the rows behind it: a
-- failed row holds its stream until it is requeued.
--
-- `source_ordinal` is the event's publication ordinal within its aggregate
-- sequence (0 for a message of no stream, and for rows written before this
-- migration). The index serves the claim's earlier-row check.
ALTER TABLE outbox_messages ADD COLUMN source_ordinal INTEGER NOT NULL DEFAULT 0;

CREATE INDEX outbox_messages_stream_idx
  ON outbox_messages (source_aggregate_type, source_aggregate_id, (COALESCE(destination, '')),
                      source_sequence, source_ordinal)
  WHERE source_aggregate_type IS NOT NULL;
