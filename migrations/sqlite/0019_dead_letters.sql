-- Dead letters a service's consumers gave up on, recorded by the framework's
-- `distributed.dead_letter` handler. One row per death: a dead letter
-- delivered twice is one row (its id is the key), a message that dies twice
-- on the bus is two (the id carries the time it failed).
--
-- A row moves through:
--   dead -> redrive_requested      an operator asks for a redrive
--   redrive_requested -> redriving the consumer's service claims it
--                                  (claimed_by, claim_expires_at); an expired
--                                  claim may be taken by another replica
--   redriving -> redriven          the consumer handled the message
--   redriving -> dead              it failed again: reason, error_kind and
--                                  failed_at are the new failure's, attempts
--                                  one more
--   dead | redrive_requested | redriving with an expired claim -> discarded
--                                  an operator gives it up (terminal)
-- A replica claims one row at a time, for twice the time it lets the
-- dispatch run, so a claim it still acts on has not expired.
-- Only an operator deletes rows: `distributed dead-letters prune` removes
-- redriven and discarded ones settled before a cutoff, never one still to
-- act on.
--
-- `reason` is the failure's own text and may carry payload or tenant data:
-- it is shown to an operator and logged, never used in a metric or alert.
CREATE TABLE IF NOT EXISTS dead_letters (
  dead_letter_id TEXT NOT NULL PRIMARY KEY,
  consumer TEXT NOT NULL,
  subscriber TEXT,
  message_id TEXT,
  message_name TEXT NOT NULL,
  message_kind TEXT NOT NULL,
  content_type TEXT NOT NULL,
  metadata TEXT NOT NULL,
  payload BLOB NOT NULL,
  reason TEXT NOT NULL,
  error_kind TEXT NOT NULL,
  attempts INTEGER NOT NULL,
  failed_at INTEGER NOT NULL,
  recorded_at INTEGER NOT NULL,
  status TEXT NOT NULL,
  redrive_requested_at INTEGER,
  claimed_by TEXT,
  claim_expires_at INTEGER,
  redrives INTEGER NOT NULL DEFAULT 0,
  redriven_at INTEGER,
  discarded_at INTEGER,
  CHECK (dead_letter_id <> ''),
  CHECK (message_kind IN ('command', 'event')),
  CHECK (error_kind IN ('retryable', 'permanent')),
  CHECK (status IN ('dead', 'redrive_requested', 'redriving', 'redriven', 'discarded')),
  CHECK ((status = 'redriving') = (claimed_by IS NOT NULL AND claim_expires_at IS NOT NULL)),
  CHECK (status NOT IN ('redrive_requested', 'redriving') OR redrive_requested_at IS NOT NULL),
  CHECK (subscriber IS NULL OR status NOT IN ('redrive_requested', 'redriving', 'redriven')),
  CHECK (attempts >= 0),
  CHECK (redrives >= 0)
);

CREATE INDEX IF NOT EXISTS dead_letters_status_idx
  ON dead_letters (status, failed_at, dead_letter_id);

CREATE INDEX IF NOT EXISTS dead_letters_redrive_idx
  ON dead_letters (consumer, status, redrive_requested_at, dead_letter_id);
