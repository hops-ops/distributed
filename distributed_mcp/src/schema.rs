//! JSON Schema for MCP tool inputs.

use serde_json::{json, Value};

/// Input schema advertised on `tools/list`.
///
/// MCP requires a JSON Schema object. Applications may pass a hand-written
/// schema or, with the `schemars` feature, derive one from a Rust type.
#[derive(Clone, Debug, PartialEq)]
pub struct InputSchema {
    value: Value,
}

impl InputSchema {
    /// Schema that accepts any JSON object.
    pub fn object() -> Self {
        Self {
            value: json!({
                "type": "object",
                "additionalProperties": true
            }),
        }
    }

    /// Use a caller-supplied JSON Schema value.
    ///
    /// # Errors
    ///
    /// When `value` is not a JSON object.
    pub fn from_value(value: Value) -> Result<Self, crate::McpError> {
        if !value.is_object() {
            return Err(crate::McpError::Invalid(
                "tool input schema must be a JSON object".into(),
            ));
        }
        Ok(Self { value })
    }

    /// Derive a JSON Schema from `T`. Requires the `schemars` feature.
    #[cfg(feature = "schemars")]
    pub fn of<T: schemars::JsonSchema>() -> Self {
        let schema = schemars::schema_for!(T);
        Self {
            value: serde_json::to_value(schema).unwrap_or_else(|_| json!({ "type": "object" })),
        }
    }

    /// The schema as JSON.
    pub fn as_value(&self) -> &Value {
        &self.value
    }

    /// Clone the schema as JSON.
    pub fn to_value(&self) -> Value {
        self.value.clone()
    }
}

impl Default for InputSchema {
    fn default() -> Self {
        Self::object()
    }
}

impl From<InputSchema> for Value {
    fn from(schema: InputSchema) -> Self {
        schema.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_value_rejects_non_objects() {
        assert!(InputSchema::from_value(serde_json::json!("nope")).is_err());
        assert!(InputSchema::from_value(serde_json::json!({ "type": "object" })).is_ok());
    }

    #[cfg(feature = "schemars")]
    #[test]
    fn schemars_derives_an_object_schema() {
        #[derive(schemars::JsonSchema)]
        #[allow(dead_code)]
        struct Create {
            id: String,
        }
        let schema = InputSchema::of::<Create>();
        assert_eq!(schema.as_value()["type"], "object");
    }
}
