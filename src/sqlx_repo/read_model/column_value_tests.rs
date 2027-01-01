//! A store keeps what [`ColumnType::conform`] says, whatever was written
//! before it.
//!
//! Every store here has one connection, and each case a table of its own: sqlx
//! prepares a statement text once per connection, with the parameter types of
//! the first write, so the first write of a table decides how a wrong bind of
//! a later one is read.

use crate::read_model::ReadModelLoadRequest;
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{
    sample_values, ColumnType, DeleteTableRowMutation, ExpectedVersion, PatchMode,
    PatchTableRowMutation, PrimaryKey, RowKey, RowPatch, RowValue, RowValues, RowWriteMode,
    TableColumn, TableKind, TableMutation, TableRowMutation, TableSchema, TableSchemaRegistry,
    TableStoreError, TableWritePlan, DEFAULT_TABLE_VERSION_COLUMN,
};

/// A table `id`, `value`, and the values its case is about.
struct Case {
    schema: &'static TableSchema,
    values: Vec<RowValue>,
}

fn case(name: String, id: ColumnType, value: ColumnType, values: Vec<RowValue>) -> Case {
    let schema = TableSchema {
        model_name: name.clone(),
        table_name: name,
        columns: vec![
            TableColumn {
                primary_key: true,
                ..TableColumn::new("id", "id", id)
            },
            TableColumn {
                nullable: true,
                ..TableColumn::new("value", "value", value)
            },
        ],
        primary_key: PrimaryKey::new(["id"]),
        version_column: Some(DEFAULT_TABLE_VERSION_COLUMN.into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    };
    Case {
        schema: Box::leak(Box::new(schema)),
        values,
    }
}

fn conformed(column_type: &ColumnType, value: &RowValue) -> Option<RowValue> {
    let mut value = value.clone();
    column_type.conform(&mut value).ok().map(|()| value)
}

/// One case per column type and value it takes: that value is written first.
/// A value it refuses never reaches a statement, so it cannot come first.
fn cell_cases() -> Vec<Case> {
    let types = [
        ColumnType::Text,
        ColumnType::Boolean,
        ColumnType::Integer,
        ColumnType::UnsignedInteger,
        ColumnType::Float,
        ColumnType::Bytes,
        ColumnType::Json,
        ColumnType::Timestamp,
    ];
    let mut cases = Vec::new();
    for column_type in types {
        let mut values = sample_values();
        if column_type == ColumnType::Timestamp {
            // Postgres refuses text that spells no time, by itself.
            values.retain(
                |value| !matches!(value, RowValue::String(text) if !text.starts_with("2026-")),
            );
        }
        for first in 0..values.len() {
            if conformed(&column_type, &values[first]).is_none() {
                continue;
            }
            let mut values = values.clone();
            values.swap(0, first);
            cases.push(case(
                format!("cells_{column_type:?}_{first}").to_lowercase(),
                ColumnType::Text,
                column_type.clone(),
                values,
            ));
        }
    }
    cases
}

/// One case per key type and spelling of one key, that spelling first.
fn key_cases() -> Vec<Case> {
    let spellings = [
        (
            ColumnType::Integer,
            vec![RowValue::I64(2), RowValue::U64(2)],
        ),
        (
            ColumnType::UnsignedInteger,
            vec![RowValue::U64(2), RowValue::I64(2)],
        ),
        (
            ColumnType::Float,
            vec![RowValue::F64(2.0), RowValue::I64(2), RowValue::U64(2)],
        ),
    ];
    let mut cases = Vec::new();
    for (id, spellings) in spellings {
        for first in 0..spellings.len() {
            let mut spellings = spellings.clone();
            spellings.swap(0, first);
            cases.push(case(
                format!("keys_{id:?}_{first}").to_lowercase(),
                id.clone(),
                ColumnType::Text,
                spellings,
            ));
        }
    }
    cases
}

fn key(id: &RowValue) -> RowKey {
    RowKey::new([("id", id.clone())])
}

fn upsert(
    schema: &'static TableSchema,
    id: &RowValue,
    value: &RowValue,
    expected_version: ExpectedVersion,
) -> TableMutation {
    let mut values = RowValues::new();
    values.insert("id", id.clone());
    values.insert("value", value.clone());
    TableMutation::UpsertRow(TableRowMutation {
        schema,
        key: key(id),
        values,
        expected_version,
        mode: RowWriteMode::Upsert,
    })
}

fn patch(
    schema: &'static TableSchema,
    id: &RowValue,
    value: &RowValue,
    expected_version: ExpectedVersion,
) -> TableMutation {
    TableMutation::PatchRow(PatchTableRowMutation {
        schema,
        key: key(id),
        patch: RowPatch::new().set("value", value.clone()),
        expected_version,
        mode: PatchMode::UpdateExisting,
    })
}

fn delete(
    schema: &'static TableSchema,
    id: &RowValue,
    expected_version: ExpectedVersion,
) -> TableMutation {
    TableMutation::DeleteRow(DeleteTableRowMutation {
        schema,
        key: key(id),
        expected_version,
    })
}

async fn write<S>(store: &S, mutation: TableMutation) -> Result<(), TableStoreError>
where
    S: ReadModelWritePlanStore,
{
    store
        .commit_write_plan(TableWritePlan::new(vec![mutation]))
        .await
}

async fn value_at<S>(
    store: &S,
    schema: &TableSchema,
    id: &RowValue,
) -> Result<Option<RowValue>, TableStoreError>
where
    S: RelationalReadModelQueryStore,
{
    let graph = store
        .load_graph(ReadModelLoadRequest {
            schema: schema.clone(),
            key: key(id),
            includes: Vec::new(),
        })
        .await?;
    Ok(graph
        .root
        .map(|row| row.data.get("value").expect("a whole row").clone()))
}

/// Every value in every column, by insert, by `ON CONFLICT DO UPDATE` and by
/// `UPDATE`, after each value the column takes.
async fn every_cell<S>(store: &S)
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
{
    let id = RowValue::String("row".into());
    for Case { schema, values } in cell_cases() {
        let column_type = &schema.columns[1].column_type;
        for value in &values {
            let writes = [
                upsert(schema, &id, value, ExpectedVersion::Any),
                patch(schema, &id, value, ExpectedVersion::Any),
            ];
            for mutation in writes {
                let case = format!("{value:?} in {column_type:?} after {:?}", values[0]);
                let written = write(store, mutation).await;
                match conformed(column_type, value) {
                    Some(stored) => {
                        written.unwrap_or_else(|error| panic!("{case}: {error}"));
                        let read = value_at(store, schema, &id).await.unwrap();
                        assert_eq!(read, Some(stored), "{case}");
                    }
                    None => assert!(
                        matches!(written, Err(TableStoreError::Metadata(_))),
                        "{case}: {written:?}"
                    ),
                }
            }
        }
    }
}

/// One row, however its key is spelled, in every `WHERE` clause; and no row
/// for a key the column does not store.
async fn every_key<S>(store: &S)
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
{
    use ExpectedVersion::{Any, Exact};

    let text = |value: &str| RowValue::String(value.into());
    for Case { schema, values } in key_cases() {
        for id in &values {
            for other in &values {
                let written = async |mutation, value: Option<&str>| {
                    write(store, mutation).await.unwrap();
                    for spelling in &values {
                        assert_eq!(
                            value_at(store, schema, spelling).await.unwrap(),
                            value.map(text),
                            "{} by {spelling:?}",
                            schema.table_name
                        );
                    }
                };
                written(upsert(schema, id, &text("1"), Any), Some("1")).await;
                written(upsert(schema, other, &text("2"), Exact(1)), Some("2")).await;
                written(patch(schema, id, &text("3"), Any), Some("3")).await;
                written(patch(schema, other, &text("4"), Exact(3)), Some("4")).await;
                written(delete(schema, id, Exact(4)), None).await;
                written(upsert(schema, other, &text("5"), Any), Some("5")).await;
                written(delete(schema, id, Any), None).await;
            }
        }

        let id_type = &schema.columns[0].column_type;
        for id in sample_values() {
            if conformed(id_type, &id).is_some() {
                continue;
            }
            let value = text("refused");
            for mutation in [
                upsert(schema, &id, &value, Any),
                patch(schema, &id, &value, Any),
                delete(schema, &id, Any),
            ] {
                let written = write(store, mutation).await;
                assert!(
                    matches!(written, Err(TableStoreError::Metadata(_))),
                    "{id:?} as {id_type:?} key: {written:?}"
                );
            }
            let read = value_at(store, schema, &id).await;
            assert!(
                matches!(read, Err(TableStoreError::Metadata(_))),
                "{id:?} as {id_type:?} key: {read:?}"
            );
        }
    }
}

fn registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    for case in cell_cases().into_iter().chain(key_cases()) {
        registry.register_schema(case.schema.clone()).unwrap();
    }
    registry
}

#[tokio::test]
async fn in_memory_keeps_what_the_column_stores() {
    let store = crate::InMemoryRepository::new();
    every_cell(&store).await;
    every_key(&store).await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_keeps_what_the_column_stores() {
    // An in-memory database is one connection's.
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    every_cell(&store).await;
    every_key(&store).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres_keeps_what_the_column_stores() {
    let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
        "DISTRIBUTED_TEST_POSTGRES_URL",
        "column values",
        "column_values",
    )
    .await
    else {
        return;
    };
    let one = sqlx::postgres::PgPoolOptions::new().max_connections(1);
    let pool = common::postgres::connect(one, url.parse().unwrap())
        .await
        .unwrap();
    // A timestamp reads back as text in the session's time zone.
    sqlx::query("SET TIME ZONE 'UTC'")
        .execute(&pool)
        .await
        .unwrap();
    crate::PostgresRepository::migrate_pool(&pool)
        .await
        .unwrap();
    let store = crate::PostgresRepository::new(pool);
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    every_cell(&store).await;
    every_key(&store).await;
}
