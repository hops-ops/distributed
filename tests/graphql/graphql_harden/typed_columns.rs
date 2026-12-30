//! What a column's type decides, on both dialects: how its value is shown on
//! every read path, and that a value compares the same alone and in a list.
//! `json_columns` holds the cases of `Json` values.

use std::sync::LazyLock;

use async_graphql::{Request, ServerError};
use distributed::graphql::{
    claim, col, read, CmpOp, FilterExpr, GraphqlEngine, IdentityConfig, LitValue,
};
use distributed::microsvc::Session;
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::{
    ColumnType, ExpectedVersion, ReadModelCatalog, RelationshipDef, RelationshipKind, RowValue,
    RowWriteMode, TableMutation, TableRowMutation, TableSchema, TableWritePlan,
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

/// `rows` in a table of their own, read by one role per policy.
async fn engine(db: &Db, rows: &[Typed], policies: &[(String, FilterExpr)]) -> GraphqlEngine {
    db.create_tables([&*SCHEMA]).await;
    let write = |row: &Typed| {
        let mut values = row.to_row().expect("a row");
        // `to_row` makes a string of a JSON string, which is stored as such.
        if let Some(doc) = &row.doc {
            values.insert("doc", RowValue::Json(doc.clone()));
        }
        TableMutation::UpsertRow(TableRowMutation {
            schema: &SCHEMA,
            key: row.primary_key().expect("a key"),
            values,
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Insert,
        })
    };
    let plan = TableWritePlan::new(rows.iter().map(write).collect());
    with_repository!(db, repository => repository.commit_write_plan(plan).await)
        .expect("the rows are valid");

    let mut roles = vec!["user"];
    roles.extend(policies.iter().map(|(role, _)| role.as_str()));
    let catalog = ReadModelCatalog::new("typed-columns").table_schema(SCHEMA.clone());
    let mut engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .unwrap()
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .change_stream(db.read_model_changes())
        .permission::<Typed>("user", read().all_columns().aggregations());
    for (role, policy) in policies {
        engine = engine.permission::<Typed>(role, read().all_columns().rows(policy.clone()));
    }
    engine.build().unwrap()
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
    let engine = engine(&db, &rows, &[]).await;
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

/// Three rows that differ in every column, and per column the value of the
/// first: as a GraphQL literal, a policy literal and a claim, where the type
/// has one.
type Case = (
    &'static str,
    &'static str,
    Option<LitValue>,
    Option<&'static str>,
);

fn rows_and_values() -> ([Typed; 3], Vec<Case>) {
    let one = Typed {
        id: "one".into(),
        flag: Some(true),
        count: Some(1),
        size: Some(1),
        score: Some(1.5),
        label: Some("1".into()),
        at: Some("2026-01-01T00:00:00Z".into()),
        doc: Some(json!({ "n": 1 })),
        blob: Some(vec![1]),
        ..Typed::default()
    };
    let two = Typed {
        id: "two".into(),
        flag: Some(false),
        count: Some(2),
        size: Some(2),
        score: Some(2.5),
        label: Some("2".into()),
        at: Some("2026-01-02T00:00:00Z".into()),
        doc: Some(json!({ "n": 2 })),
        blob: Some(vec![2]),
        ..Typed::default()
    };
    let nulls = Typed {
        id: "nulls".into(),
        ..Typed::default()
    };
    let text = |text: &str| Some(LitValue::String(text.into()));
    let at = "2026-01-01T00:00:00Z";
    let values = vec![
        ("id", r#""one""#, text("one"), Some("one")),
        ("flag", "true", Some(LitValue::Bool(true)), Some("true")),
        ("count", "1", Some(LitValue::I64(1)), Some("1")),
        ("size", "1", Some(LitValue::I64(1)), Some("1")),
        ("score", "1.5", Some(LitValue::F64(1.5)), Some("1.5")),
        ("label", r#""1""#, text("1"), Some("1")),
        ("at", r#""2026-01-01T00:00:00Z""#, text(at), Some(at)),
        (
            "doc",
            "{ n: 1 }",
            Some(LitValue::Json(json!({ "n": 1 }))),
            None,
        ),
        ("blob", r#""AQ==""#, None, None),
    ];
    ([one, two, nulls], values)
}

/// The first row is the value's, the second another's, and NULL is neither;
/// no row has a NULL key.
fn expected(column: &str, negated: bool) -> Value {
    match (negated, column) {
        (false, _) => json!([{ "id": "one" }]),
        (true, "id") => json!([{ "id": "nulls" }, { "id": "two" }]),
        (true, _) => json!([{ "id": "two" }]),
    }
}

async fn rows_shown(
    engine: &GraphqlEngine,
    session: &Session,
    query: &str,
) -> Result<Value, Vec<ServerError>> {
    let response = engine.execute(session, Request::new(query)).await;
    let data = response.into_result()?.data.into_json().unwrap();
    Ok(data["typed"].clone())
}

pub async fn a_client_compares_a_value_alone_and_in_a_list_alike(db: Db) {
    let (rows, values) = rows_and_values();
    let engine = engine(&db, &rows, &[]).await;
    let mut wrong = Vec::new();
    for (column, value, _, _) in values {
        for (comparison, negated) in [
            (format!("_eq: {value}"), false),
            (format!("_in: [{value}]"), false),
            (format!("_in: [{value}, {value}]"), false),
            (format!("_neq: {value}"), true),
            (format!("_nin: [{value}]"), true),
        ] {
            let query = format!("{{ typed(where: {{ {column}: {{ {comparison} }} }}) {{ id }} }}");
            let shown = rows_shown(&engine, &session("user", "u"), &query).await;
            if shown != Ok(expected(column, negated)) {
                wrong.push(format!("{query}: {shown:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

pub async fn a_policy_compares_a_value_alone_and_in_a_list_alike(db: Db) {
    let (rows, values) = rows_and_values();
    let mut cases = Vec::new();
    for (column, _, literal, claimed) in values {
        let mut add = |policy: FilterExpr, negated| {
            let role = format!("role{}", cases.len());
            cases.push((column, claimed, negated, (role, policy)));
        };
        if let Some(literal) = literal {
            add(col(column).eq(literal.clone()), false);
            add(col(column).is_in([literal.clone()]), false);
            add(col(column).neq(literal.clone()), true);
            add(col(column).not_in([literal]), true);
        }
        if claimed.is_some() {
            add(col(column).eq(claim("x-value")), false);
            add(col(column).is_in([claim("x-value")]), false);
            add(col(column).neq(claim("x-value")), true);
            add(col(column).not_in([claim("x-value")]), true);
        }
    }
    let policies: Vec<_> = cases.iter().map(|(.., policy)| policy.clone()).collect();
    let engine = engine(&db, &rows, &policies).await;
    let mut wrong = Vec::new();
    for (column, claimed, negated, (role, policy)) in cases {
        let mut session = session(&role, "u");
        if let Some(claimed) = claimed {
            session.set("x-value", claimed);
        }
        let shown = rows_shown(&engine, &session, "{ typed { id } }").await;
        if shown != Ok(expected(column, negated)) {
            wrong.push(format!("{policy:?}: {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The operators only Postgres has: each takes an operand of its own type.
pub async fn a_json_column_is_asked_for_its_content(db: Db) {
    if !db.is_postgres() {
        return;
    }
    let (rows, _) = rows_and_values();
    let one = LitValue::Json(json!({ "n": 1 }));
    let policies = [
        FilterExpr::Cmp {
            column: "doc".into(),
            op: CmpOp::HasKey,
            rhs: LitValue::String("n".into()).into(),
        },
        FilterExpr::Cmp {
            column: "doc".into(),
            op: CmpOp::Contains,
            rhs: one.clone().into(),
        },
        FilterExpr::Cmp {
            column: "doc".into(),
            op: CmpOp::ContainedIn,
            rhs: one.into(),
        },
    ];
    let comparisons = [
        "_has_key: \"n\"",
        "_contains: { n: 1 }",
        "_contained_in: { n: 1 }",
    ];
    let expected = [
        json!([{ "id": "one" }, { "id": "two" }]),
        json!([{ "id": "one" }]),
        json!([{ "id": "one" }]),
    ];
    let roles: Vec<_> = (0..).map(|n| format!("role{n}")).zip(policies).collect();
    let engine = engine(&db, &rows, &roles).await;
    let mut wrong = Vec::new();
    for ((comparison, (role, _)), expected) in comparisons.iter().zip(&roles).zip(expected) {
        let query = format!("{{ typed(where: {{ doc: {{ {comparison} }} }}) {{ id }} }}");
        for (role, query) in [("user", query.as_str()), (role, "{ typed { id } }")] {
            let shown = rows_shown(&engine, &session(role, "u"), query).await;
            if shown.as_ref() != Ok(&expected) {
                wrong.push(format!("{role} {comparison}: {shown:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A string, a number or a boolean is a whole JSON document, too.
pub async fn a_json_scalar_compares_as_json(db: Db) {
    let documents = [
        ("text", json!("1")),
        ("number", json!(1)),
        ("flag", json!(true)),
    ];
    let rows = documents.clone().map(|(id, document)| Typed {
        id: id.into(),
        doc: Some(document),
        ..Typed::default()
    });
    let engine = engine(&db, &rows, &[]).await;
    for (id, document) in documents {
        for comparison in [format!("_eq: {document}"), format!("_in: [{document}]")] {
            let query = format!("{{ typed(where: {{ doc: {{ {comparison} }} }}) {{ id }} }}");
            let data = exec_json(&engine, &session("user", "u"), &query).await;
            assert_eq!(data["typed"], json!([{ "id": id }]), "{query}");
        }
    }
}

/// A row found by a key that is a timestamp.
pub async fn a_timestamp_key_finds_its_row(db: Db) {
    static BY_TIME: LazyLock<TableSchema> = LazyLock::new(|| {
        let mut schema = SCHEMA.clone();
        schema.relationships.clear();
        schema.primary_key.columns = vec!["at".into()];
        for column in &mut schema.columns {
            column.primary_key = column.column_name == "at";
            column.nullable &= !column.primary_key;
        }
        schema
    });
    db.create_tables([&*BY_TIME]).await;
    db.execute("INSERT INTO typed (id, at) VALUES ('one', '2026-01-01T00:00:00Z')")
        .await;
    let catalog = ReadModelCatalog::new("typed-columns").table_schema(BY_TIME.clone());
    let engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .unwrap()
        .identity(IdentityConfig::dev_headers())
        .roles(&["user"])
        .grant_all("user")
        .build()
        .unwrap();
    let query = r#"{ typed_by_pk(at: "2026-01-01T00:00:00Z") { id } }"#;
    let data = exec_json(&engine, &session("user", "u"), query).await;
    assert_eq!(data, json!({ "typed_by_pk": { "id": "one" } }));
}
