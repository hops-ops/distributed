-- The message a projector stopped on, kept with its terminal failure so an
-- operator can discard the input explicitly: the discard records it as a
-- dead letter (the message unchanged, the failure as its reason), records a
-- receipt for it so a redelivery is a duplicate, and resumes the partition.
--
-- `input_message` is the transport message without its payload, as JSON
-- (name, kind, id, content type, metadata); `input_payload` is the payload,
-- byte for byte, as a dead letter keeps it. The message is the one the bus
-- delivered, so the bus's message size limit bounds it; it is not truncated,
-- since a discarded input is kept to be inspected or replayed as it was.
-- A failure recorded before this migration has neither; such an input cannot
-- be discarded, only repaired or rebuilt.
ALTER TABLE projection_failures ADD COLUMN input_message text;
ALTER TABLE projection_failures ADD COLUMN input_payload bytea;
