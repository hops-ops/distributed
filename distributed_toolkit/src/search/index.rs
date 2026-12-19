//! Search index trait and deterministic in-memory implementation.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::types::{
    FacetCount, SearchDocument, SearchFilter, SearchHit, SearchQuery, SearchResult,
};
use crate::error::{require_nonempty, ToolkitResult};

/// Upsert, delete, and query documents.
pub trait SearchIndex {
    fn upsert(&mut self, document: SearchDocument) -> ToolkitResult<()>;
    fn delete(&mut self, index: &str, id: &str) -> ToolkitResult<()>;
    fn delete_at(&mut self, index: &str, id: &str, version: u64) -> ToolkitResult<()> {
        let _ = version;
        self.delete(index, id)
    }
    fn query(&self, query: &SearchQuery) -> ToolkitResult<SearchResult>;
}

/// Lowercase alphanumeric tokens.
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect()
}

fn field_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn matches_filter(document: &SearchDocument, filter: &SearchFilter) -> bool {
    match filter {
        SearchFilter::Eq { field, value } => document.fields.get(field) == Some(value),
        SearchFilter::In { field, values } => document
            .fields
            .get(field)
            .is_some_and(|current| values.iter().any(|value| value == current)),
    }
}

/// In-memory inverted index used by tests and local development.
#[derive(Debug, Clone, Default)]
pub struct InMemorySearchIndex {
    documents: BTreeMap<(String, String), SearchDocument>,
    tombstones: BTreeMap<(String, String), u64>,
}

impl InMemorySearchIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.documents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }
}

impl SearchIndex for InMemorySearchIndex {
    fn upsert(&mut self, document: SearchDocument) -> ToolkitResult<()> {
        let index = require_nonempty(&document.index, "index")?;
        let id = require_nonempty(&document.id, "id")?;
        let mut document = document;
        document.index = index.clone();
        document.id = id.clone();
        let key = (index, id);
        if self
            .tombstones
            .get(&key)
            .is_some_and(|version| document.version < *version)
        {
            return Ok(());
        }
        if self
            .documents
            .get(&key)
            .is_some_and(|current| document.version < current.version)
        {
            return Ok(());
        }
        self.tombstones.remove(&key);
        self.documents.insert(key, document);
        Ok(())
    }

    fn delete(&mut self, index: &str, id: &str) -> ToolkitResult<()> {
        self.delete_at(index, id, u64::MAX)
    }

    fn delete_at(&mut self, index: &str, id: &str, version: u64) -> ToolkitResult<()> {
        let index = require_nonempty(index, "index")?;
        let id = require_nonempty(id, "id")?;
        let key = (index, id);
        if self
            .documents
            .get(&key)
            .is_some_and(|current| version < current.version)
        {
            return Ok(());
        }
        if self
            .tombstones
            .get(&key)
            .is_some_and(|current| version < *current)
        {
            return Ok(());
        }
        self.documents.remove(&key);
        self.tombstones.insert(key, version);
        Ok(())
    }

    fn query(&self, query: &SearchQuery) -> ToolkitResult<SearchResult> {
        let index = require_nonempty(&query.index, "index")?;
        let terms = tokenize(&query.text);
        let mut hits = Vec::new();
        for ((doc_index, _), document) in &self.documents {
            if doc_index != &index {
                continue;
            }
            if !query
                .filters
                .iter()
                .all(|filter| matches_filter(document, filter))
            {
                continue;
            }
            let tokens: BTreeSet<_> = tokenize(&document.text).into_iter().collect();
            let field_text = document
                .fields
                .values()
                .map(field_string)
                .collect::<Vec<_>>()
                .join(" ");
            let field_tokens: BTreeSet<_> = tokenize(&field_text).into_iter().collect();
            let score = if terms.is_empty() {
                1.0
            } else {
                let matched = terms
                    .iter()
                    .filter(|term| tokens.contains(*term) || field_tokens.contains(*term))
                    .count();
                if matched == 0 {
                    continue;
                }
                matched as f64 / terms.len() as f64
            };
            hits.push(SearchHit {
                id: document.id.clone(),
                score,
                document: document.clone(),
            });
        }
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.id.cmp(&right.id))
        });
        let total = hits.len() as u64;
        let mut facet_counts: BTreeMap<(String, String), u64> = BTreeMap::new();
        for hit in &hits {
            for field in &query.facets {
                if let Some(value) = hit.document.fields.get(field) {
                    *facet_counts
                        .entry((field.clone(), field_string(value)))
                        .or_insert(0) += 1;
                }
            }
        }
        let facets = facet_counts
            .into_iter()
            .map(|((field, value), count)| FacetCount {
                field,
                value,
                count,
            })
            .collect();
        let hits = hits
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(SearchResult {
            hits,
            total,
            facets,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(id: &str, text: &str, status: &str) -> SearchDocument {
        let mut fields = BTreeMap::new();
        fields.insert("status".into(), json!(status));
        SearchDocument {
            index: "todos".into(),
            id: id.into(),
            text: text.into(),
            fields,
            version: 1,
        }
    }

    #[test]
    fn in_memory_query_filters_and_facets() {
        let mut index = InMemorySearchIndex::new();
        index.upsert(doc("1", "Write docs", "open")).unwrap();
        index.upsert(doc("2", "Write tests", "done")).unwrap();
        index.upsert(doc("3", "Ship release", "open")).unwrap();
        let mut query = SearchQuery::new("todos", "write");
        query.filters.push(SearchFilter::Eq {
            field: "status".into(),
            value: json!("open"),
        });
        query.facets.push("status".into());
        let result = index.query(&query).unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(result.hits[0].id, "1");
        assert_eq!(result.facets[0].count, 1);
        index.delete("todos", "1").unwrap();
        assert_eq!(
            index
                .query(&SearchQuery::new("todos", "write"))
                .unwrap()
                .total,
            1
        );
    }
}
