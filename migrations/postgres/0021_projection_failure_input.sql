-- The message a projector stopped on, kept with its terminal failure so an
-- operator can discard the input explicitly: the discard records it as a
-- dead letter (the message unchanged, the failure as its reason), records a
-- receipt for it so a redelivery is a duplicate, and resumes the partition.
--
-- `input_message` is the transport message as JSON. A failure recorded
-- before this migration has none; such an input cannot be discarded, only
-- repaired or rebuilt.
ALTER TABLE projection_failures ADD COLUMN input_message text;
