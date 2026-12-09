-- A service's health check lists the stopped partitions of each projector on
-- every poll (`stopped_projection_failures`). The primary key would scan every
-- partition of the topology; this index holds only stopped ones, normally
-- none, so the check costs the same however many partitions there are.
CREATE INDEX IF NOT EXISTS projection_partitions_stopped_idx
  ON projection_partitions (topology_hash, stopped_failure_id)
  WHERE stopped_failure_id IS NOT NULL;
