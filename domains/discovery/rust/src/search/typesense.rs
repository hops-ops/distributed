//! Typesense HTTP JSON request builders.

use serde_json::Value;

use super::types::{SearchDocument, SearchFilter, SearchQuery};
use super::SearchHttpRequest;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

fn headers(api_key: &str) -> ToolkitResult<Vec<(String, String)>> {
    let api_key = require_nonempty(api_key, "api_key")?;
    Ok(vec![
        ("content-type".into(), "application/json".into()),
        ("x-typesense-api-key".into(), api_key),
    ])
}

fn filter_expr(filters: &[SearchFilter]) -> ToolkitResult<Option<String>> {
    if filters.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    for filter in filters {
        match filter {
            SearchFilter::Eq { field, value } => {
                parts.push(format!("{field}:={}", encode_filter_value(value)?));
            }
            SearchFilter::In { field, values } => {
                let encoded = values
                    .iter()
                    .map(encode_filter_value)
                    .collect::<ToolkitResult<Vec<_>>>()?;
                parts.push(format!("{field}:[{}]", encoded.join(",")));
            }
        }
    }
    Ok(Some(parts.join(" && ")))
}

fn encode_filter_value(value: &Value) -> ToolkitResult<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        _ => Err(ToolkitError::rejected(
            "Typesense filters support string, number, or bool values",
        )),
    }
}

fn encode_query(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `POST /collections/{index}/documents?action=upsert`
pub fn typesense_upsert_request(
    base_url: &str,
    api_key: &str,
    document: &SearchDocument,
) -> ToolkitResult<SearchHttpRequest> {
    let base_url = require_nonempty(base_url, "base_url")?
        .trim_end_matches('/')
        .to_string();
    let index = require_nonempty(&document.index, "index")?;
    let mut body = document.fields.clone();
    body.insert("id".into(), Value::String(document.id.clone()));
    body.insert("text".into(), Value::String(document.text.clone()));
    Ok(SearchHttpRequest {
        method: "POST".into(),
        url: format!("{base_url}/collections/{index}/documents?action=upsert"),
        headers: headers(api_key)?,
        body: Some(Value::Object(body.into_iter().collect())),
    })
}

/// `DELETE /collections/{index}/documents/{id}`
pub fn typesense_delete_request(
    base_url: &str,
    api_key: &str,
    index: &str,
    id: &str,
) -> ToolkitResult<SearchHttpRequest> {
    let base_url = require_nonempty(base_url, "base_url")?
        .trim_end_matches('/')
        .to_string();
    let index = require_nonempty(index, "index")?;
    let id = require_nonempty(id, "id")?;
    Ok(SearchHttpRequest {
        method: "DELETE".into(),
        url: format!("{base_url}/collections/{index}/documents/{id}"),
        headers: headers(api_key)?,
        body: None,
    })
}

/// `GET /collections/{index}/documents/search`
pub fn typesense_search_request(
    base_url: &str,
    api_key: &str,
    query: &SearchQuery,
    query_by: &str,
) -> ToolkitResult<SearchHttpRequest> {
    let base_url = require_nonempty(base_url, "base_url")?
        .trim_end_matches('/')
        .to_string();
    let index = require_nonempty(&query.index, "index")?;
    let query_by = require_nonempty(query_by, "query_by")?;
    let mut params = vec![
        format!("q={}", encode_query(&query.text)),
        format!("query_by={}", encode_query(&query_by)),
        format!("per_page={}", query.limit),
        format!("page={}", query.offset / query.limit.max(1) + 1),
    ];
    if let Some(filter) = filter_expr(&query.filters)? {
        params.push(format!("filter_by={}", encode_query(&filter)));
    }
    if !query.facets.is_empty() {
        params.push(format!(
            "facet_by={}",
            encode_query(&query.facets.join(","))
        ));
    }
    Ok(SearchHttpRequest {
        method: "GET".into(),
        url: format!(
            "{base_url}/collections/{index}/documents/search?{}",
            params.join("&")
        ),
        headers: headers(api_key)?,
        body: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn search_request_encodes_query_filter_and_facets() {
        let mut query = SearchQuery::new("todos", "write docs");
        query.filters.push(SearchFilter::Eq {
            field: "status".into(),
            value: json!("open"),
        });
        query.facets.push("status".into());
        let request =
            typesense_search_request("http://localhost:8108", "xyz", &query, "text").unwrap();
        assert!(request.url.contains("/collections/todos/documents/search?"));
        assert!(request.url.contains("q=write%20docs"));
        assert!(request.url.contains("query_by=text"));
        assert!(request.url.contains("filter_by=status%3A%3Dopen"));
        assert!(request.url.contains("facet_by=status"));
        assert!(request
            .headers
            .iter()
            .any(|(name, value)| name == "x-typesense-api-key" && value == "xyz"));
    }

    #[test]
    fn upsert_request_uses_action_upsert() {
        let document = SearchDocument {
            index: "todos".into(),
            id: "1".into(),
            text: "Write docs".into(),
            fields: BTreeMap::new(),
            version: 1,
        };
        let request = typesense_upsert_request("http://localhost:8108", "xyz", &document).unwrap();
        assert!(request.url.ends_with("?action=upsert"));
        assert_eq!(request.body.unwrap()["id"], "1");
    }
}
