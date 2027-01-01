//! Reads that execute as one statement each get what they get alone: under
//! random row policies, claims, filters, orders and pages over every column
//! type, and with the rows each result holds.
//!
//! `LIVE_JOINED_SEEDS` sets how many random surfaces are tried.

use std::collections::{BTreeMap, HashMap};

use async_graphql::Name;

use super::*;
use crate::graphql::compile::{compile_query, RootKind, SelectionNode};
use crate::graphql::execute::{execute_plan, execute_plans};

fn object(fields: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(name, value)| (Name::new(name), value))
            .collect(),
    )
}

fn operand_value(rng: &mut Rng, column_type: &ColumnType) -> Value {
    match column_type {
        ColumnType::Text => Value::from(rng.pick(TEXTS)),
        ColumnType::Timestamp => Value::from(rng.pick(TIMES)),
        ColumnType::Integer | ColumnType::UnsignedInteger => match rng.below(2) {
            0 => Value::from(rng.pick(INTEGERS)),
            // A big integer is spelled as text as well.
            _ => Value::from(rng.pick(INTEGERS).to_string()),
        },
        // One value as an integer, the next as a float.
        ColumnType::Float if rng.below(2) == 0 => Value::from(rng.pick(&[-1, 0, 1])),
        ColumnType::Float => Value::from(rng.pick(FLOATS)),
        ColumnType::Boolean => Value::from(rng.below(2) == 0),
        ColumnType::Bytes => Value::from(rng.pick(&["", "AA==", "/wA="])),
        ColumnType::Json => Value::from_json(rng.pick(&[
            json!(1),
            json!("text"),
            json!([]),
            json!({ "$1": "'$2'" }),
        ]))
        .unwrap(),
        ColumnType::Unsupported(_) => unreachable!("no such column"),
    }
}

/// `where`, whose form comes from `form` and whose values from `rng`.
fn client_where(form: &mut Rng, rng: &mut Rng, depth: usize, postgres: bool) -> Value {
    if depth > 0 && form.below(2) == 0 {
        let count = 1 + form.below(3);
        let parts: Vec<_> = (0..count)
            .map(|_| client_where(form, rng, depth - 1, postgres))
            .collect();
        return match form.below(3) {
            0 => object([("_and".to_string(), Value::List(parts))]),
            1 => object([("_or".to_string(), Value::List(parts))]),
            _ => object([("_not".to_string(), parts.into_iter().next().unwrap())]),
        };
    }
    let (column, column_type) = form.pick(COLUMNS);
    // SQLite stores JSON as text, and compares it so.
    let comparison = match (form.below(8), &column_type) {
        (0, _) => ("_is_null", Value::from(form.below(2) == 0)),
        (1 | 2, _) => {
            let count = 1 + form.below(3);
            let values = (0..count).map(|_| operand_value(rng, &column_type));
            (form.pick(&["_in", "_nin"]), Value::List(values.collect()))
        }
        (3, ColumnType::Text) => (
            form.pick(&["_like", "_ilike"]),
            Value::from(rng.pick(&["a%", "%n", "_nn", "%", "$1", "'"])),
        ),
        (4, ColumnType::Text) => ("_icontains", Value::from(rng.pick(TEXTS))),
        (3, ColumnType::Json) if postgres => {
            ("_has_key", Value::from(rng.pick(&["a", "$1", "text"])))
        }
        (4, ColumnType::Json) if postgres => ("_contains", operand_value(rng, &column_type)),
        (_, ColumnType::Boolean | ColumnType::Bytes | ColumnType::Json) => (
            form.pick(&["_eq", "_neq"]),
            operand_value(rng, &column_type),
        ),
        _ => (
            form.pick(&["_eq", "_neq", "_gt", "_gte", "_lt", "_lte"]),
            operand_value(rng, &column_type),
        ),
    };
    let comparison = object([(comparison.0.to_string(), comparison.1)]);
    object([(column.to_string(), comparison)])
}

fn field(name: &str) -> SelectionNode {
    SelectionNode {
        response_key: name.to_string(),
        field_name: name.to_string(),
        args: BTreeMap::new(),
        children: Vec::new(),
    }
}

/// A page of `wide`, whose form comes from `form` and whose values from `rng`.
fn selection(form: &mut Rng, rng: &mut Rng, postgres: bool) -> SelectionNode {
    let mut children = Vec::new();
    for (index, (column, _)) in COLUMNS.iter().enumerate() {
        if form.below(2) == 0 {
            children.push(SelectionNode {
                response_key: format!("alias{index}"),
                ..field(column)
            });
        }
    }
    if children.is_empty() {
        children.push(field("body"));
    }
    let mut args = BTreeMap::new();
    if form.below(4) > 0 {
        args.insert("where".into(), client_where(form, rng, 2, postgres));
    }
    if form.below(2) == 0 {
        let (column, _) = form.pick(COLUMNS);
        let direction = form.pick(&["asc", "desc", "asc_nulls_last"]);
        let order = object([(column.to_string(), Value::Enum(Name::new(direction)))]);
        args.insert("order_by".into(), Value::List(vec![order]));
    }
    args.insert("limit".into(), Value::from(rng.pick(&[0, 1, 2, 100])));
    // The statement of a page that skips rows also lists those.
    let offsets = form.pick(&[[0, 0], [1, 5]]);
    args.insert("offset".into(), Value::from(rng.pick(&offsets)));
    SelectionNode {
        args,
        children,
        ..field("wide")
    }
}

/// How many reads executed with others, and how many of their answers differ
/// from the one before them, which shows that a mix-up would be seen.
#[derive(Default, Debug)]
struct Seen {
    joined: usize,
    distinct: usize,
    refused: usize,
}

async fn joined_as_alone(
    seed: u64,
    store: &impl ReadModelWritePlanStore,
    engine: impl FnOnce(Vec<Option<FilterExpr>>) -> GraphqlEngine,
    values: Values,
    seen: &mut Seen,
) {
    let mut rng = Rng::new(seed);
    let policies: Vec<_> = (0..4)
        .map(|role| (role > 0).then(|| policy(&mut rng, 3)))
        .collect();
    let engine = engine(policies.clone());
    let mut rows = Rows::new();
    for _ in 0..30 {
        let plan = TableWritePlan::new(vec![mutation(&mut rng, &mut rows, values)]);
        store.commit_write_plan(plan).await.unwrap();
    }
    for form in 0..12 {
        let role = rng.below(policies.len());
        let mut by_statement = HashMap::<Arc<str>, Vec<Arc<SqlPlan>>>::new();
        for _ in 0..32 {
            let session = wide_session(&mut rng, role);
            let mut form = Rng::new(seed * 1_000 + form);
            let selection = selection(&mut form, &mut rng, values.postgres);
            let role = format!("role{role}");
            let kind = RootKind::Live;
            let plan = compile_query(&engine.inner, &session, &role, "Wide", kind, &selection);
            let Ok(QueryPlan::Sql(plan)) = plan else {
                panic!("seed {seed}: {selection:?} does not compile");
            };
            let same = by_statement.entry(Arc::clone(&plan.sql)).or_default();
            same.push(plan);
        }
        assert_eq!(by_statement.len(), 1, "one form is one statement");
        for plans in by_statement.into_values() {
            let inner = &engine.inner;
            let mut alone = Vec::new();
            for plan in &plans {
                alone.push(execute_plan(inner, &inner.pool, true, plan, None).await);
            }
            for count in [2, 8, 32] {
                let plans: Vec<&SqlPlan> = plans[..count].iter().map(|plan| &**plan).collect();
                let joined = execute_plans(inner, &inner.pool, true, &plans, None).await;
                let joined = match joined {
                    Ok((joined, _)) => joined,
                    // Then each is refused alone, whatever its values.
                    Err(error) => {
                        let fails = alone[..count].iter().any(Result::is_err);
                        assert!(
                            fails,
                            "seed {seed}: only together: {error}\n{}",
                            plans[0].sql
                        );
                        seen.refused += count;
                        continue;
                    }
                };
                assert_eq!(joined.len(), count);
                let mut before = None;
                for (index, (joined, alone)) in joined.iter().zip(&alone).enumerate() {
                    let alone = alone.as_ref().unwrap_or_else(|error| {
                        panic!("seed {seed}: only alone: {error}\n{}", plans[0].sql)
                    });
                    assert_eq!(
                        (&joined.value, format!("{:?}", joined.held)),
                        (&alone.value, format!("{:?}", alone.held)),
                        "seed {seed}: {index} of {count}\n{:?}\n{}",
                        plans[index].binds,
                        plans[index].sql,
                    );
                    seen.joined += 1;
                    seen.distinct +=
                        usize::from(before.replace(&alone.value) != Some(&alone.value));
                }
            }
        }
    }
}

fn joined_seeds() -> u64 {
    std::env::var("LIVE_JOINED_SEEDS")
        .map(|seeds| seeds.parse().unwrap())
        .unwrap_or(8)
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn joined_as_alone_on_sqlite() {
    let mut seen = Seen::default();
    for seed in 0..joined_seeds() {
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        let engine =
            |policies| wide_engine(store.pool().clone(), store.read_model_changes(), policies);
        joined_as_alone(seed, &store, engine, Values { postgres: false }, &mut seen).await;
    }
    eprintln!("{seen:?}");
    assert!(seen.distinct > 100 && seen.joined > 1_000, "{seen:?}");
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn joined_as_alone_on_postgres() {
    let mut seen = Seen::default();
    for seed in 0..joined_seeds() {
        let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
            "DISTRIBUTED_TEST_POSTGRES_URL",
            "joined live reads",
            "live_joined",
        )
        .await
        else {
            return;
        };
        let store = crate::PostgresRepository::connect_and_migrate(&url)
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        let engine =
            |policies| wide_engine(store.pool().clone(), store.read_model_changes(), policies);
        joined_as_alone(seed, &store, engine, Values { postgres: true }, &mut seen).await;
        store.pool().close().await;
    }
    eprintln!("{seen:?}");
    assert!(seen.distinct > 100 && seen.joined > 1_000, "{seen:?}");
}
