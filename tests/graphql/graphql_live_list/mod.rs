//! The list rules (`distributed::graphql::live_list`) against the database.
//!
//! Each seed makes a table, lists of it with a row policy, an order and a page
//! each, and a stream of commits. A list is asked for once. From then on the
//! rules keep it from the changes that the commits publish, and after every
//! commit it is compared with what the engine's own SQL returns. The rules may
//! say that they do not know; the list is then asked for again. A list that is
//! not the database's fails the seed, whichever change went wrong.
//!
//! Run one seed again, or many new ones:
//!
//! ```text
//! LIST_RULES_SEED=7 cargo test --features graphql,sqlite --test graphql graphql_live_list::
//! LIST_RULES_SEEDS=500 cargo test --features graphql,sqlite --test graphql graphql_live_list::
//! ```
//!
//! With `--features graphql,sqlite,postgres` and `DATABASE_URL` the same seeds
//! also run on Postgres.

mod databases;
mod generate;
mod review;

use std::collections::BTreeMap;
use std::time::Duration;

use async_graphql::Request;
use common::graphql::{session, Db};
use common::with_repository;
use distributed::graphql::live_list::{Edit, LiveList};
use distributed::graphql::{
    read, CmpOp, FilterExpr, GraphqlEngine, IdentityConfig, LitValue, Operand, Truth,
};
use distributed::read_model::{ReadModel, ReadModelChange, RowChange};
use distributed::table::{
    ColumnType, ReadModelCatalog, RowKey, RowValue, RowValues, TableMutation, TableSchema,
    TableSqlDialect, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;
use futures_util::future::join_all;
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use tokio::sync::broadcast::Receiver;
use tokio::sync::Mutex;

use crate::graphql_live_oracle::Rng;
use generate::Shape;

/// The seeds every run checks.
const SEEDS: std::ops::RangeInclusive<u64> = 1..=16;
/// Seeds in flight, each with a database of its own.
const PARALLEL: usize = 4;
/// Lists per seed, and commits.
const LISTS: usize = 8;
const COMMITS: usize = 40;

const TABLE: &str = "listed";

/// Every commit to `db` from here on, each with its rows. It must be the
/// first to listen, and listen for as long as commits are read from it.
///
/// A database that others can write is first read up to now, which its feed
/// says with an empty change. A commit made before that is heard of in no
/// other way, so the first commit waits for it.
async fn following(db: &Db) -> Receiver<ReadModelChange> {
    let mut changes = db.read_model_changes();
    // The SQLite of these tests is in memory, which nobody follows.
    if db.is_postgres() {
        let start = changes.recv().await.expect("the feed is followed");
        assert_eq!(start, ReadModelChange::default());
    }
    changes
}
/// Whose claim the row policies compare.
const USER: &str = "a";
/// A page without a `limit`, and without one in the role's grant.
const DEFAULT_LIMIT: usize = 100;

/// Names the model. Its columns are what the seed's schema says.
#[derive(Clone, Debug, Serialize, Deserialize, ReadModel)]
#[table("listed")]
struct Listed {
    #[id("id")]
    id: String,
}

type Place = Vec<RowValue>;

/// One engine whose role `list<n>` reads the rows of the list `n`.
struct Table<'a> {
    db: &'a Db,
    schema: &'static TableSchema,
    shapes: Vec<Shape>,
    engine: GraphqlEngine,
    changes: Mutex<Receiver<ReadModelChange>>,
}

impl<'a> Table<'a> {
    async fn new(db: &'a Db, schema: &'static TableSchema, shapes: Vec<Shape>) -> Self {
        let changes = Mutex::new(following(db).await);
        db.create_tables([schema]).await;
        let catalog = ReadModelCatalog::new("list-rules").table_schema(schema.clone());
        let roles: Vec<String> = (0..shapes.len()).map(|n| format!("list{n}")).collect();
        let roles: Vec<&str> = roles.iter().map(String::as_str).collect();
        let mut engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
            .expect("the generated catalog is valid")
            .identity(IdentityConfig::dev_headers())
            // This test is about what a list holds, not how soon a loaded
            // machine sends it.
            .statement_timeout(Duration::from_secs(60))
            .roles(&roles);
        for (role, shape) in roles.iter().zip(&shapes) {
            let permission = read().all_columns().rows(shape.policy.clone());
            engine = engine.permission::<Listed>(role, permission);
        }
        Self {
            db,
            schema,
            shapes,
            engine: engine.build().expect("the generated engine is valid"),
            changes,
        }
    }

    fn list(&self, n: usize, limit: usize) -> Option<LiveList> {
        let dialect = match self.db.is_postgres() {
            true => TableSqlDialect::Postgres,
            false => TableSqlDialect::Sqlite,
        };
        let Shape {
            policy,
            order_by,
            offset,
            ..
        } = &self.shapes[n];
        let order_by: Vec<_> = order_by.iter().map(|(c, d)| (c.as_str(), *d)).collect();
        LiveList::new(self.schema, dialect, policy, &order_by, limit, *offset)
    }

    fn lists(&self) -> Vec<Option<LiveList>> {
        let shapes = self.shapes.iter().enumerate();
        shapes
            .map(|(n, shape)| self.list(n, shape.limit.unwrap_or(DEFAULT_LIMIT)))
            .collect()
    }

    /// Commit, and return what the commit published.
    async fn commit(&self, mutations: Vec<TableMutation>) -> Vec<RowChange> {
        let mut changes = self.changes.lock().await;
        let plan = TableWritePlan::new(mutations);
        with_repository!(self.db, repository => repository.commit_write_plan(plan).await)
            .expect("a commit");
        let mut change = changes.recv().await.expect("the commit is published");
        change.rows.remove(TABLE).expect("with its rows")
    }

    /// What the database returns for the list `n`: the whole of its page, or
    /// the first row behind a cursor.
    async fn ask(&self, n: usize, next: Option<&FilterExpr>) -> Vec<Json> {
        let shape = &self.shapes[n];
        let entries = shape.order_by.iter();
        let entries: Vec<_> = entries.map(|(c, d)| format!("{{ {c}: {d} }}")).collect();
        let mut arguments = format!("order_by: [{}]", entries.join(", "));
        if let Some(next) = next {
            arguments += &format!(", limit: 1, where: {}", graphql(next));
        } else {
            if let Some(limit) = shape.limit {
                arguments += &format!(", limit: {limit}");
            }
            if shape.offset > 0 {
                arguments += &format!(", offset: {}", shape.offset);
            }
        }
        let key = self.schema.primary_key.columns.iter();
        let ordered = shape.order_by.iter().map(|(column, _)| column);
        let columns: Vec<_> = key.chain(ordered).map(String::as_str).collect();
        let columns = columns.join(" ");
        let document = format!("{{ {TABLE}({arguments}) {{ {columns} }} }}");
        let session = session(&format!("list{n}"), USER);
        let response = self.engine.execute(&session, Request::new(&document)).await;
        assert!(
            response.errors.is_empty(),
            "{document}: {response:?}\n{shape:?}"
        );
        let mut data = response.data.into_json().expect("JSON");
        match data[TABLE].take() {
            Json::Array(rows) => rows,
            other => panic!("{document}: {other}"),
        }
    }

    /// The rows of every list, as the database has them now. `None` for a list
    /// with a row that has no place.
    async fn places(&self, lists: &[Option<LiveList>]) -> Vec<Option<Vec<Place>>> {
        let answers = lists.iter().enumerate().map(|(n, list)| async move {
            let rows = self.ask(n, None).await;
            let list = list.as_ref()?;
            rows.iter().map(|row| self.place(list, row)).collect()
        });
        join_all(answers).await
    }

    /// The place of a row that the database returned.
    fn place(&self, list: &LiveList, row: &Json) -> Option<Place> {
        let row = self.values(row);
        list.place(|column| row.get(column))
    }

    /// What the database returned of a row, as a commit would publish it.
    fn values(&self, row: &Json) -> RowValues {
        let mut values = RowValues::new();
        for column in &self.schema.columns {
            let value = row.get(&column.column_name);
            if let Some(value) = value.and_then(|value| read_back(&column.column_type, value)) {
                values.insert(&column.column_name, value);
            }
        }
        values
    }

    fn meets(&self, n: usize, row: &RowValues) -> Option<bool> {
        self.shapes[n].policy.met_by(
            self.schema,
            row,
            &|_, _| Some(LitValue::String(USER.into())),
            &|_| Truth::Unknown,
        )
    }
}

/// A selected column as it was written. `None` when the response spells the
/// value in a way that does not tell.
fn read_back(column_type: &ColumnType, value: &Json) -> Option<RowValue> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let text = value.as_str();
    Some(match column_type {
        _ if value.is_null() => RowValue::Null,
        ColumnType::Text | ColumnType::Timestamp => RowValue::String(text?.into()),
        ColumnType::Boolean => RowValue::Bool(value.as_bool()?),
        ColumnType::Integer => RowValue::I64(value.as_i64()?),
        ColumnType::UnsignedInteger => RowValue::U64(value.as_u64()?),
        ColumnType::Float => RowValue::F64(value.as_f64()?),
        ColumnType::Bytes => RowValue::Bytes(STANDARD.decode(text?).ok()?),
        ColumnType::Json | ColumnType::Unsupported(_) => return None,
    })
}

/// A cursor as a client would write it: the compiler makes the same condition
/// of it.
fn graphql(filter: &FilterExpr) -> String {
    let all = |filters: &[FilterExpr]| {
        let filters: Vec<_> = filters.iter().map(graphql).collect();
        filters.join(", ")
    };
    match filter {
        FilterExpr::And(filters) => format!("{{ _and: [{}] }}", all(filters)),
        FilterExpr::Or(filters) => format!("{{ _or: [{}] }}", all(filters)),
        FilterExpr::IsNull { column, is_null } => {
            format!("{{ {column}: {{ _is_null: {is_null} }} }}")
        }
        FilterExpr::Cmp {
            column,
            op,
            rhs: Operand::Lit(literal),
        } => {
            let op = match op {
                CmpOp::Eq => "_eq",
                CmpOp::Gt => "_gt",
                CmpOp::Lt => "_lt",
                other => panic!("no cursor compares with {other:?}"),
            };
            let literal = match literal {
                LitValue::Bool(value) => value.to_string(),
                LitValue::I64(value) => format!("\"{value}\""),
                LitValue::F64(value) => format!("{value:?}"),
                LitValue::String(value) => serde_json::to_string(value).expect("text"),
                other => panic!("no cursor holds {other:?}"),
            };
            format!("{{ {column}: {{ {op}: {literal} }} }}")
        }
        other => panic!("no cursor is {other:?}"),
    }
}

/// How often the rules knew, and how often they asked for one row or for all.
type Counts = BTreeMap<String, [usize; 3]>;

/// The list `held` after `changes`, as the rules have it: which of
/// [`Counts`] it was, and the places if they are known.
async fn follow(
    table: &Table<'_>,
    n: usize,
    list: Option<&LiveList>,
    held: Option<Vec<Place>>,
    changes: &[RowChange],
) -> (usize, Option<Vec<Place>>) {
    let (Some(list), Some(mut held)) = (list, held) else {
        return (2, None);
    };
    let limit = table.shapes[n].limit.unwrap_or(DEFAULT_LIMIT);
    let mut how = 0;
    for change in changes {
        let meets = match &change.row {
            Some(row) => table.meets(n, row),
            None => Some(false),
        };
        let Some(edit) = list.change(&held, change, meets) else {
            return (2, None);
        };
        let next = edit.next.clone();
        apply(edit, &mut held, limit);
        if let Some(next) = next {
            how = 1;
            // The database has the commit's other rows already.
            let found = table.ask(n, Some(&next)).await;
            let found = found.first().map(|row| table.values(row));
            let Some(edit) = list.answer(&held, found.as_ref()) else {
                return (2, None);
            };
            apply(edit, &mut held, limit);
        }
    }
    (how, Some(held))
}

/// What a caller does with an edit, `next` or not.
fn apply(edit: Edit, held: &mut Vec<Place>, limit: usize) {
    if let Some(from) = edit.from {
        held.remove(from);
    }
    if let Some((to, place)) = edit.to {
        held.insert(to, place);
    }
    held.truncate(limit);
}

async fn check_seed(seed: u64, db: Db) -> Counts {
    let mut rng = Rng::new(seed);
    let schema = generate::schema(&mut rng);
    let shapes = (0..LISTS).map(|_| generate::shape(&mut rng, schema));
    let table = Table::new(&db, schema, shapes.collect()).await;
    let lists = table.lists();
    let mut keys: Vec<RowKey> = Vec::new();
    let (_, first) = generate::commit(&mut rng, schema, &mut keys, true);
    table.commit(first).await;
    let mut held = table.places(&lists).await;

    let mut counts = Counts::new();
    for commit in 1..=COMMITS {
        let (kind, mutations) = generate::commit(&mut rng, schema, &mut keys, false);
        let changes = table.commit(mutations).await;
        let answers = table.places(&lists).await;
        for (n, (list, now)) in lists.iter().zip(answers).enumerate() {
            let before = held[n].take();
            let (how, after) = follow(&table, n, list.as_ref(), before.clone(), &changes).await;
            let shape = &table.shapes[n];
            let page = match (shape.limit, shape.offset) {
                (None, 0) => "whole list",
                (_, 0) => "page",
                _ => "offset page",
            };
            for kind in [kind.to_string(), format!("{kind}, {page}")] {
                counts.entry(kind).or_default()[how] += 1;
            }
            if after.is_some() {
                assert_eq!(
                    after, now,
                    "seed {seed}, commit {commit}, list {n}: the rules, then the database.\n\
                     {shape:#?}\nbefore: {before:#?}\nchanges: {changes:#?}"
                );
            }
            // Its own answer, so that nothing resets what it got wrong.
            held[n] = after.or(now);
        }
    }
    counts
}

/// Which seeds to run, and whether they are the default ones.
fn seeds() -> (Vec<u64>, bool) {
    let number = |name: &str| {
        let value = std::env::var(name).ok()?;
        Some(value.parse::<u64>().expect(name))
    };
    if let Some(seed) = number("LIST_RULES_SEED") {
        return (vec![seed], false);
    }
    if let Some(count) = number("LIST_RULES_SEEDS") {
        let now = std::time::UNIX_EPOCH.elapsed().expect("after 1970");
        let first = now.as_micros() as u64;
        return ((first..first + count).collect(), false);
    }
    (SEEDS.collect(), true)
}

/// Run every seed on its own database from `open`; `None` skips the service.
async fn check<F>(dialect: &str, open: impl Fn() -> F)
where
    F: std::future::Future<Output = Option<Db>> + Send + 'static,
{
    let (seeds, default) = seeds();
    let mut results = stream::iter(seeds)
        .map(|seed| {
            let open = open();
            // Its own task, so one seed's panic does not stop the others.
            let run = tokio::spawn(async move { Some(check_seed(seed, open.await?).await) });
            async move { (seed, run.await) }
        })
        .buffer_unordered(PARALLEL);

    let mut counts = Counts::new();
    let (mut passed, mut failed) = (0, Vec::new());
    while let Some((seed, result)) = results.next().await {
        match result {
            Ok(None) => return,
            Ok(Some(seen)) => {
                passed += 1;
                for (kind, seen) in seen {
                    let sums = counts.entry(kind).or_default().iter_mut();
                    sums.zip(seen).for_each(|(sum, seen)| *sum += seen);
                }
            }
            Err(panic) => {
                eprintln!("seed {seed} failed: {panic}");
                failed.push(format!(
                    "LIST_RULES_SEED={seed} cargo test --all-features --test graphql \
                     graphql_live_list::{dialect} -- --nocapture"
                ));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} seeds failed; reproduce with:\n{}",
        failed.len(),
        failed.len() + passed,
        failed.join("\n")
    );
    println!("{passed} seeds passed on {dialect}: known, but one row, asked");
    for (kind, counts) in &counts {
        println!("{kind:<24} {counts:>5?}");
    }
    if default {
        // Rules that always ask would pass every comparison above.
        for kind in ["insert", "update", "delete"] {
            let [known, one, asked] = counts[kind];
            assert!(known > asked, "{kind}: {known} known, {asked} asked");
            assert!(one > 10 || kind == "insert", "{kind}: {one} short pages");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite() {
    check("sqlite", || async { Some(Db::sqlite().await) }).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread")]
async fn postgres() {
    check("postgres", || Db::postgres("the list rules")).await;
}
