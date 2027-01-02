//! Live reads of a table with every column type and a composite key, under
//! random row policies: after every burst of commits, each reader shows what
//! its query returns, and every read ran for a change that was published.
//!
//! On Postgres the follower of the change feed may say at any time that anything
//! may have changed: it does when the server was slow to answer it. Each read then
//! runs once more, which is no defect. [`Told`] says what is checked all the same.
//!
//! `LIVE_WIDE_SEEDS` sets how many random surfaces are tried.

use std::sync::LazyLock;

use super::*;
use crate::graphql::filter::{ClaimRef, CmpOp, LitValue, Operand};
use crate::read_model::RelationalReadModelIncludes;
use crate::table::{ColumnType, PrimaryKey, TableColumn, TableKind, TableSchema, TableStoreError};

mod joined;

pub(super) static SCHEMA: LazyLock<TableSchema> = LazyLock::new(|| {
    let column = |name: &str, column_type| TableColumn {
        nullable: true,
        // A field need not be spelled as its column.
        ..TableColumn::new(format!("{name}_field"), name, column_type)
    };
    let key = |name: &str, column_type| TableColumn {
        nullable: false,
        primary_key: true,
        ..column(name, column_type)
    };
    TableSchema {
        model_name: "Wide".into(),
        table_name: "wide".into(),
        columns: vec![
            key("tenant", ColumnType::Text),
            key("seq", ColumnType::Integer),
            column("owner", ColumnType::Text),
            column("level", ColumnType::Integer),
            column("size", ColumnType::UnsignedInteger),
            column("score", ColumnType::Float),
            column("flag", ColumnType::Boolean),
            column("doc", ColumnType::Json),
            column("blob", ColumnType::Bytes),
            column("due", ColumnType::Timestamp),
            TableColumn {
                nullable: false,
                has_default: true,
                default: Some("'none'".into()),
                ..column("body", ColumnType::Text)
            },
        ],
        primary_key: PrimaryKey::new(["tenant", "seq"]),
        version_column: Some("_version".into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
});

#[derive(Clone)]
struct Wide(RowValues);

impl RelationalReadModel for Wide {
    fn schema() -> &'static TableSchema {
        &SCHEMA
    }

    fn primary_key(&self) -> Result<RowKey, TableStoreError> {
        unreachable!("rows are written as mutations")
    }

    fn to_row(&self) -> Result<RowValues, TableStoreError> {
        Ok(self.0.clone())
    }

    fn from_row(row: RowValues) -> Result<Self, TableStoreError> {
        Ok(Self(row))
    }
}

impl RelationalReadModelIncludes for Wide {
    fn hydrate_include(&mut self, _: &str, _: Vec<RowValues>) -> Result<(), TableStoreError> {
        unreachable!("no include is loaded")
    }

    fn include_rows(&self, _: &str) -> Result<Vec<RowValues>, TableStoreError> {
        unreachable!("no include is loaded")
    }

    fn include_target_schema(_: &str) -> Result<&'static TableSchema, TableStoreError> {
        unreachable!("no include is loaded")
    }
}

pub(super) fn wide_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    registry.register_schema(SCHEMA.clone()).unwrap();
    registry
}

pub(super) fn wide_key(tenant: &str, seq: i64) -> RowKey {
    RowKey::new([
        ("tenant", RowValue::String(tenant.into())),
        ("seq", RowValue::I64(seq)),
    ])
}

pub(super) fn upsert(tenant: &str, seq: i64, cells: Vec<(&str, RowValue)>) -> TableMutation {
    let mut values = RowValues::new();
    values.insert("tenant", RowValue::String(tenant.into()));
    values.insert("seq", RowValue::I64(seq));
    for (column, value) in cells {
        values.insert(column, value);
    }
    TableMutation::UpsertRow(TableRowMutation {
        schema: &SCHEMA,
        key: wide_key(tenant, seq),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

/// The row policy of each role; `None` reads every row.
type Policies = Vec<Option<FilterExpr>>;

pub(super) fn wide_engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
    policies: Policies,
) -> GraphqlEngine {
    let roles: Vec<String> = (0..policies.len()).map(|n| format!("role{n}")).collect();
    let mut permissions = ModelPermissions::new();
    for (role, policy) in roles.iter().zip(policies) {
        let mut grant = read().all_columns().aggregations();
        if let Some(policy) = policy {
            grant = grant.rows(policy);
        }
        permissions = permissions.grant(role, grant);
    }
    let roles: Vec<&str> = roles.iter().map(String::as_str).collect();
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Wide>(permissions)
        .statement_timeout(PATIENCE)
        .change_stream(changes)
        // Fifteen readers share a connection, and no answer is due at a time.
        .statement_timeout(Duration::from_secs(300))
        .build()
        .unwrap()
}

/// Which stored values the tables of this file may hold.
#[derive(Clone, Copy)]
struct Values {
    /// `NaN` is a value of its own (Postgres); SQLite stores it as NULL.
    postgres: bool,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut rng = Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d);
        (0..4).for_each(|_| {
            rng.below(2);
        });
        rng
    }

    fn below(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % sides as u64) as usize
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}

const TEXTS: &[&str] = &["", "ann", "ben", "Ann", "é"];
/// Two spellings of one instant, and a later one.
const TIMES: &[&str] = &[
    "2026-01-02T00:00:00Z",
    "2026-01-02T00:00:00+00:00",
    "2026-03-04T05:06:07.123456Z",
];
const INTEGERS: &[i64] = &[i64::MIN, -1, 0, 1, 2, i64::MAX];
const FLOATS: &[f64] = &[-1.5, -0.0, 0.0, 1.0, 2.5, 1e300];
const CLAIMS: &[(&str, ColumnType)] = &[
    ("x-text", ColumnType::Text),
    ("x-other", ColumnType::Text),
    ("x-int", ColumnType::Integer),
    ("x-float", ColumnType::Float),
    ("x-flag", ColumnType::Boolean),
    ("x-time", ColumnType::Timestamp),
];

const COLUMNS: &[(&str, ColumnType)] = &[
    ("tenant", ColumnType::Text),
    ("seq", ColumnType::Integer),
    ("owner", ColumnType::Text),
    ("level", ColumnType::Integer),
    ("size", ColumnType::UnsignedInteger),
    ("score", ColumnType::Float),
    ("flag", ColumnType::Boolean),
    ("doc", ColumnType::Json),
    ("blob", ColumnType::Bytes),
    ("due", ColumnType::Timestamp),
    ("body", ColumnType::Text),
];

fn operand(rng: &mut Rng, column_type: &ColumnType, claims: bool) -> Operand {
    let family = |known: &ColumnType| match known {
        ColumnType::UnsignedInteger => ColumnType::Integer,
        known => known.clone(),
    };
    let fitting: Vec<_> = CLAIMS
        .iter()
        .filter(|(_, known)| *known == family(column_type))
        .collect();
    if claims && !fitting.is_empty() && rng.below(5) < 3 {
        let header = fitting[rng.below(fitting.len())].0.to_string();
        return Operand::Claim(ClaimRef { header });
    }
    Operand::Lit(match column_type {
        ColumnType::Text => LitValue::String(rng.pick(TEXTS).into()),
        ColumnType::Timestamp => LitValue::String(rng.pick(TIMES).into()),
        ColumnType::Integer => LitValue::I64(rng.pick(INTEGERS)),
        ColumnType::UnsignedInteger => LitValue::I64(rng.pick(&[0, 1, 2, i64::MAX])),
        ColumnType::Float if rng.below(3) == 0 => LitValue::I64(rng.pick(&[-1, 0, 1])),
        ColumnType::Float => LitValue::F64(rng.pick(FLOATS)),
        ColumnType::Boolean => LitValue::Bool(rng.below(2) == 0),
        other => unreachable!("{other:?} is only compared with NULL"),
    })
}

fn policy(rng: &mut Rng, depth: usize) -> FilterExpr {
    if depth > 0 && rng.below(5) < 3 {
        let count = 2 + rng.below(2);
        return match rng.below(5) {
            0 => FilterExpr::Not(Box::new(policy(rng, depth - 1))),
            1 | 2 => FilterExpr::And((0..count).map(|_| policy(rng, depth - 1)).collect()),
            _ => FilterExpr::Or((0..count).map(|_| policy(rng, depth - 1)).collect()),
        };
    }
    let (column, column_type) = rng.pick(COLUMNS);
    let column = column.to_string();
    let nullable_only = matches!(column_type, ColumnType::Json | ColumnType::Bytes);
    if nullable_only || rng.below(6) == 0 {
        let is_null = rng.below(2) == 0;
        return FilterExpr::IsNull { column, is_null };
    }
    if rng.below(4) == 0 {
        let count = 1 + rng.below(3);
        return FilterExpr::In {
            column,
            values: (0..count)
                .map(|_| operand(rng, &column_type, true))
                .collect(),
            negated: rng.below(4) == 0,
        };
    }
    let op = match rng.below(10) {
        0..=4 => CmpOp::Eq,
        5 => CmpOp::Neq,
        6 => CmpOp::Lt,
        7 => CmpOp::Lte,
        8 => CmpOp::Gt,
        _ => CmpOp::Gte,
    };
    let op = match column_type {
        ColumnType::Boolean if !matches!(op, CmpOp::Eq) => CmpOp::Neq,
        ColumnType::Text if rng.below(12) == 0 => CmpOp::Like,
        _ => op,
    };
    let rhs = operand(rng, &column_type, true);
    FilterExpr::Cmp { column, op, rhs }
}

fn cell(rng: &mut Rng, column: &str, column_type: &ColumnType, values: Values) -> RowValue {
    if column != "body" && rng.below(5) == 0 {
        return RowValue::Null;
    }
    match column_type {
        ColumnType::Text => RowValue::String(rng.pick(TEXTS).into()),
        ColumnType::Timestamp => RowValue::String(rng.pick(TIMES).into()),
        ColumnType::Integer => RowValue::I64(rng.pick(INTEGERS)),
        ColumnType::UnsignedInteger => rng.pick(&[
            RowValue::U64(0),
            RowValue::I64(1),
            RowValue::U64(2),
            RowValue::U64(i64::MAX as u64),
        ]),
        ColumnType::Float => {
            let mut floats = FLOATS.to_vec();
            if values.postgres {
                floats.push(3.25);
            }
            RowValue::F64(rng.pick(&floats))
        }
        ColumnType::Boolean => RowValue::Bool(rng.below(2) == 0),
        ColumnType::Json => RowValue::Json(rng.pick(&[
            json!(1),
            json!("text"),
            json!([]),
            json!({ "a": null }),
            json!(false),
        ])),
        ColumnType::Bytes => RowValue::Bytes(rng.pick(&[vec![], vec![0], vec![255, 0]])),
        ColumnType::Unsupported(_) => unreachable!("no such column"),
    }
}

/// The rows that exist, as far as the generator needs to know: a patch of a
/// missing row is refused.
type Rows = BTreeSet<(String, i64)>;

fn mutation(rng: &mut Rng, rows: &mut Rows, values: Values) -> TableMutation {
    let id = (rng.pick(&["ann", "ben"]).to_string(), rng.below(4) as i64);
    let key = wide_key(&id.0, id.1);
    let exists = rows.contains(&id);
    let some = |rng: &mut Rng, all: bool| {
        COLUMNS[2..]
            .iter()
            .filter(|_| all || rng.below(3) == 0)
            .collect::<Vec<_>>()
    };
    match rng.below(8) {
        0 | 1 => {
            rows.remove(&id);
            TableMutation::DeleteRow(DeleteTableRowMutation {
                schema: &SCHEMA,
                key,
                expected_version: ExpectedVersion::Any,
            })
        }
        kind @ 2..=4 => {
            let mut patch = RowPatch::new();
            let mut chosen = some(rng, false);
            if chosen.is_empty() {
                chosen.push(&COLUMNS[2]);
            }
            for (column, column_type) in chosen {
                patch = patch.set(*column, cell(rng, column, column_type, values));
            }
            let mode = if exists && kind == 2 {
                PatchMode::UpdateExisting
            } else {
                PatchMode::InsertMissing
            };
            rows.insert(id);
            TableMutation::PatchRow(PatchTableRowMutation {
                schema: &SCHEMA,
                key,
                patch,
                expected_version: ExpectedVersion::Any,
                mode,
            })
        }
        kind => {
            // A full row may leave out what is nullable or has a default.
            let cells = some(rng, kind == 5)
                .into_iter()
                .map(|(column, column_type)| (*column, cell(rng, column, column_type, values)))
                .collect();
            let mut upserted = upsert(&id.0, id.1, cells);
            if let TableMutation::UpsertRow(row) = &mut upserted {
                if !exists && rng.below(3) == 0 {
                    row.expected_version = ExpectedVersion::NotExists;
                    row.mode = RowWriteMode::Insert;
                }
            }
            rows.insert(id);
            upserted
        }
    }
}

fn wide_session(rng: &mut Rng, role: usize) -> Session {
    let mut session = Session::new();
    session.set(ROLE_KEY, format!("role{role}"));
    session.set(USER_ID_KEY, "someone");
    session.set("x-text", rng.pick(TEXTS));
    session.set("x-other", rng.pick(TEXTS));
    session.set(
        "x-int",
        rng.pick(&["-1", "0", "1", "+2", "9223372036854775807"]),
    );
    session.set("x-float", rng.pick(&["-1.5", "0", "1", "2.50", "-0"]));
    session.set("x-flag", rng.pick(&["true", "0"]));
    session.set("x-time", rng.pick(TIMES));
    session
}

const SELECTIONS: &[&str] = &[
    "{ wide { tenant seq owner } }",
    "{ wide { level size flag body } }",
    "{ wide(limit: 2, order_by: [{ level: desc }]) { level body } }",
    "{ wide(limit: 1, order_by: [{ owner: asc }, { seq: desc }]) { owner seq } }",
    r#"{ wide(where: { _or: [{ owner: { _eq: "ann" } }, { level: { _is_null: true } }] }, limit: 3) { owner level } }"#,
    "{ wide(limit: 2, offset: 1) { tenant seq body } }",
];

/// What an engine is told of its database, heard here as well.
///
/// Each commit is told once, before it returns, until the follower starts over.
/// It says so with an empty change. That may stand for a commit, which then is
/// told later or not at all, and from then on the follower may tell of a commit
/// again, or of two as one.
pub(super) struct Told {
    changes: broadcast::Receiver<ReadModelChange>,
    count: u64,
    pub(super) started_over: bool,
}

impl Told {
    /// An engine and what it is told, both from here on.
    pub(super) fn with(
        changes: broadcast::Receiver<ReadModelChange>,
        engine: impl FnOnce(broadcast::Receiver<ReadModelChange>) -> GraphqlEngine,
    ) -> (Self, GraphqlEngine) {
        let told = Self {
            changes: changes.resubscribe(),
            count: 0,
            started_over: false,
        };
        (told, engine(changes.resubscribe()))
    }

    /// What `engine` was told since the last call, once every live read has
    /// dealt with it.
    pub(super) async fn dealt_with(&mut self, engine: &GraphqlEngine) -> Vec<ReadModelChange> {
        let deadline = Instant::now() + PATIENCE;
        let mut told = Vec::new();
        loop {
            // Before the changes are taken, so a read that runs has its reason
            // among them.
            let settled = settled(engine);
            while let Ok(change) = self.changes.try_recv() {
                self.count += 1;
                self.started_over |= change.is_empty();
                told.push(change);
            }
            let reason = settled.is_some() || !told.is_empty();
            assert!(reason, "a read runs, and nothing was published");
            if settled == Some(self.count) {
                return told;
            }
            assert!(Instant::now() < deadline, "the live reads do not settle");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// Commit `plans`, and return what `engine` was told of them, once every
    /// live read has dealt with it.
    async fn commit(
        &mut self,
        engine: &GraphqlEngine,
        store: &impl ReadModelWritePlanStore,
        plans: Vec<TableWritePlan>,
    ) -> Result<Vec<ReadModelChange>, String> {
        let before = self.dealt_with(engine).await;
        let commits = plans.len();
        for plan in plans {
            let committed = store.commit_write_plan(plan).await;
            committed.map_err(|error| format!("refused {error:?}"))?;
        }
        let told = self.dealt_with(engine).await;
        if !self.started_over && (before.len(), told.len()) != (0, commits) {
            return Err(format!(
                "{before:?} was published before {commits} commits, and {told:?} for them"
            ));
        }
        Ok(told)
    }
}

/// Take the frames of `reader`, which then shows what its query returns. How many
/// there were.
///
/// `told` is what was published for the last commits. Only when the follower
/// started over meanwhile may the reader have yet to be told of one.
pub(super) async fn shows_its_query(
    reader: &mut Reader,
    engine: &GraphqlEngine,
    told: &[ReadModelChange],
) -> Result<usize, String> {
    let may_be_late = told.iter().any(ReadModelChange::is_empty);
    let deadline = Instant::now() + PATIENCE;
    let mut frames = 0;
    loop {
        while reader.frame() {
            frames += 1;
        }
        let query = reader.query(engine).await;
        if reader.shows == query {
            return Ok(frames);
        }
        if !may_be_late || Instant::now() >= deadline {
            return Err(format!(
                "{}\nsession {:?}\nshows {}\nquery {query}",
                reader.selection, reader.session, reader.shows
            ));
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Whether the last version of each row in `changes` is the stored one:
/// every column known, with the value a query returns.
async fn published_as_stored(
    engine: &GraphqlEngine,
    changes: Vec<ReadModelChange>,
) -> Result<(), String> {
    let mut last = Vec::<RowChange>::new();
    for change in changes {
        for row in change.rows.into_values().flatten() {
            last.retain(|known| known.key != row.key);
            last.push(row);
        }
    }
    let columns: Vec<_> = COLUMNS.iter().map(|(column, _)| *column).collect();
    let query = format!("query {{ wide(limit: 100) {{ {} }} }}", columns.join(" "));
    let stored = data(
        engine
            .execute(&session("role0", "ann", 0), query.into())
            .await,
    );
    let stored = stored["wide"].as_array().unwrap();
    for change in last {
        let cell = |column: &str| change.key.get(column).unwrap().clone().into_json();
        let found = stored
            .iter()
            .find(|row| row["tenant"] == cell("tenant") && row["seq"] == cell("seq"));
        let (Some(row), Some(found)) = (&change.row, found) else {
            if change.row.is_none() == found.is_none() {
                continue;
            }
            return Err(format!("published {change:?}, stored {found:?}"));
        };
        for (column, column_type) in COLUMNS {
            let shown = &found[*column];
            let same = match (column_type, row.get(column)) {
                (_, None) => false,
                (_, Some(RowValue::Null)) => shown.is_null(),
                // The spelling of its time may be the writer's or the database's.
                (ColumnType::Timestamp, Some(RowValue::String(text))) => shown
                    .as_str()
                    .is_some_and(|shown| shown.get(..10) == text.get(..10)),
                (ColumnType::Bytes, Some(RowValue::Bytes(bytes))) => {
                    use base64::Engine as _;
                    *shown == json!(base64::engine::general_purpose::STANDARD.encode(bytes))
                }
                (ColumnType::Float, Some(RowValue::F64(value))) => shown.as_f64() == Some(*value),
                (_, Some(value)) => *shown == value.clone().into_json(),
            };
            if !same {
                return Err(format!("`{column}`: published {row:?}, stored {found}"));
            }
        }
    }
    Ok(())
}

/// One random surface, and what went wrong on it.
async fn follow_wide(
    seed: u64,
    store: &impl ReadModelWritePlanStore,
    changes: broadcast::Receiver<ReadModelChange>,
    engine: impl FnOnce(broadcast::Receiver<ReadModelChange>, Policies) -> GraphqlEngine,
    values: Values,
    steps: usize,
) -> Result<usize, String> {
    let mut rng = Rng::new(seed);
    let policies: Vec<_> = (0..5)
        .map(|role| (role > 0).then(|| policy(&mut rng, 3)))
        .collect();
    let (mut told, engine) = Told::with(changes, |changes| engine(changes, policies.clone()));
    let mut readers = Vec::new();
    for role in 0..policies.len() {
        for _ in 0..3 {
            let session = wide_session(&mut rng, role);
            let selection = rng.pick(SELECTIONS);
            readers.push((role, Reader::open(&engine, session, selection).await));
        }
    }
    let mut rows = Rows::new();
    let mut sent = 0;
    for step in 0..steps {
        let burst = 1 + rng.below(2);
        let plans: Vec<_> = (0..burst)
            .map(|_| {
                let writes = 1 + rng.below(3);
                TableWritePlan::new(
                    (0..writes)
                        .map(|_| mutation(&mut rng, &mut rows, values))
                        .collect(),
                )
            })
            .collect();
        let wrong = |wrong| format!("seed {seed} step {step}: {wrong}\nafter {plans:#?}");
        // The apply order is not the staging order, so a plan may patch a row
        // it also deletes; what exists is then unknown to the generator, and
        // the plan is refused.
        let committed = told.commit(&engine, store, plans.clone()).await;
        let changes = committed.map_err(wrong)?;
        for (role, reader) in &mut readers {
            let shown = shows_its_query(reader, &engine, &changes).await;
            sent += shown.map_err(|shown| {
                let policy = &policies[*role];
                wrong(format!("{shown}\npolicy {policy:#?}"))
            })?;
        }
        // A change that is told again may be older than the last of its row.
        if !told.started_over {
            let stored = published_as_stored(&engine, changes).await;
            stored.map_err(wrong)?;
        }
    }
    Ok(sent)
}

fn seeds() -> u64 {
    std::env::var("LIVE_WIDE_SEEDS")
        .map(|seeds| seeds.parse().unwrap())
        .unwrap_or(8)
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;

    async fn store() -> crate::SqliteRepository {
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        store
    }

    async fn null_or_not(column: &str, value: RowValue) {
        let store = store().await;
        let changes = store.read_model_changes();
        let engine = |changes, policies| wide_engine(store.pool().clone(), changes, policies);
        a_value_is_null_only_where_the_database_says_so(&store, changes, engine, column, value)
            .await;
    }

    #[tokio::test]
    async fn a_json_null_is_not_sql_null() {
        null_or_not("doc", RowValue::Json(Json::Null)).await;
    }

    #[tokio::test]
    async fn an_infinite_float_is_not_null() {
        null_or_not("score", RowValue::F64(f64::INFINITY)).await;
    }

    #[tokio::test]
    async fn a_nan_is_null_here() {
        null_or_not("score", RowValue::F64(f64::NAN)).await;
    }

    async fn one(seed: u64) -> Result<usize, String> {
        let store = store().await;
        let engine = |changes, policies| wide_engine(store.pool().clone(), changes, policies);
        follow_wide(
            seed,
            &store,
            store.read_model_changes(),
            engine,
            Values { postgres: false },
            25,
        )
        .await
    }

    #[tokio::test]
    async fn every_column_type_and_policy() {
        let results: Vec<_> = futures_util::stream::iter(0..seeds())
            .map(one)
            .buffer_unordered(16)
            .collect()
            .await;
        report(results);
    }
}

/// Under `column IS [NOT] NULL`, a live read shows a row that holds `value`
/// exactly when its query does.
async fn a_value_is_null_only_where_the_database_says_so(
    store: &impl ReadModelWritePlanStore,
    changes: broadcast::Receiver<ReadModelChange>,
    engine: impl FnOnce(broadcast::Receiver<ReadModelChange>, Policies) -> GraphqlEngine,
    column: &str,
    value: RowValue,
) {
    let policies = [false, true].map(|null| Some(col(column).is_null(null)));
    let (mut told, engine) = Told::with(changes, |changes| engine(changes, policies.into()));
    let mut readers = Vec::new();
    for role in ["role0", "role1"] {
        let session = session(role, "ann", 0);
        readers.push(Reader::open(&engine, session, "{ wide { tenant seq body } }").await);
    }
    // `NULL` first, so that the row leaves one read and enters the other.
    for value in [RowValue::Null, value] {
        let write = upsert("ann", 1, vec![(column, value.clone())]);
        let plan = TableWritePlan::new(vec![write]);
        let changes = told.commit(&engine, store, vec![plan]).await.unwrap();
        for reader in &mut readers {
            let shown = shows_its_query(reader, &engine, &changes).await;
            let frames =
                shown.unwrap_or_else(|wrong| panic!("after `{column}` = {value:?}: {wrong}"));
            assert!(frames <= 1, "{frames} frames for one commit");
        }
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;

    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";

    async fn null_or_not(name: &str, column: &str, value: RowValue) {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) = counted_postgres_pool(&counting, DATABASE, name).await else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        let changes = from_here(store.read_model_changes()).await;
        let engine = |changes, policies| wide_engine(pool.clone(), changes, policies);
        a_value_is_null_only_where_the_database_says_so(&store, changes, engine, column, value)
            .await;
    }

    #[tokio::test]
    async fn a_json_null_is_not_sql_null() {
        null_or_not("live_json_null", "doc", RowValue::Json(Json::Null)).await;
    }

    #[tokio::test]
    async fn an_infinite_float_is_not_null() {
        null_or_not("live_infinity", "score", RowValue::F64(f64::INFINITY)).await;
    }

    #[tokio::test]
    async fn a_nan_is_not_null() {
        null_or_not("live_nan", "score", RowValue::F64(f64::NAN)).await;
    }

    #[tokio::test]
    async fn every_column_type_and_policy() {
        let counting = COUNTING.lock().await;
        let mut results = Vec::new();
        for seed in 0..seeds() {
            let Some((_schema, pool)) =
                counted_postgres_pool(&counting, DATABASE, "live_wide").await
            else {
                return;
            };
            let store = crate::PostgresRepository::new(pool.clone());
            store
                .bootstrap_table_schema_for_dev(&wide_registry())
                .await
                .unwrap();
            let changes = from_here(store.read_model_changes()).await;
            let engine = |changes, policies| wide_engine(pool.clone(), changes, policies);
            let values = Values { postgres: true };
            results.push(follow_wide(seed, &store, changes, engine, values, 12).await);
        }
        report(results);
    }
}

fn report(results: Vec<Result<usize, String>>) {
    let failed: Vec<_> = results
        .iter()
        .filter_map(|one| one.as_ref().err())
        .collect();
    let sent: usize = results.iter().flatten().sum();
    eprintln!(
        "{} surfaces, {sent} frames, {} wrong",
        results.len(),
        failed.len()
    );
    if let Some(first) = failed.first() {
        panic!("{} of {} surfaces\n{first}", failed.len(), results.len());
    }
}
