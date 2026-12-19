//! Search projector, in-memory index, Postgres FTS SQL, and hosted adapters.

use std::collections::BTreeMap;

use distributed_toolkit::search::{
    meilisearch_delete_request, meilisearch_search_request, meilisearch_upsert_request,
    postgres_delete_sql, postgres_facet_sql, postgres_query_sql, postgres_upsert_sql,
    typesense_delete_request, typesense_search_request, typesense_upsert_request,
    InMemorySearchIndex, IndexOp, SearchDocument, SearchFilter, SearchIndex, SearchProjector,
    SearchQuery,
};
use serde_json::json;

fn todo(id: &str, text: &str, status: &str) -> SearchDocument {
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
fn projector_is_idempotent_and_in_memory_query_supports_filters() {
    let mut projector = SearchProjector::new(InMemorySearchIndex::new());
    projector
        .apply("e1", IndexOp::Upsert(todo("1", "Write docs", "open")))
        .unwrap();
    projector
        .apply("e1", IndexOp::Upsert(todo("1", "Write docs", "open")))
        .unwrap();
    projector
        .apply("e2", IndexOp::Upsert(todo("2", "Write tests", "done")))
        .unwrap();

    let mut query = SearchQuery::new("todos", "write");
    query.filters.push(SearchFilter::Eq {
        field: "status".into(),
        value: json!("open"),
    });
    query.facets.push("status".into());
    let result = projector.index().query(&query).unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(result.hits[0].id, "1");
    assert_eq!(result.facets[0].value, "open");

    projector
        .apply(
            "e3",
            IndexOp::Delete {
                index: "todos".into(),
                id: "1".into(),
                version: 2,
            },
        )
        .unwrap();
    assert_eq!(
        projector
            .index()
            .query(&SearchQuery::new("todos", "docs"))
            .unwrap()
            .total,
        0
    );
}

#[test]
fn postgres_fts_builders_emit_tsvector_and_tsquery_sql() {
    let upsert = postgres_upsert_sql("toolkit_search_docs").unwrap();
    assert!(upsert.sql.contains("to_tsvector('english', $3)"));
    let delete = postgres_delete_sql("toolkit_search_docs").unwrap();
    assert!(delete.sql.contains("DELETE FROM toolkit_search_docs"));

    let mut query = SearchQuery::new("todos", "write");
    query.filters.push(SearchFilter::In {
        field: "status".into(),
        values: vec![json!("open"), json!("done")],
    });
    let search = postgres_query_sql("toolkit_search_docs", &query).unwrap();
    assert!(search.sql.contains("plainto_tsquery('english', $2)"));
    assert!(search.sql.contains("jsonb_array_elements_text($3)"));
    let facet = postgres_facet_sql("toolkit_search_docs", &query, "status").unwrap();
    assert!(facet.sql.contains("GROUP BY 1"));
}

#[test]
fn meilisearch_and_typesense_requests_cover_upsert_search_and_delete() {
    let document = todo("1", "Write docs", "open");
    let meili_upsert =
        meilisearch_upsert_request("http://localhost:7700", Some("key"), &document).unwrap();
    assert_eq!(meili_upsert.method, "POST");
    assert!(meili_upsert.url.ends_with("/indexes/todos/documents"));

    let mut query = SearchQuery::new("todos", "docs");
    query.facets.push("status".into());
    let meili_search =
        meilisearch_search_request("http://localhost:7700", Some("key"), &query).unwrap();
    assert_eq!(meili_search.body.as_ref().unwrap()["facets"][0], "status");
    let meili_delete =
        meilisearch_delete_request("http://localhost:7700", Some("key"), "todos", "1").unwrap();
    assert_eq!(meili_delete.method, "DELETE");

    let typesense_upsert =
        typesense_upsert_request("http://localhost:8108", "xyz", &document).unwrap();
    assert!(typesense_upsert.url.contains("action=upsert"));
    let typesense_search =
        typesense_search_request("http://localhost:8108", "xyz", &query, "text").unwrap();
    assert!(typesense_search.url.contains("facet_by=status"));
    let typesense_delete =
        typesense_delete_request("http://localhost:8108", "xyz", "todos", "1").unwrap();
    assert_eq!(typesense_delete.method, "DELETE");
}
