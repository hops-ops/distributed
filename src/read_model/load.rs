//! Explicit primary-key load requests and the untyped graphs adapters return.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};

use super::workspace::ReadModelWorkspace;
use super::{RelationalReadModel, RelationalReadModelIncludes, Versioned};
use crate::table::{
    belongs_to_join_columns, has_many_join_columns, RelationshipDef, RelationshipKind, RowKey,
    RowValue, RowValues, TableSchema, TableSchemaRegistry, TableStoreError,
};

/// A request an adapter can satisfy with a primary-key read plus explicit includes.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadModelLoadRequest {
    pub schema: TableSchema,
    pub key: RowKey,
    pub includes: Vec<String>,
}

/// Rows loaded for one requested relationship include.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadModelIncludeRows {
    pub relationship: RelationshipDef,
    pub target_schema: TableSchema,
    pub rows: Vec<Versioned<RowValues>>,
}

/// Untyped graph loaded by a relational read-model adapter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadModelLoadGraph {
    pub root: Option<Versioned<RowValues>>,
    pub includes: BTreeMap<String, ReadModelIncludeRows>,
}

/// Builder for one explicit primary-key read-model load over the async store traits.
pub struct ReadModelLoadBuilder<'workspace, 'store, S, M>
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
{
    pub(super) unit: &'workspace mut ReadModelWorkspace<'store, S>,
    pub(super) key: RowKey,
    pub(super) includes: Vec<String>,
    pub(super) _marker: PhantomData<M>,
}

impl<'workspace, 'store, S, M> ReadModelLoadBuilder<'workspace, 'store, S, M>
where
    S: ReadModelWritePlanStore + RelationalReadModelQueryStore,
    M: RelationalReadModel + RelationalReadModelIncludes,
{
    pub fn include(mut self, relationship: impl Into<String>) -> Self {
        self.includes.push(relationship.into());
        self
    }

    pub async fn one(self) -> Result<Option<Versioned<M>>, TableStoreError> {
        let request = self
            .unit
            .writes
            .load_with::<M, _, _>(self.key, self.includes)?;
        let graph = self.unit.store.load_graph(request.clone()).await?;
        let Some(root) = graph.root else {
            return Ok(None);
        };

        let mut model = M::from_row(root.data.clone())?;
        for (include_name, include_rows) in &graph.includes {
            let rows = include_rows
                .rows
                .iter()
                .map(|row| row.data.clone())
                .collect::<Vec<_>>();
            model.hydrate_include(include_name, rows)?;
        }

        self.unit.track_graph::<M>(root.clone(), graph.includes)?;
        Ok(Some(Versioned {
            data: model,
            version: root.version,
        }))
    }
}

impl ReadModelLoadRequest {
    /// Resolve and validate all includes before fetching any rows. Stores
    /// provide their existing diagnostic for unsupported many-to-many joins.
    pub(crate) fn resolve_includes(
        &self,
        registry: &TableSchemaRegistry,
        unsupported_join: impl FnOnce(&str) -> String,
    ) -> Result<Vec<ReadModelIncludeRows>, TableStoreError> {
        let Some(root_schema) = registry.schema_for_model(&self.schema.model_name) else {
            if self.includes.is_empty() {
                return Ok(Vec::new());
            }
            return Err(TableStoreError::Metadata(format!(
                "read model `{}` is not registered for relationship includes",
                self.schema.model_name
            )));
        };
        if root_schema != &self.schema {
            return Err(TableStoreError::Metadata(format!(
                "read model `{}` load request does not match registered schema",
                self.schema.model_name
            )));
        }

        let mut includes = Vec::with_capacity(self.includes.len());
        for include_name in &self.includes {
            let relationship = root_schema
                .relationships
                .iter()
                .find(|relationship| relationship.field_name == *include_name)
                .ok_or_else(|| {
                    TableStoreError::Metadata(format!(
                        "read model `{}` has no relationship `{}`",
                        root_schema.model_name, include_name
                    ))
                })?;
            if matches!(relationship.kind, RelationshipKind::ManyToMany) {
                return Err(TableStoreError::Metadata(unsupported_join(
                    &relationship.field_name,
                )));
            }
            let target_schema = registry
                .schema_for_model(&relationship.target_model)
                .ok_or_else(|| {
                    TableStoreError::Metadata(format!(
                        "read model `{}` relationship `{}` targets unregistered model `{}`",
                        root_schema.model_name, relationship.field_name, relationship.target_model
                    ))
                })?;

            includes.push(ReadModelIncludeRows {
                rows: Vec::new(),
                relationship: relationship.clone(),
                target_schema: target_schema.clone(),
            });
        }

        Ok(includes)
    }
}

impl ReadModelIncludeRows {
    /// The column in the target table and the value to match from the root.
    pub(crate) fn join_filter<'r>(
        &self,
        root: &TableSchema,
        row: &'r RowValues,
    ) -> Result<(String, &'r RowValue), TableStoreError> {
        let (source, target) = match self.relationship.kind {
            RelationshipKind::HasMany => {
                let (foreign, primary) =
                    has_many_join_columns(root, &self.relationship, &self.target_schema)?;
                (primary, foreign)
            }
            RelationshipKind::BelongsTo => {
                belongs_to_join_columns(root, &self.relationship, &self.target_schema)?
            }
            RelationshipKind::ManyToMany => {
                return Err(TableStoreError::Metadata(format!(
                    "many-to-many relationship `{}` includes are not supported yet",
                    self.relationship.field_name
                )))
            }
        };
        let value = row.get(&source).ok_or_else(|| {
            TableStoreError::Metadata(format!(
                "read model `{}` root row is missing relationship key `{}`",
                root.model_name, source
            ))
        })?;
        Ok((target, value))
    }
}
