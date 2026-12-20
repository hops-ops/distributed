//! Search documents, queries, filters, facets, and results.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Indexed document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchDocument {
    pub index: String,
    pub id: String,
    pub text: String,
    pub fields: BTreeMap<String, Value>,
    /// Monotonic document version used to fence late writes.
    #[serde(default)]
    pub version: u64,
}

/// Equality or membership filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SearchFilter {
    Eq { field: String, value: Value },
    In { field: String, values: Vec<Value> },
}

/// Full-text query with optional filters, facets, and paging.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub index: String,
    pub text: String,
    pub filters: Vec<SearchFilter>,
    pub facets: Vec<String>,
    pub limit: usize,
    pub offset: usize,
}

impl SearchQuery {
    pub fn new(index: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            index: index.into(),
            text: text.into(),
            filters: Vec::new(),
            facets: Vec::new(),
            limit: 20,
            offset: 0,
        }
    }
}

/// One matching document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: String,
    pub score: f64,
    pub document: SearchDocument,
}

/// Facet bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacetCount {
    pub field: String,
    pub value: String,
    pub count: u64,
}

/// Query result page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub total: u64,
    pub facets: Vec<FacetCount>,
}
