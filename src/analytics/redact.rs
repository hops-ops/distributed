//! Recursive PII / secret redaction of JSON property maps.

use serde_json::{Map, Value};

const REDACTED: &str = "[redacted]";

/// Replace values whose keys match `redact_keys` (case-insensitive equality or
/// substring) anywhere in `value`.
pub(super) fn redact_value(value: &Value, redact_keys: &[String]) -> Value {
    match value {
        Value::Object(map) => Value::Object(redact_map(map, redact_keys)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| redact_value(item, redact_keys))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Redact an object map in place-by-copy.
pub(super) fn redact_map(map: &Map<String, Value>, redact_keys: &[String]) -> Map<String, Value> {
    map.iter()
        .map(|(key, value)| {
            if key_is_sensitive(key, redact_keys) {
                (key.clone(), Value::String(REDACTED.into()))
            } else {
                (key.clone(), redact_value(value, redact_keys))
            }
        })
        .collect()
}

pub(super) fn key_is_sensitive(key: &str, redact_keys: &[String]) -> bool {
    let lowered = key.to_ascii_lowercase();
    redact_keys.iter().any(|needle| {
        let needle = needle.to_ascii_lowercase();
        !needle.is_empty() && (lowered == needle || lowered.contains(&needle))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keys() -> Vec<String> {
        crate::analytics::DEFAULT_REDACT_KEYS
            .iter()
            .map(|key| (*key).to_string())
            .collect()
    }

    #[test]
    fn nested_secret_fields_are_redacted() {
        let value = json!({
            "title": "buy milk",
            "password": "hunter2",
            "nested": { "api_key": "abcd", "ok": true },
            "items": [{ "token": "xyz" }]
        });
        let redacted = redact_value(&value, &keys());
        assert_eq!(redacted["title"], "buy milk");
        assert_eq!(redacted["password"], REDACTED);
        assert_eq!(redacted["nested"]["api_key"], REDACTED);
        assert_eq!(redacted["nested"]["ok"], true);
        assert_eq!(redacted["items"][0]["token"], REDACTED);
    }

    #[test]
    fn email_substring_keys_are_redacted() {
        assert!(key_is_sensitive("user_email", &keys()));
        assert!(key_is_sensitive("Authorization", &keys()));
        assert!(!key_is_sensitive("title", &keys()));
    }
}
