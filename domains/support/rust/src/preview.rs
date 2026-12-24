//! Export compiled catalog and projection metadata for a local package preview.

use distributed::graphql::ReadModels;
use distributed::projection::lower::ProjectionDescriptor;
use distributed::table::{table_schema_statements, TableSqlDialect};
use serde_json::{json, Value};

/// Package-relative source and mutation files for a compiled projector.
pub struct ProjectionSource {
    pub descriptor: ProjectionDescriptor,
    pub source: &'static str,
    pub mutations: &'static [&'static str],
}

/// Describe the same model catalog consumed by hosts and reference client builds.
pub fn describe(
    models: ReadModels,
    model_source: &str,
    projections: &[ProjectionSource],
) -> Result<Value, Box<dyn std::error::Error>> {
    let catalog = models.catalog();
    let mut definitions = Vec::new();
    for projection in projections {
        let program = projection.descriptor.program()?;
        let triggers = program
            .arms()
            .iter()
            .map(|arm| {
                let operations = arm.operations().iter().map(|operation| {
                    json!({ "kind": operation.kind(), "model": operation.target().model() })
                }).collect::<Vec<_>>();
                json!({
                    "name": arm.selector().event_name(),
                    "version": arm.selector().event_version(),
                    "operations": operations
                })
            })
            .collect::<Vec<Value>>();
        definitions.push(json!({
            "name": projection.descriptor.name(),
            "version": projection.descriptor.version(),
            "active": false,
            "ordering": program.source_ordering(),
            "outputs": projection.descriptor.output_inventory()?.models.iter().map(|model| {
                json!({ "model": model.model, "table": model.storage })
            }).collect::<Vec<_>>(),
            "triggers": triggers,
            "source": projection.source,
            "mutations": projection.mutations,
        }));
    }
    let ddl = table_schema_statements(&catalog.table_registry()?, TableSqlDialect::Sqlite)?;
    Ok(json!({
        "readModels": catalog.tables,
        "readModelSource": model_source,
        "projections": definitions,
        "database": { "dialect": "SQLite", "ddl": ddl }
    }))
}
