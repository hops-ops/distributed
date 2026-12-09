-- Dead letters a service's consumers gave up on, recorded by the framework's
-- `distributed.dead_letter` handler. One row per death: a dead letter
-- delivered twice is one row (its id is the key), a message that dies twice
-- is two (the id carries the time it failed). An operator lists, redrives or
-- discards rows; a row is kept after either, as the record of what was done.
-- `reason` is the failure's own text and may carry payload or tenant data:
-- it is shown to an operator, never logged or used as a metric label.
CREATE TABLE IF NOT EXISTS dead_letters (
  dead_letter_id TEXT NOT NULL PRIMARY KEY,
  consumer TEXT NOT NULL,
  subscriber TEXT,
  message_id TEXT,
  message_name TEXT NOT NULL,
  message_kind TEXT NOT NULL,
  content_type TEXT NOT NULL,
  metadata TEXT NOT NULL,
  payload bytea NOT NULL,
  reason TEXT NOT NULL,
  error_kind TEXT NOT NULL,
  attempts bigint NOT NULL,
  failed_at bigint NOT NULL,
  recorded_at bigint NOT NULL,
  status TEXT NOT NULL,
  redrives bigint NOT NULL DEFAULT 0,
  redriven_at bigint,
  discarded_at bigint,
  CHECK (dead_letter_id <> ''),
  CHECK (message_kind IN ('command', 'event')),
  CHECK (error_kind IN ('retryable', 'permanent')),
  CHECK (status IN ('dead', 'redriven', 'discarded')),
  CHECK (attempts >= 0),
  CHECK (redrives >= 0)
);

CREATE INDEX IF NOT EXISTS dead_letters_status_idx
  ON dead_letters (status, failed_at, dead_letter_id);
