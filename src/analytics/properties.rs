//! Framework property keys that custom payload fields must not overwrite.

/// Property names written by command capture and the event forwarder.
pub(super) const RESERVED_PROPERTY_KEYS: &[&str] = &[
    "aggregate_type",
    "aggregate_id",
    "outcome",
    "error_kind",
    "latency_ms",
    "command",
    "command_id",
    "source",
    "correlation_id",
    "payload",
    "domain_event",
    "message_id",
    "occurrence_id",
    "idempotency_key",
    "replayed",
    "custom",
];

/// Whether `key` is reserved for the analytics schema.
pub(super) fn is_reserved_property(key: &str) -> bool {
    RESERVED_PROPERTY_KEYS
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_keys_are_matched_case_insensitively() {
        assert!(is_reserved_property("outcome"));
        assert!(is_reserved_property("Command_Id"));
        assert!(!is_reserved_property("title"));
    }
}
