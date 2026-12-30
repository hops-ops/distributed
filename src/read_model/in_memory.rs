//! InMemoryReadModelStore - HashMap-backed read model store for testing and development.
#![expect(
    clippy::manual_async_fn,
    reason = "async trait impls return impl Future + Send to preserve public Send bounds"
)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, RwLock};

use super::plan::{
    apply_patch_values_preserving_key, row_concurrency_conflict, row_values_from_key_and_patch,
    validate_row_expected_version,
};
use super::{
    ReadModelIncludeRows, ReadModelLoadGraph, ReadModelLoadRequest, RelationalReadModel, Versioned,
};
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{conform_key, key_fingerprint};
use crate::table::{
    PatchMode, RowKey, RowValue, RowValues, RowWriteMode, TableMutation, TableSchema,
    TableSchemaRegistry, TableStoreError, TableWritePlan,
};

#[derive(Clone)]
pub(crate) struct StoredRow {
    pub(crate) values: RowValues,
    pub(crate) version: u64,
}

pub(crate) const INITIAL_MODEL_VERSION: u64 = 1;

/// Return the next optimistic version for a read model row.
///
/// Missing rows start at version 1; existing rows must increment without
/// overflowing so release builds cannot wrap back to 0.
pub(crate) fn next_model_version(
    key: &str,
    current_version: Option<u64>,
) -> Result<u64, TableStoreError> {
    match current_version {
        Some(version) => version.checked_add(1).ok_or_else(|| {
            TableStoreError::Storage(format!("read model version overflow for {key}"))
        }),
        None => Ok(INITIAL_MODEL_VERSION),
    }
}

pub(crate) fn apply_read_model_write_plan(
    mut plan: TableWritePlan,
    staged_rows: &mut HashMap<String, StoredRow>,
) -> Result<(), TableStoreError> {
    plan.conform()?;

    for mutation in plan.mutations {
        match mutation {
            TableMutation::UpsertRow(mutation) => {
                let key = relational_storage_key(&mutation.schema.table_name, &mutation.key);
                let current_version = staged_rows.get(&key).map(|row| row.version);
                validate_row_expected_version(
                    mutation.schema,
                    &mutation.key,
                    &mutation.expected_version,
                    current_version,
                )?;
                if matches!(mutation.mode, RowWriteMode::Insert) && current_version.is_some() {
                    return Err(row_concurrency_conflict(
                        mutation.schema,
                        &mutation.key,
                        0,
                        current_version.unwrap_or_default(),
                    ));
                }

                let new_version = next_model_version(&key, current_version)?;
                staged_rows.insert(
                    key,
                    StoredRow {
                        values: mutation.values,
                        version: new_version,
                    },
                );
            }
            TableMutation::PatchRow(mutation) => {
                let key = relational_storage_key(&mutation.schema.table_name, &mutation.key);
                let current_version = staged_rows.get(&key).map(|row| row.version);
                validate_row_expected_version(
                    mutation.schema,
                    &mutation.key,
                    &mutation.expected_version,
                    current_version,
                )?;

                match staged_rows.get_mut(&key) {
                    Some(row) => {
                        apply_patch_values_preserving_key(
                            mutation.schema,
                            &mutation.key,
                            &mut row.values,
                            mutation.patch.into_values(),
                        )?;
                        row.version = next_model_version(&key, current_version)?;
                    }
                    None if matches!(mutation.mode, PatchMode::InsertMissing) => {
                        let values = row_values_from_key_and_patch(
                            mutation.schema,
                            &mutation.key,
                            mutation.patch.into_values(),
                        )?;
                        staged_rows.insert(
                            key.clone(),
                            StoredRow {
                                values,
                                version: INITIAL_MODEL_VERSION,
                            },
                        );
                    }
                    None => {
                        return Err(TableStoreError::NotFound {
                            collection: mutation.schema.table_name.clone(),
                            id: key_fingerprint(&mutation.key),
                        });
                    }
                }
            }
            TableMutation::DeleteRow(mutation) => {
                let key = relational_storage_key(&mutation.schema.table_name, &mutation.key);
                let current_version = staged_rows.get(&key).map(|row| row.version);
                validate_row_expected_version(
                    mutation.schema,
                    &mutation.key,
                    &mutation.expected_version,
                    current_version,
                )?;
                staged_rows.remove(&key);
            }
        }
    }

    Ok(())
}

pub(crate) fn relational_storage_key(table_name: &str, key: &RowKey) -> String {
    format!("{}:{}", table_name, key_fingerprint(key))
}

/// In-memory read model store backed by a HashMap.
///
/// Clone-friendly via Arc.
#[derive(Clone)]
pub struct InMemoryReadModelStore {
    pub(crate) relational_rows: Arc<RwLock<HashMap<String, StoredRow>>>,
    schema_registry: Arc<RwLock<TableSchemaRegistry>>,
    causal_tables: Arc<RwLock<HashSet<String>>>,
}

impl Default for InMemoryReadModelStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryReadModelStore {
    /// Create a new empty read model store.
    pub fn new() -> Self {
        Self::with_causal_table_marker(Arc::new(RwLock::new(HashSet::new())))
    }

    pub(crate) fn with_causal_table_marker(causal_tables: Arc<RwLock<HashSet<String>>>) -> Self {
        Self {
            relational_rows: Arc::new(RwLock::new(HashMap::new())),
            schema_registry: Arc::new(RwLock::new(TableSchemaRegistry::new())),
            causal_tables,
        }
    }

    /// Register a relational read-model schema for explicit include execution.
    pub fn register_schema<M>(&self) -> Result<(), TableStoreError>
    where
        M: RelationalReadModel,
    {
        let mut registry = self
            .schema_registry
            .write()
            .map_err(|_| TableStoreError::Storage("schema registry lock poisoned".into()))?;
        registry.register::<M>()?;
        Ok(())
    }

    /// Register an already-built relational read-model schema.
    pub fn register_read_model_schema(&self, schema: TableSchema) -> Result<(), TableStoreError> {
        let mut registry = self
            .schema_registry
            .write()
            .map_err(|_| TableStoreError::Storage("schema registry lock poisoned".into()))?;
        registry.register_schema(schema)?;
        Ok(())
    }
}

impl ReadModelWritePlanStore for InMemoryReadModelStore {
    fn commit_write_plan(
        &self,
        plan: TableWritePlan,
    ) -> impl Future<Output = Result<(), TableStoreError>> + Send + '_ {
        async move {
            let mut relational_rows = self
                .relational_rows
                .write()
                .map_err(|_| TableStoreError::Storage("lock poisoned".into()))?;
            let causal_tables = self.causal_tables.read().map_err(|_| {
                TableStoreError::Storage("causal table marker lock poisoned".into())
            })?;
            if let Some(table) = plan
                .mutations
                .iter()
                .map(TableMutation::table_name)
                .find(|table| causal_tables.contains(*table))
            {
                return Err(TableStoreError::CausalWriteRequired {
                    table: table.to_string(),
                });
            }

            let mut staged_rows = relational_rows.clone();
            apply_read_model_write_plan(plan, &mut staged_rows)?;
            *relational_rows = staged_rows;
            Ok(())
        }
    }
}

impl RelationalReadModelQueryStore for InMemoryReadModelStore {
    fn scan_read_model(
        &self,
        request: super::ReadModelScanRequest,
    ) -> impl Future<Output = Result<super::ReadModelScanPage, TableStoreError>> + Send + '_ {
        async move {
            request.validate()?;
            let registry = self
                .schema_registry
                .read()
                .map_err(|_| TableStoreError::Storage("schema registry lock poisoned".into()))?;
            if registry
                .schema_for_model(&request.schema.model_name)
                .is_some_and(|s| s != &request.schema)
            {
                return Err(TableStoreError::Metadata(
                    "scan schema differs from registered model".into(),
                ));
            }
            let rows = self
                .relational_rows
                .read()
                .map_err(|_| TableStoreError::Storage("row lock poisoned".into()))?;
            let prefix = format!("{}:", request.schema.table_name);
            let mut selected = BTreeMap::new();
            for (storage_key, row) in rows.iter() {
                if !storage_key.starts_with(&prefix) || !request.matches(&row.values) {
                    continue;
                }
                let Some(RowValue::String(key)) = row.values.get(request.key_column()) else {
                    return Err(TableStoreError::Metadata("invalid scan row key".into()));
                };
                if request.after().is_some_and(|after| key.as_str() <= after) {
                    continue;
                }
                selected.insert(key, row);
                if selected.len() > usize::from(request.limit) + 1 {
                    selected.pop_last();
                }
            }
            request.finish(
                selected
                    .into_values()
                    .map(|row| Versioned {
                        data: row.values.clone(),
                        version: row.version,
                    })
                    .collect(),
            )
        }
    }

    fn load_graph(
        &self,
        mut request: ReadModelLoadRequest,
    ) -> impl Future<Output = Result<ReadModelLoadGraph, TableStoreError>> + Send + '_ {
        async move {
            conform_key(&request.schema, &mut request.key)?;
            let root_schema = &request.schema;
            let include_specs = {
                let registry = self.schema_registry.read().map_err(|_| {
                    TableStoreError::Storage("schema registry lock poisoned".into())
                })?;
                request.resolve_includes(&registry, |name| format!(
                    "many-to-many relationship `{name}` includes are not supported until join metadata declares source and target keys"
                ))?
            };

            let rows = self
                .relational_rows
                .read()
                .map_err(|_| TableStoreError::Storage("lock poisoned".into()))?;
            let root_storage_key = relational_storage_key(&root_schema.table_name, &request.key);
            let Some(root_row) = rows.get(&root_storage_key) else {
                return Ok(ReadModelLoadGraph::default());
            };
            let root = Versioned {
                data: root_row.values.clone(),
                version: root_row.version,
            };

            let mut includes = BTreeMap::new();
            for mut include in include_specs {
                include.rows = load_relationship_rows(&rows, root_schema, &root.data, &include)?;
                includes.insert(include.relationship.field_name.clone(), include);
            }

            Ok(ReadModelLoadGraph {
                root: Some(root),
                includes,
            })
        }
    }
}

fn load_relationship_rows(
    rows: &HashMap<String, StoredRow>,
    root_schema: &TableSchema,
    root_row: &RowValues,
    include: &ReadModelIncludeRows,
) -> Result<Vec<Versioned<RowValues>>, TableStoreError> {
    let (column, value) = include.join_filter(root_schema, root_row)?;
    Ok(rows_matching_column(
        rows,
        &include.target_schema.table_name,
        &column,
        value,
    ))
}

fn rows_matching_column(
    rows: &HashMap<String, StoredRow>,
    table_name: &str,
    column: &str,
    value: &RowValue,
) -> Vec<Versioned<RowValues>> {
    if matches!(value, RowValue::Null) {
        return Vec::new();
    }
    let prefix = format!("{table_name}:");
    let mut matches = rows
        .iter()
        .filter(|(key, row)| key.starts_with(&prefix) && row.values.get(column) == Some(value))
        .map(|(key, row)| {
            (
                key.clone(),
                Versioned {
                    data: row.values.clone(),
                    version: row.version,
                },
            )
        })
        .collect::<Vec<_>>();
    matches.sort_by(|left, right| left.0.cmp(&right.0));
    matches.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{
        ColumnType, DeleteTableRowMutation, ExpectedVersion, PatchTableRowMutation, PrimaryKey,
        RelationshipDef, RelationshipKind, RowPatch, TableColumn, TableRowMutation,
    };

    fn test_row_schema() -> &'static TableSchema {
        static SCHEMA: std::sync::LazyLock<TableSchema> =
            std::sync::LazyLock::new(|| TableSchema {
                model_name: "TestRow".into(),
                table_name: "test_rows".into(),
                columns: vec![TableColumn::new("id", "id", ColumnType::Text)],
                primary_key: PrimaryKey::new(["id"]),
                version_column: None,
                indexes: Vec::new(),
                relationships: Vec::new(),
                kind: crate::table::TableKind::ReadModel,
            });
        &SCHEMA
    }

    #[tokio::test]
    async fn relational_write_plan_upserts_rows() {
        let store = InMemoryReadModelStore::new();
        let schema = test_row_schema();
        let key = RowKey::new([("id", RowValue::String("row-1".into()))]);
        let mut values = RowValues::new();
        values.insert("id", RowValue::String("row-1".into()));

        store
            .commit_write_plan(TableWritePlan::new(vec![TableMutation::UpsertRow(
                TableRowMutation {
                    schema,
                    key: key.clone(),
                    values,
                    expected_version: ExpectedVersion::Any,
                    mode: RowWriteMode::Upsert,
                },
            )]))
            .await
            .unwrap();
        let row = store
            .relational_rows
            .read()
            .unwrap()
            .get(&relational_storage_key(&schema.table_name, &key))
            .cloned()
            .unwrap();

        assert_eq!(row.version, 1);
        assert_eq!(
            row.values.get("id"),
            Some(&RowValue::String("row-1".into()))
        );
    }

    #[test]
    fn belongs_to_unique_key_matches_values_not_primary_key_and_never_nulls() {
        let mut target = test_row_schema().clone();
        target.columns.push(TableColumn {
            nullable: true,
            ..TableColumn::new("slug", "slug", ColumnType::Text)
        });
        target.indexes.push(crate::table::TableIndex {
            name: None,
            columns: vec!["slug".into()],
            unique: true,
        });
        let mut source = test_row_schema().clone();
        source.columns.push(TableColumn {
            nullable: true,
            ..TableColumn::new("target_slug", "target_slug", ColumnType::Text)
        });
        let spec = ReadModelIncludeRows {
            rows: Vec::new(),
            target_schema: target.clone(),
            relationship: RelationshipDef {
                field_name: "target".into(),
                kind: RelationshipKind::BelongsTo,
                target_model: target.model_name.clone(),
                foreign_key: Some("target_slug".into()),
                references: Some("slug".into()),
                through: None,
                target_foreign_key: None,
            },
        };
        let mut rows = HashMap::new();
        for (id, slug) in [
            ("opaque", RowValue::String("chosen".into())),
            ("chosen", RowValue::String("other".into())),
            ("null-target", RowValue::Null),
        ] {
            let key = RowKey::new([("id", RowValue::String(id.into()))]);
            let mut values = RowValues::new();
            values.insert("id", RowValue::String(id.into()));
            values.insert("slug", slug);
            rows.insert(
                relational_storage_key(&target.table_name, &key),
                StoredRow { values, version: 1 },
            );
        }
        let mut root = RowValues::new();
        root.insert("target_slug", RowValue::String("chosen".into()));
        let found = load_relationship_rows(&rows, &source, &root, &spec).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].data.get("id"),
            Some(&RowValue::String("opaque".into()))
        );
        root.insert("target_slug", RowValue::Null);
        assert!(load_relationship_rows(&rows, &source, &root, &spec)
            .unwrap()
            .is_empty());
        root.insert("target_slug", RowValue::String("missing".into()));
        assert!(load_relationship_rows(&rows, &source, &root, &spec)
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn relational_write_plan_patches_and_deletes_rows() {
        let store = InMemoryReadModelStore::new();
        let schema = test_row_schema();
        let key = RowKey::new([("id", RowValue::String("row-1".into()))]);
        let mut values = RowValues::new();
        values.insert("id", RowValue::String("row-1".into()));

        store
            .commit_write_plan(TableWritePlan::new(vec![TableMutation::UpsertRow(
                TableRowMutation {
                    schema,
                    key: key.clone(),
                    values,
                    expected_version: ExpectedVersion::Any,
                    mode: RowWriteMode::Upsert,
                },
            )]))
            .await
            .unwrap();
        store
            .commit_write_plan(TableWritePlan::new(vec![TableMutation::PatchRow(
                PatchTableRowMutation {
                    schema,
                    key: key.clone(),
                    patch: RowPatch::new().set("id", RowValue::String("row-1".into())),
                    expected_version: ExpectedVersion::Exact(1),
                    mode: PatchMode::UpdateExisting,
                },
            )]))
            .await
            .unwrap();
        let version = store
            .relational_rows
            .read()
            .unwrap()
            .get(&relational_storage_key(&schema.table_name, &key))
            .unwrap()
            .version;
        assert_eq!(version, 2);

        store
            .commit_write_plan(TableWritePlan::new(vec![TableMutation::DeleteRow(
                DeleteTableRowMutation {
                    schema,
                    key: key.clone(),
                    expected_version: ExpectedVersion::Exact(2),
                },
            )]))
            .await
            .unwrap();
        assert!(!store
            .relational_rows
            .read()
            .unwrap()
            .contains_key(&relational_storage_key(&schema.table_name, &key)));
    }
}
