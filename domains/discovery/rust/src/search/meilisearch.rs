//! Meilisearch HTTP JSON request builders.

use serde_json::{json, Value};

use super::types::{SearchDocument, SearchFilter, SearchQuery};
use super::SearchHttpRequest;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

fn headers(api_key: Option<&str>) -> Vec<(String, String)> {
    let mut headers = vec![("content-type".into(), "application/json".into())];
    if let Some(key) = api_key.map(str::trim).filter(|value| !value.is_empty()) {
        headers.push(("authorization".into(), format!("Bearer {key}")));
    }
    headers
}

fn filter_expr(filters: &[SearchFilter]) -> ToolkitResult<Option<String>> {
    if filters.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    for filter in filters {
        match filter {
            SearchFilter::Eq { field, value } => {
                parts.push(format!("{field} = {}", encode_filter_value(value)?));
            }
            SearchFilter::In { field, values } => {
                let encoded = values
                    .iter()
                    .map(encode_filter_value)
                    .collect::<ToolkitResult<Vec<_>>>()?;
                parts.push(format!("{field} IN [{}]", encoded.join(", ")));
            }
        }
    }
    Ok(Some(parts.join(" AND ")))
}

fn encode_filter_value(value: &Value) -> ToolkitResult<String> {
    match value {
        Value::String(text) => Ok(format!("\"{}\"", text.replace('"', "\\\""))),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        _ => Err(ToolkitError::rejected(
            "Meilisearch filters support string, number, or bool values",
        )),
    }
}

/// `POST /indexes/{index}/documents`
pub fn meilisearch_upsert_request(
    base_url: &str,
    api_key: Option<&str>,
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
        url: format!("{base_url}/indexes/{index}/documents"),
        headers: headers(api_key),
        body: Some(Value::Array(vec![Value::Object(
            body.into_iter().collect(),
        )])),
    })
}

/// `DELETE /indexes/{index}/documents/{id}`
pub fn meilisearch_delete_request(
    base_url: &str,
    api_key: Option<&str>,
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
        url: format!("{base_url}/indexes/{index}/documents/{id}"),
        headers: headers(api_key),
        body: None,
    })
}

/// `POST /indexes/{index}/search`
pub fn meilisearch_search_request(
    base_url: &str,
    api_key: Option<&str>,
    query: &SearchQuery,
) -> ToolkitResult<SearchHttpRequest> {
    let base_url = require_nonempty(base_url, "base_url")?
        .trim_end_matches('/')
        .to_string();
    let index = require_nonempty(&query.index, "index")?;
    let mut body = json!({
        "q": query.text,
        "limit": query.limit,
        "offset": query.offset,
    });
    if let Some(filter) = filter_expr(&query.filters)? {
        body["filter"] = Value::String(filter);
    }
    if !query.facets.is_empty() {
        body["facets"] = json!(query.facets);
    }
    Ok(SearchHttpRequest {
        method: "POST".into(),
        url: format!("{base_url}/indexes/{index}/search"),
        headers: headers(api_key),
        body: Some(body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn search_request_includes_filter_and_facets() {
        let mut query = SearchQuery::new("todos", "docs");
        query.filters.push(SearchFilter::Eq {
            field: "status".into(),
            value: json!("open"),
        });
        query.facets.push("status".into());
        let request =
            meilisearch_search_request("http://localhost:7700/", Some("key"), &query).unwrap();
        assert_eq!(request.url, "http://localhost:7700/indexes/todos/search");
        let body = request.body.unwrap();
        assert_eq!(body["q"], "docs");
        assert_eq!(body["filter"], "status = \"open\"");
        assert_eq!(body["facets"][0], "status");
    }

    #[test]
    fn upsert_request_puts_id_and_text_on_the_document() {
        let document = SearchDocument {
            index: "todos".into(),
            id: "1".into(),
            text: "Write docs".into(),
            fields: BTreeMap::new(),
            version: 1,
        };
        let request = meilisearch_upsert_request("http://localhost:7700", None, &document).unwrap();
        assert_eq!(request.body.unwrap()[0]["id"], "1");
    }
}
