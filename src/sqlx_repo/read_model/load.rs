use std::collections::BTreeMap;
use std::sync::RwLock;

use sqlx::{Database, Encode, Executor, IntoArguments, Type};

use super::{
    column_by_name, push_key_predicates, push_order_by_primary_key, quote_identifier,
    relational_row_select, row_to_versioned_values, SqlxReadModelBackend,
};
use crate::read_model::{ReadModelLoadGraph, ReadModelLoadRequest, Versioned};
use crate::sqlx_repo::read_model_storage_error;
use crate::table::{
    conform_key, RowValue, RowValues, TableSchema, TableSchemaRegistry, TableStoreError,
};

pub(crate) async fn load_read_model_graph<DB>(
    pool: &sqlx::Pool<DB>,
    schemas: &RwLock<TableSchemaRegistry>,
    mut request: ReadModelLoadRequest,
) -> Result<ReadModelLoadGraph, TableStoreError>
where
    DB: SqlxReadModelBackend,
    for<'c> &'c sqlx::Pool<DB>: Executor<'c, Database = DB>,
    <DB as Database>::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'r> &'r str: sqlx::ColumnIndex<<DB as Database>::Row>,
{
    conform_key(&request.schema, &mut request.key)?;
    let schema = &request.schema;
    let include_specs = if request.includes.is_empty() {
        Vec::new()
    } else {
        let registry = schemas.read().map_err(|_| {
            TableStoreError::Storage("read-model schema registry lock poisoned".into())
        })?;
        request.resolve_includes(&registry, |name| format!(
            "many-to-many relationship `{name}` includes are not supported by the ORM include loader (join metadata may declare source and target keys; the GraphQL engine traverses m2m independently)"
        ))?
    };
    let mut builder = relational_row_select::<DB>(schema)?;
    push_key_predicates(&mut builder, schema, &request.key)?;
    let Some(row) = builder
        .build()
        .fetch_optional(pool)
        .await
        .map_err(|err| read_model_storage_error(DB::BACKEND, "load relational row", err))?
    else {
        return Ok(ReadModelLoadGraph::default());
    };

    let root = row_to_versioned_values::<DB>(schema, &row)?;
    let mut includes = BTreeMap::new();
    for mut include in include_specs {
        let (column, value) = include.join_filter(schema, &root.data)?;
        include.rows =
            load_rows_matching_column(pool, &include.target_schema, &column, value).await?;
        includes.insert(include.relationship.field_name.clone(), include);
    }

    Ok(ReadModelLoadGraph {
        root: Some(root),
        includes,
    })
}

async fn load_rows_matching_column<DB>(
    pool: &sqlx::Pool<DB>,
    schema: &TableSchema,
    column_name: &str,
    value: &RowValue,
) -> Result<Vec<Versioned<RowValues>>, TableStoreError>
where
    DB: SqlxReadModelBackend,
    for<'c> &'c sqlx::Pool<DB>: Executor<'c, Database = DB>,
    <DB as Database>::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'r> &'r str: sqlx::ColumnIndex<<DB as Database>::Row>,
{
    let column = column_by_name(schema, column_name)?;
    let mut builder = relational_row_select::<DB>(schema)?;
    builder.push(" WHERE ");
    builder.push(quote_identifier(column_name));
    builder.push(" = ");
    DB::push_row_value_bind(&mut builder, value.clone(), column)?;
    push_order_by_primary_key(&mut builder, schema);

    let rows = builder
        .build()
        .fetch_all(pool)
        .await
        .map_err(|err| read_model_storage_error(DB::BACKEND, "load relationship rows", err))?;

    rows.iter()
        .map(|row| row_to_versioned_values::<DB>(schema, row))
        .collect()
}
