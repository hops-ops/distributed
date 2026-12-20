//! Event-driven full-text search indexing and query adapters.
//!
//! [`SearchIndex`] is the portable contract. [`InMemorySearchIndex`] is the
//! deterministic implementation for tests and local development.
//! [`postgres`] builds `tsvector` / `tsquery` SQL. Meilisearch and Typesense
//! HTTP JSON adapters compile on native targets only.

mod index;
mod postgres;
mod projector;
mod types;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod meilisearch;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod typesense;

pub use index::{tokenize, InMemorySearchIndex, SearchIndex};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use meilisearch::{
    meilisearch_delete_request, meilisearch_search_request, meilisearch_upsert_request,
};
pub use postgres::{
    postgres_delete_sql, postgres_facet_sql, postgres_query_sql, postgres_upsert_sql, SqlStatement,
};
pub use projector::{
    IndexOp, SearchIndexReceipt, SearchIndexReceiptAppliedDomainEvent, SearchIndexReceiptState,
    SearchProjector,
};
pub use types::{FacetCount, SearchDocument, SearchFilter, SearchHit, SearchQuery, SearchResult};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use typesense::{typesense_delete_request, typesense_search_request, typesense_upsert_request};

/// Portable HTTP JSON request used by hosted search adapters.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SearchHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<serde_json::Value>,
}
