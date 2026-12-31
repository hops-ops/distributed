-- The feed of read-model changes, which live reads follow.
--
-- A transaction that writes read-model rows names them in one entry here, so
-- the entry commits or rolls back with the rows. Any other writer announces
-- its tables the same way, in the transaction that writes them:
--
--   INSERT INTO distributed_read_model_changes (change) VALUES ('{"tables":["todos"]}');
--
-- `change` is a `ReadModelChange` as JSON. One that names no table, or does
-- not parse, means that anything may have changed. It repeats values of the
-- rows.
--
-- SQLite has one writer at a time, so positions are in commit order. None is
-- ever used again, even if someone empties the table.
CREATE TABLE distributed_read_model_changes (
  position INTEGER PRIMARY KEY AUTOINCREMENT,
  change TEXT NOT NULL
);

-- A follower that finds the last entry it read knows that none it has yet to
-- read was deleted. The first follower needs one too.
INSERT INTO distributed_read_model_changes (change) VALUES ('{}');
