//! What a column's type decides, on both dialects: how its value is shown on
//! every read path. `json_columns` holds the cases of `Json` values.

use std::sync::LazyLock;

use async_graphql::Request;
use distributed::graphql::{read, GraphqlEngine, IdentityConfig};
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::{
    ColumnType, ExpectedVersion, ReadModelCatalog, RelationshipDef, RelationshipKind, RowWriteMode,
    TableMutation, TableRowMutation, TableSchema, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use common::graphql::{exec_json, session, Db};
use common::with_repository;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("typed")]
struct Typed {
    #[id("id")]
    id: String,
    parent_id: Option<String>,
    flag: Option<bool>,
    count: Option<i64>,
    size: Option<u64>,
    score: Option<f64>,
    label: Option<String>,
    at: Option<String>,
    doc: Option<Value>,
    blob: Option<Vec<u8>>,
}

/// `Typed` with its `at` a timestamp, which no Rust field type stands for,
/// and its rows related to each other.
static SCHEMA: LazyLock<TableSchema> = LazyLock::new(|| {
    let mut schema = Typed::schema().clone();
    for column in &mut schema.columns {
        if column.column_name == "at" {
            column.column_type = ColumnType::Timestamp;
        }
    }
    let related = |field: &str, kind| RelationshipDef {
        references: None,
        field_name: field.into(),
        kind,
        target_model: "Typed".into(),
        foreign_key: Some("parent_id".into()),
        through: None,
        target_foreign_key: None,
    };
    schema.relationships = vec![
        related("children", RelationshipKind::HasMany),
        related("parent", RelationshipKind::BelongsTo),
    ];
    schema
});

/// `rows` in a table of their own.
async fn engine(db: &Db, rows: &[Typed]) -> GraphqlEngine {
    db.create_tables([&*SCHEMA]).await;
    let write = |row: &Typed| {
        TableMutation::UpsertRow(TableRowMutation {
            schema: &SCHEMA,
            key: row.primary_key().expect("a key"),
            values: row.to_row().expect("a row"),
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Insert,
        })
    };
    let plan = TableWritePlan::new(rows.iter().map(write).collect());
    with_repository!(db, repository => repository.commit_write_plan(plan).await)
        .expect("the rows are valid");

    let catalog = ReadModelCatalog::new("typed-columns").table_schema(SCHEMA.clone());
    GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .unwrap()
        .identity(IdentityConfig::dev_headers())
        .roles(&["user"])
        .change_stream(db.read_model_changes())
        .permission::<Typed>("user", read().all_columns().aggregations())
        .build()
        .unwrap()
}

pub async fn a_value_is_shown_by_its_type_on_every_read_path(db: Db) {
    // Long enough for an encoder that breaks lines to break one.
    let long = vec![0xfb; 100];
    let base64 = format!("{}+w==", "+/v7".repeat(33));
    let cases = [
        (Some(true), Some(vec![0, 255]), json!([true, "AP8="])),
        (Some(false), Some(Vec::new()), json!([false, ""])),
        (None, None, json!([null, null])),
        (None, Some(long), json!([null, base64])),
    ];
    let mut rows = Vec::new();
    for (n, (flag, blob, _)) in cases.iter().enumerate() {
        for parent in [None, Some(format!("r{n}"))] {
            rows.push(Typed {
                id: parent.as_ref().map_or(format!("r{n}"), |r| format!("{r}c")),
                parent_id: parent,
                flag: *flag,
                blob: blob.clone(),
                ..Typed::default()
            });
        }
    }
    let engine = engine(&db, &rows).await;
    let user = session("user", "u");

    for (n, (_, _, expected)) in cases.iter().enumerate() {
        let shown = "{ yes: flag blob }";
        let only = format!(r#"(where: {{ id: {{ _eq: "r{n}" }} }})"#);
        let one = format!(r#"typed_by_pk(id: "r{n}")"#);
        let paths = [
            (format!("typed{only} {shown}"), "/typed/0"),
            (format!("{one} {shown}"), "/typed_by_pk"),
            (
                format!("typed_aggregate{only} {{ nodes {shown} }}"),
                "/typed_aggregate/nodes/0",
            ),
            (
                format!("{one} {{ children {shown} }}"),
                "/typed_by_pk/children/0",
            ),
            (
                format!("{one} {{ children {{ parent {shown} }} }}"),
                "/typed_by_pk/children/0/parent",
            ),
            (
                format!("{one} {{ children_aggregate {{ nodes {shown} }} }}"),
                "/typed_by_pk/children_aggregate/nodes/0",
            ),
        ];
        let check = |data: Value, path: &str| {
            let row = data
                .pointer(path)
                .unwrap_or_else(|| panic!("{path}: {data}"));
            assert_eq!(json!([row["yes"], row["blob"]]), *expected, "{path}");
        };
        for (field, path) in &paths {
            check(
                exec_json(&engine, &user, &format!("{{ {field} }}")).await,
                path,
            );
        }
        let (list, path) = &paths[0];
        let request = Request::new(format!("subscription {{ {list} }}"));
        let frame = engine.execute_stream(&user, request).next().await;
        let frame = frame.expect("a first frame");
        assert!(frame.errors.is_empty(), "{:?}", frame.errors);
        check(frame.data.into_json().unwrap(), path);
    }
}
