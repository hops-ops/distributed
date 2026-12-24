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
    /// When `value` is not a JSON object whose root `type` is `"object"`.
    pub fn from_value(value: Value) -> Result<Self, crate::McpError> {
        if !is_object_root(&value) {
            return Err(crate::McpError::Invalid(
                "tool input schema must be a JSON object with type \"object\"".into(),
            ));
        }
        Ok(Self { value })
    }

    /// Derive a JSON Schema from a typed command input contract.
    ///
    /// # Errors
    ///
    /// When the contract cannot be represented as an object schema.
    pub fn from_command_input(
        input: &distributed::application::CommandTypeSpec,
    ) -> Result<Self, crate::McpError> {
        Self::from_value(command_input_schema(input))
    }

    /// Derive a JSON Schema from `T`. Requires the `schemars` feature.
    ///
    /// # Errors
    ///
    /// When `T` does not produce an object-root schema.
    #[cfg(feature = "schemars")]
    pub fn of<T: schemars::JsonSchema>() -> Result<Self, crate::McpError> {
        let schema = schemars::schema_for!(T);
        let value = serde_json::to_value(schema).unwrap_or_else(|_| json!({ "type": "object" }));
        Self::from_value(value)
    }

    /// The schema as JSON.
    pub fn as_value(&self) -> &Value {
        &self.value
    }

    /// Clone the schema as JSON.
    pub fn to_value(&self) -> Value {
        self.value.clone()
    }

    /// Check `arguments` against the advertised schema.
    ///
    /// Validates `type`, `required`, `properties`, `additionalProperties`,
    /// `items`, and `enum`. Other keywords are ignored.
    ///
    /// # Errors
    ///
    /// When `arguments` violate the schema.
    pub fn validate(&self, arguments: &Value) -> Result<(), crate::McpError> {
        validate_value(&self.value, arguments, "arguments")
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

fn command_input_schema(input: &distributed::application::CommandTypeSpec) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for field in &input.fields {
        properties.insert(field.name.clone(), field_schema(field));
        if !field.nullable {
            required.push(Value::String(field.name.clone()));
        }
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn field_schema(field: &distributed::application::CommandTypeField) -> Value {
    let mut schema = if let Some(nested) = &field.nested {
        command_input_schema(nested)
    } else if field.type_name == "JSON" {
        json!({})
    } else {
        json!({ "type": json_type_name(&field.type_name) })
    };
    if field.list {
        schema = json!({ "type": "array", "items": schema });
    }
    if field.nullable {
        schema = json!({ "anyOf": [schema, { "type": "null" }] });
    }
    schema
}

fn json_type_name(type_name: &str) -> &'static str {
    match type_name {
        "Boolean" => "boolean",
        "Int" | "BigInt" | "Float" => "number",
        _ => "string",
    }
}

fn is_object_root(value: &Value) -> bool {
    value
        .as_object()
        .and_then(|object| object.get("type"))
        .and_then(Value::as_str)
        == Some("object")
}

fn validate_value(schema: &Value, value: &Value, path: &str) -> Result<(), crate::McpError> {
    let Some(schema) = schema.as_object() else {
        return Ok(());
    };
    if let Some(expected) = schema.get("type").and_then(Value::as_str) {
        if !type_matches(expected, value) {
            return Err(crate::McpError::InvalidParams(format!(
                "{path} must be a JSON {expected}"
            )));
        }
    }
    if let Some(options) = schema.get("anyOf").and_then(Value::as_array) {
        let matched = options
            .iter()
            .any(|option| validate_value(option, value, path).is_ok());
        if !matched {
            return Err(crate::McpError::InvalidParams(format!(
                "{path} does not match any allowed schema"
            )));
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed.iter().any(|item| item == value) {
            return Err(crate::McpError::InvalidParams(format!(
                "{path} is not one of the allowed values"
            )));
        }
    }
    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for field in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(field) {
                    return Err(crate::McpError::InvalidParams(format!(
                        "{path} is missing required field `{field}`"
                    )));
                }
            }
        }
        let properties = schema.get("properties").and_then(Value::as_object);
        if let Some(properties) = properties {
            for (name, field_schema) in properties {
                if let Some(field) = object.get(name) {
                    validate_value(field_schema, field, &format!("{path}.{name}"))?;
                }
            }
        }
        if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
            for name in object.keys() {
                if properties.is_none_or(|properties| !properties.contains_key(name)) {
                    return Err(crate::McpError::InvalidParams(format!(
                        "{path} has unknown field `{name}`"
                    )));
                }
            }
        }
    }
    if let (Some(items), Some(array)) = (schema.get("items"), value.as_array()) {
        for (index, item) in array.iter().enumerate() {
            validate_value(items, item, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

fn type_matches(expected: &str, value: &Value) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_value_rejects_non_objects() {
        assert!(InputSchema::from_value(serde_json::json!("nope")).is_err());
        assert!(InputSchema::from_value(serde_json::json!({ "type": "string" })).is_err());
        assert!(InputSchema::from_value(serde_json::json!({ "type": "object" })).is_ok());
    }

    #[test]
    fn validate_enforces_required_fields_and_types() {
        let schema = InputSchema::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "title": { "type": "string" }
            },
            "required": ["id", "title"]
        }))
        .unwrap();
        assert!(schema
            .validate(&serde_json::json!({ "id": "n1", "title": "Hello" }))
            .is_ok());
        assert!(schema.validate(&serde_json::json!({ "id": "n1" })).is_err());
        assert!(schema
            .validate(&serde_json::json!({ "id": 1, "title": "Hello" }))
            .is_err());
    }

    #[test]
    fn validate_enforces_any_of() {
        let schema = InputSchema::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "title": { "anyOf": [{ "type": "string" }, { "type": "null" }] }
            }
        }))
        .unwrap();
        assert!(schema
            .validate(&serde_json::json!({ "title": "Hello" }))
            .is_ok());
        assert!(schema
            .validate(&serde_json::json!({ "title": null }))
            .is_ok());
        assert!(schema.validate(&serde_json::json!({ "title": 1 })).is_err());
    }

    #[cfg(feature = "schemars")]
    #[test]
    fn schemars_derives_an_object_schema() {
        #[derive(schemars::JsonSchema)]
        #[allow(dead_code)]
        struct Create {
            id: String,
        }
        let schema = InputSchema::of::<Create>().unwrap();
        assert_eq!(schema.as_value()["type"], "object");
        assert!(InputSchema::of::<String>().is_err());
    }
}
