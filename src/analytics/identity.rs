//! Distinct id, org/group id, aggregate identity and correlation from Session.

use serde_json::Value;

use super::config::AnalyticsConfig;
use crate::microsvc::{Session, USER_ID_KEY};
use crate::trace_context::CORRELATION_ID;

/// Session user id, extra configured claim keys, or `"anonymous"`.
pub(super) fn distinct_id(session: &Session, config: &AnalyticsConfig) -> String {
    if let Some(user) = non_empty(session.user_id()) {
        return user.to_string();
    }
    if let Some(user) = non_empty(session.get(USER_ID_KEY)) {
        return user.to_string();
    }
    for key in &config.user_claim_keys {
        if let Some(user) = non_empty(session.get(key)) {
            return user.to_string();
        }
    }
    "anonymous".into()
}

/// First non-empty org / group claim, if any.
pub(super) fn group_id(session: &Session, config: &AnalyticsConfig) -> Option<String> {
    for key in &config.org_claim_keys {
        if let Some(value) = non_empty(session.get(key)) {
            return Some(value.to_string());
        }
    }
    None
}

/// Correlation id from session claims or W3C-adjacent metadata keys.
pub(super) fn correlation_id(session: &Session) -> Option<String> {
    const KEYS: &[&str] = &[
        CORRELATION_ID,
        "correlation-id",
        "x-correlation-id",
        "x-request-id",
    ];
    for key in KEYS {
        if let Some(value) = non_empty(session.get(key)) {
            return Some(value.to_string());
        }
    }
    None
}

/// First segment of a dotted command or event name (`todo.create` → `todo`).
pub(super) fn aggregate_type(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Aggregate id from common input / payload fields.
pub(super) fn aggregate_id(name: &str, payload: &Value) -> Option<String> {
    let object = payload.as_object()?;
    let aggregate = aggregate_type(name);
    let candidates = [
        "aggregate_id".to_string(),
        "id".to_string(),
        format!("{aggregate}_id"),
        format!("{aggregate}Id"),
    ];
    for key in candidates {
        if let Some(value) = object.get(&key) {
            if let Some(id) = value_as_id(value) {
                return Some(id);
            }
        }
    }
    None
}

fn value_as_id(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_user_is_anonymous() {
        let session = Session::new();
        assert_eq!(
            distinct_id(&session, &AnalyticsConfig::default()),
            "anonymous"
        );
    }

    #[test]
    fn user_id_and_org_claim_are_read_from_session() {
        let mut session = Session::new();
        session.set(USER_ID_KEY, "alice");
        session.set("x-org-id", "acme");
        let config = AnalyticsConfig::default();
        assert_eq!(distinct_id(&session, &config), "alice");
        assert_eq!(group_id(&session, &config).as_deref(), Some("acme"));
    }

    #[test]
    fn aggregate_id_prefers_id_field() {
        let payload = json!({ "id": "t1", "title": "x" });
        assert_eq!(aggregate_id("todo.create", &payload).as_deref(), Some("t1"));
        assert_eq!(aggregate_type("todo.create"), "todo");
    }
}
