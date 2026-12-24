//! Postgres full-text SQL builders (`tsvector` / `tsquery`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::types::{SearchFilter, SearchQuery};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Parameterized SQL statement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SqlStatement {
    pub sql: String,
    pub params: Vec<Value>,
}

fn ident(name: &str, field: &str) -> ToolkitResult<String> {
    let name = require_nonempty(name, field)?;
    if name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && name
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
    {
        Ok(name)
    } else {
        Err(ToolkitError::rejected(format!(
            "{field} must be a simple SQL identifier"
        )))
    }
}

/// Upsert a document and refresh its `tsvector`.
pub fn postgres_upsert_sql(table: &str) -> ToolkitResult<SqlStatement> {
    let table = ident(table, "table")?;
    Ok(SqlStatement {
        sql: format!(
            "INSERT INTO {table} (index_name, doc_id, body, fields, tsv) \
             VALUES ($1, $2, $3, $4, to_tsvector('english', $3)) \
             ON CONFLICT (index_name, doc_id) DO UPDATE SET \
             body = EXCLUDED.body, fields = EXCLUDED.fields, \
             tsv = to_tsvector('english', EXCLUDED.body)"
        ),
        params: Vec::new(),
    })
}

/// Delete one document.
pub fn postgres_delete_sql(table: &str) -> ToolkitResult<SqlStatement> {
    let table = ident(table, "table")?;
    Ok(SqlStatement {
        sql: format!("DELETE FROM {table} WHERE index_name = $1 AND doc_id = $2"),
        params: Vec::new(),
    })
}

/// Build a ranked `plainto_tsquery` search with filters, facets, and paging.
pub fn postgres_query_sql(table: &str, query: &SearchQuery) -> ToolkitResult<SqlStatement> {
    let table = ident(table, "table")?;
    let mut params = vec![
        Value::String(query.index.clone()),
        Value::String(query.text.clone()),
    ];
    let mut clauses = vec![
        "index_name = $1".to_string(),
        "($2 = '' OR tsv @@ plainto_tsquery('english', $2))".to_string(),
    ];
    for filter in &query.filters {
        match filter {
            SearchFilter::Eq { field, value } => {
                let field = ident(field, "filter field")?;
                params.push(value.clone());
                clauses.push(format!("fields ->> '{field}' = ${}", params.len()));
            }
            SearchFilter::In { field, values } => {
                let field = ident(field, "filter field")?;
                params.push(Value::Array(values.clone()));
                clauses.push(format!(
                    "fields ->> '{field}' = ANY(SELECT jsonb_array_elements_text(${}))",
                    params.len()
                ));
            }
        }
    }
    params.push(Value::from(query.limit as u64));
    let limit_idx = params.len();
    params.push(Value::from(query.offset as u64));
    let offset_idx = params.len();
    let sql = format!(
        "SELECT doc_id, body, fields, ts_rank(tsv, plainto_tsquery('english', $2)) AS score \
         FROM {table} WHERE {} \
         ORDER BY score DESC, doc_id ASC LIMIT ${limit_idx} OFFSET ${offset_idx}",
        clauses.join(" AND ")
    );
    Ok(SqlStatement { sql, params })
}

/// Facet counts for the same filter set as [`postgres_query_sql`].
pub fn postgres_facet_sql(
    table: &str,
    query: &SearchQuery,
    field: &str,
) -> ToolkitResult<SqlStatement> {
    let table = ident(table, "table")?;
    let field = ident(field, "facet field")?;
    let mut statement = postgres_query_sql(&table, query)?;
    // Rebuild without limit/offset: drop the last two params.
    statement
        .params
        .truncate(statement.params.len().saturating_sub(2));
    let where_sql = statement
        .sql
        .split(" WHERE ")
        .nth(1)
        .and_then(|rest| rest.split(" ORDER BY ").next())
        .unwrap_or("index_name = $1");
    statement.sql = format!(
        "SELECT fields ->> '{field}' AS value, COUNT(*) AS count FROM {table} \
         WHERE {where_sql} GROUP BY 1 ORDER BY 1"
    );
    Ok(statement)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn query_sql_uses_plainto_tsquery_and_filters() {
        let mut query = SearchQuery::new("todos", "write docs");
        query.filters.push(SearchFilter::Eq {
            field: "status".into(),
            value: json!("open"),
        });
        let statement = postgres_query_sql("toolkit_search_docs", &query).unwrap();
        assert!(statement.sql.contains("plainto_tsquery('english', $2)"));
        assert!(statement.sql.contains("fields ->> 'status' = $3"));
        assert!(statement.sql.contains("LIMIT $4 OFFSET $5"));
        assert_eq!(statement.params[2], json!("open"));
        assert!(postgres_query_sql("bad-table", &query).is_err());
        let upsert = postgres_upsert_sql("toolkit_search_docs").unwrap();
        assert!(upsert.sql.contains("to_tsvector('english', $3)"));
    }
}
