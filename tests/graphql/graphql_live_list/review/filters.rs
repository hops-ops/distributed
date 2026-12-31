//! `FilterExpr::met_by` and `time::instant` against the databases.

use std::collections::BTreeSet;
use std::time::Duration;

use async_graphql::Request;
use common::graphql::{session, Db};
use common::with_repository;
use distributed::graphql::live_list::LiveList;
use distributed::graphql::{
    claim, col, read, ClaimRef, CmpOp, FilterExpr, GraphqlEngine, IdentityConfig, LitValue,
    Operand, Truth,
};
use distributed::read_model::{ReadModelChange, RowChange};
use distributed::table::{
    ColumnType, ExpectedVersion, PatchMode, PatchTableRowMutation, ReadModelCatalog, RowKey,
    RowPatch, RowValue, RowValues, RowWriteMode, TableColumn, TableMutation, TableRowMutation,
    TableSchema, TableSqlDialect, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;
use futures_util::StreamExt;
use tokio::sync::broadcast::Receiver;

use super::super::generate::{self, COLUMNS};
use super::super::{following, Listed, TABLE};
use crate::graphql_live_oracle::Rng;

const FILTERS: usize = 60;
const ROWS: usize = 90;

/// Spellings Postgres takes, whatever `instant` makes of them.
const TIMES: [&str; 32] = [
    "2026-01-01T24:00:00Z",
    "2026-01-02T00:00:00Z",
    "2026-01-01T23:59:60Z",
    "2026-01-01 00:00:00+00",
    "2026-01-01 00:00:00.5+00",
    "2026-01-01T05:45:00+05:45",
    "2026-01-01T00:00:00-00:00",
    "2025-12-31T12:30:00-11:30",
    "2026-01-01",
    "2026-01-01T00:00:00",
    "2026-01-01T00:00Z",
    "2026-01-01t00:00:00z",
    "2026-01-01T00:00:00 +00",
    "infinity",
    "-infinity",
    "epoch",
    "1969-12-31T23:59:59.999999Z",
    "0044-03-15 00:00:00+00 BC",
    "0044-03-15 00:00:00+00",
    "12026-01-01 00:00:00+00",
    "2026-01-01T00:00:00.1234565Z",
    "2026-01-01T00:00:00.123456Z",
    "2026-01-01T00:00:00+00:00:30",
    "2026-01-01T00:00:00+15:59",
    "20260101T000000Z",
    // Another instant each time, or each day.
    "now",
    "NOW",
    "today",
    "tomorrow",
    "yesterday",
    "today 04:05",
    "today allballs",
];

const JSON_OPERATORS: [CmpOp; 3] = [CmpOp::Contains, CmpOp::ContainedIn, CmpOp::HasKey];

fn schema() -> &'static TableSchema {
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    });
    generate::table(&[ColumnType::Text], columns.into())
}

fn values(kind: &ColumnType) -> Vec<RowValue> {
    let mut values = generate::values(kind);
    match kind {
        ColumnType::Timestamp => {
            values.extend(TIMES.map(|time| RowValue::String(time.into())));
        }
        ColumnType::Float => {
            values.extend([f64::INFINITY, f64::NEG_INFINITY, 2.0].map(RowValue::F64));
        }
        _ => {}
    }
    values
}

fn value(rng: &mut Rng, kind: &ColumnType) -> RowValue {
    match rng.chance(30) {
        true => RowValue::Null,
        false => {
            let mut values = values(kind);
            if rng.chance(40) {
                values.truncate(4);
            }
            rng.pick(&values).clone()
        }
    }
}

struct Claims(Vec<(&'static str, String)>);

impl Claims {
    fn new(rng: &mut Rng) -> Self {
        let pick = |rng: &mut Rng, items: &[&str]| rng.pick(items).to_string();
        Self(vec![
            ("x-text", pick(rng, &["a", "b", "", "A"])),
            ("x-int", pick(rng, &["0", "1", "-1", "9007199254740993"])),
            (
                "x-float",
                pick(rng, &["NaN", "inf", "-inf", "1", "0.5", "-0"]),
            ),
            ("x-bool", pick(rng, &["true", "0", "FALSE"])),
            ("x-time", pick(rng, &TIMES)),
        ])
    }

    fn of(kind: &ColumnType) -> Option<&'static str> {
        Some(match kind {
            ColumnType::Text => "x-text",
            ColumnType::Integer | ColumnType::UnsignedInteger => "x-int",
            ColumnType::Float => "x-float",
            ColumnType::Boolean => "x-bool",
            ColumnType::Timestamp => "x-time",
            _ => return None,
        })
    }

    /// As the engine hands them to `met_by`.
    fn literal(&self, claim: &ClaimRef, kind: &ColumnType) -> Option<LitValue> {
        let (_, raw) = self.0.iter().find(|(name, _)| *name == claim.header)?;
        Some(match kind {
            ColumnType::Integer | ColumnType::UnsignedInteger => LitValue::I64(raw.parse().ok()?),
            ColumnType::Float => LitValue::F64(raw.parse().ok()?),
            ColumnType::Boolean => LitValue::Bool(matches!(raw.as_str(), "true" | "TRUE" | "1")),
            _ => LitValue::String(raw.clone()),
        })
    }
}

fn operand(rng: &mut Rng, kind: &ColumnType) -> Operand {
    if rng.chance(25) {
        if let Some(name) = Claims::of(kind) {
            return Operand::Claim(claim(name));
        }
    }
    if rng.chance(5) {
        return Operand::Lit(LitValue::Null);
    }
    loop {
        return Operand::Lit(match value(rng, kind) {
            RowValue::Null => continue,
            RowValue::F64(number) if !number.is_finite() => continue,
            RowValue::F64(number) if number == 1.0 && rng.chance(50) => LitValue::I64(1),
            RowValue::Bool(value) => LitValue::Bool(value),
            RowValue::I64(value) => LitValue::I64(value),
            RowValue::U64(value) => LitValue::I64(value as i64),
            RowValue::F64(value) => LitValue::F64(value),
            RowValue::String(value) => LitValue::String(value),
            RowValue::Json(value) => LitValue::Json(value),
            RowValue::Bytes(_) => unreachable!("bytes are not compared"),
        });
    }
}

fn filter(rng: &mut Rng, schema: &TableSchema, postgres: bool, depth: usize) -> FilterExpr {
    if depth > 0 && rng.chance(65) {
        let some = |rng: &mut Rng| {
            let count = *rng.pick(&[0, 1, 2, 2, 2, 3]);
            let filters = (0..count).map(|_| filter(rng, schema, postgres, depth - 1));
            filters.collect::<Vec<_>>()
        };
        return match rng.below(3) {
            0 => FilterExpr::And(some(rng)),
            1 => FilterExpr::Or(some(rng)),
            _ => filter(rng, schema, postgres, depth - 1).not(),
        };
    }
    let column = rng.pick(&schema.columns);
    let (name, kind) = (column.column_name.clone(), &column.column_type);
    let is_null = rng.chance(50);
    match (kind, rng.below(10)) {
        (ColumnType::Json, 1..) if postgres => {
            let op = *rng.pick(&JSON_OPERATORS);
            FilterExpr::Cmp {
                rhs: match op {
                    CmpOp::HasKey => Operand::from("a"),
                    _ => operand(rng, kind),
                },
                op,
                column: name,
            }
        }
        (ColumnType::Bytes | ColumnType::Json, _) | (_, 0) => col(&name).is_null(is_null),
        (ColumnType::Text, 1) => FilterExpr::Cmp {
            op: *rng.pick(&[CmpOp::Like, CmpOp::Ilike]),
            rhs: Operand::from("a%"),
            column: name,
        },
        (_, 1..=4) => FilterExpr::In {
            values: (0..rng.below(4)).map(|_| operand(rng, kind)).collect(),
            negated: rng.chance(50),
            column: name,
        },
        _ => FilterExpr::Cmp {
            op: *rng.pick(&[
                CmpOp::Eq,
                CmpOp::Neq,
                CmpOp::Gt,
                CmpOp::Gte,
                CmpOp::Lt,
                CmpOp::Lte,
            ]),
            rhs: operand(rng, kind),
            column: name,
        },
    }
}

async fn write(db: &Db, mutations: Vec<TableMutation>) {
    let plan = TableWritePlan::new(mutations);
    with_repository!(db, repository => repository.commit_write_plan(plan).await).expect("a commit");
}

/// Commit, and return what the commit published to `changes`.
async fn commit(
    db: &Db,
    changes: &mut Receiver<ReadModelChange>,
    mutations: Vec<TableMutation>,
) -> Vec<RowChange> {
    write(db, mutations).await;
    let mut change = changes.recv().await.expect("the commit is published");
    change.rows.remove(TABLE).expect("with its rows")
}

pub fn upsert(schema: &'static TableSchema, key: &str, values: RowValues) -> TableMutation {
    let key = RowValue::String(key.into());
    let mut row = values;
    row.insert("key0", key.clone());
    TableMutation::UpsertRow(TableRowMutation {
        schema,
        key: RowKey::new([("key0", key)]),
        values: row,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

/// Decided and met, decided and not, undecided.
async fn check_seed(seed: u64, db: Db) -> [usize; 3] {
    let mut rng = Rng::new(seed);
    let schema = schema();
    let mut changes = following(&db).await;
    db.create_tables([schema]).await;
    let claims = Claims::new(&mut rng);
    let depth = rng.below(4);
    let filters: Vec<FilterExpr> = (0..FILTERS)
        .map(|_| filter(&mut rng, schema, db.is_postgres(), depth))
        .collect();
    let roles: Vec<String> = (0..FILTERS).map(|n| format!("f{n}")).collect();
    let names: Vec<&str> = roles.iter().map(String::as_str).collect();
    let catalog = ReadModelCatalog::new("review").table_schema(schema.clone());
    let mut engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("a catalog")
        .identity(IdentityConfig::dev_headers())
        .statement_timeout(Duration::from_secs(120))
        .roles(&names);
    for (role, filter) in roles.iter().zip(&filters) {
        engine = engine.permission::<Listed>(role, read().all_columns().rows(filter.clone()));
    }
    let engine = engine.build().expect("an engine");

    let mut rows = Vec::new();
    for n in 0..ROWS {
        let mut row = RowValues::new();
        for column in &schema.columns[1..] {
            row.insert(&column.column_name, value(&mut rng, &column.column_type));
        }
        rows.push(upsert(schema, &format!("{n:02}"), row));
    }
    let mut published = commit(&db, &mut changes, rows).await;
    // Half of the rows again by a patch, whose other columns come back as the
    // database spells them.
    let patches = (0..ROWS / 2).map(|n| {
        let column = rng.pick(&schema.columns[1..]);
        let patch = RowPatch::new().set(&column.column_name, value(&mut rng, &column.column_type));
        TableMutation::PatchRow(PatchTableRowMutation {
            schema,
            key: RowKey::new([("key0", RowValue::String(format!("{n:02}")))]),
            patch,
            expected_version: ExpectedVersion::Any,
            mode: PatchMode::UpdateExisting,
        })
    });
    let patches = patches.collect();
    let patched = commit(&db, &mut changes, patches).await;
    published.retain(|row| !patched.iter().any(|patched| patched.key == row.key));
    published.extend(patched);
    assert_eq!(published.len(), ROWS);

    let mut counts = [0; 3];
    for (role, filter) in roles.iter().zip(&filters) {
        let mut session = session(role, "a");
        for (claim, value) in &claims.0 {
            session.set(*claim, value.clone());
        }
        let request = Request::new(format!("{{ {TABLE} {{ key0 }} }}"));
        let response = engine.execute(&session, request).await;
        assert!(response.errors.is_empty(), "{filter:?}: {response:?}");
        let data = response.data.into_json().expect("JSON");
        let listed = data[TABLE].as_array().expect("a list").iter();
        let listed: BTreeSet<String> = listed
            .map(|row| row["key0"].as_str().expect("a key").to_string())
            .collect();
        for change in &published {
            let row = change.row.as_ref().expect("a row");
            let Some(RowValue::String(key)) = change.key.get("key0") else {
                panic!("a text key");
            };
            let literal = |claim: &ClaimRef, kind: &ColumnType| claims.literal(claim, kind);
            let met = filter.met_by(schema, row, &literal, &|_| Truth::Unknown);
            if let Some(met) = met {
                assert_eq!(
                    met,
                    listed.contains(key),
                    "seed {seed}: the rules, then SQL\n{filter:#?}\n{row:#?}\n{:?}",
                    claims.0
                );
            }
            counts[match met {
                Some(true) => 0,
                Some(false) => 1,
                None => 2,
            }] += 1;
        }
    }
    counts
}

async fn check<F>(dialect: &str, open: impl Fn() -> F)
where
    F: std::future::Future<Output = Option<Db>>,
{
    let (mut sums, mut failed) = ([0; 3], Vec::new());
    for seed in super::seeds() {
        let Some(db) = open().await else {
            return;
        };
        match tokio::spawn(check_seed(seed, db)).await {
            Ok(counts) => sums.iter_mut().zip(counts).for_each(|(sum, n)| *sum += n),
            Err(_) => failed.push(seed),
        }
    }
    println!("{dialect}: met, not met, undecided {sums:?}");
    assert!(failed.is_empty(), "{dialect}: {failed:?}");
    assert!(sums[0] > 100 && sums[1] > 100, "{sums:?}");
}

/// Every answer `met_by` gives is SQL's, over rows and filters with NULL in
/// every position.
#[tokio::test(flavor = "multi_thread")]
async fn sqlite_decides_as_met_by() {
    check("sqlite", || async { Some(Db::sqlite().await) }).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread")]
async fn postgres_decides_as_met_by() {
    check("postgres", || Db::postgres("met_by")).await;
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A time as anyone may spell it, most of them right.
fn spelling(rng: &mut Rng) -> String {
    let year = match rng.below(6) {
        0 => rng.below(12),
        1 => 9_990 + rng.below(12),
        2 => 1_890 + rng.below(120),
        3 => 100 * rng.below(100),
        _ => rng.below(10_000),
    };
    let month = rng.below(13) + usize::from(rng.chance(95));
    let day = *rng.pick(&[1, 28, 29, 30, 31, 15, 0, 9]);
    let hour = *rng.pick(&[0, 1, 12, 23, 23, 24, 7]);
    let minute = *rng.pick(&[0, 0, 30, 59, 59, 60]);
    let second = *rng.pick(&[0, 0, 0, 1, 59, 59, 60, 61]);
    let fraction = *rng.pick(&[
        "", "", "", ".5", ".50", ".000001", ".999999", ".9999995", ".1234567", ".", ".0",
    ]);
    let zone = match rng.below(12) {
        0 => "z".to_string(),
        1 => String::new(),
        2 => "-00:00".to_string(),
        3 => "+0530".to_string(),
        4 => " +01".to_string(),
        5 => "+01:02:03".to_string(),
        6 | 7 => "Z".to_string(),
        8 => format!("{}{:02}", rng.pick(&["+", "-"]), rng.below(17)),
        _ => format!(
            "{}{:02}:{:02}",
            rng.pick(&["+", "-"]),
            rng.below(17),
            rng.below(61)
        ),
    };
    let separator = rng.pick(&["T", "T", "T", " ", " ", "t", "  "]);
    let era = if rng.chance(3) { " BC" } else { "" };
    format!("{year:04}-{month:02}-{day:02}{separator}{hour:02}:{minute:02}:{second:02}{fraction}{zone}{era}")
}

/// `instant` reads a spelling as Postgres does or not at all, and the cursor
/// that the list rules write of it is the same instant.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn an_instant_is_that_of_postgres() {
    let Some(db) = Db::postgres("instants").await else {
        return;
    };
    let schema = schema();
    let list = LiveList::new(
        schema,
        TableSqlDialect::Postgres,
        &FilterExpr::And(Vec::new()),
        &[("seen_at", "asc")],
        1,
        0,
    )
    .expect("a list");
    let mut rng = Rng::new(7);
    let mut read = 0;
    let mut valid = 0;
    let mut unread = 0;
    let count = |sql: String| -> &'static str { Box::leak(sql.into_boxed_str()) };
    for _ in 0..20 {
        let mut rows = Vec::new();
        let mut others = Vec::new();
        let spelled = (0..2_000).map(|_| spelling(&mut rng));
        let spelled: Vec<String> = spelled.chain(TIMES.map(String::from)).collect();
        for text in spelled {
            let mut row = RowValues::new();
            row.insert("seen_at", RowValue::String(text.clone()));
            row.insert("key0", RowValue::String("k".into()));
            let Some(place) = list.place(|column| row.get(column)) else {
                others.push(format!("({})", quoted(&text)));
                continue;
            };
            let RowValue::I64(instant) = place[0] else {
                panic!("an instant");
            };
            let gone = RowChange {
                key: RowKey::new([("key0", RowValue::String("k".into()))]),
                row: None,
            };
            let edit = list.change(&[place], &gone, Some(false)).expect("an edit");
            // seen_at > lit OR seen_at IS NULL is the first way behind.
            let cursor = format!("{:?}", edit.next.expect("the next row"));
            let from = cursor.find("String(\"").expect("a literal") + 8;
            let to = from + cursor[from..].find('"').expect("its end");
            let cursor = &cursor[from..to];
            rows.push(format!(
                "({}, {instant}, {})",
                quoted(&text),
                quoted(cursor)
            ));
        }
        read += rows.len();
        unread += others.len();
        let rows = rows.join(", ");
        let wrong = db
            .scalar_i64(count(format!(
                "SELECT count(*) FROM (VALUES {rows}) v(t, n, c) WHERE CASE \
                 WHEN pg_input_is_valid(t, 'timestamptz') THEN \
                 extract(epoch from t::timestamptz) * 1000000 + 2440588::numeric * 86400000000 <> n \
                 OR c::timestamptz <> t::timestamptz ELSE false END"
            )))
            .await;
        if wrong > 0 {
            db.execute(format!(
                "DO $$ DECLARE bad text; BEGIN SELECT string_agg(t || ' ' || n || ' ' || c, E'\\n') \
                 INTO bad FROM (VALUES {rows}) v(t, n, c) WHERE CASE \
                 WHEN pg_input_is_valid(t, 'timestamptz') THEN \
                 extract(epoch from t::timestamptz) * 1000000 + 2440588::numeric * 86400000000 <> n \
                 OR c::timestamptz <> t::timestamptz ELSE false END; \
                 RAISE EXCEPTION '%', bad; END $$"
            ))
            .await;
        }
        valid += db
            .scalar_i64(count(format!(
                "SELECT count(*) FROM (VALUES {rows}) v(t, n, c) \
                 WHERE pg_input_is_valid(t, 'timestamptz')"
            )))
            .await;
    }
    println!("{read} read, {valid} of them Postgres takes, {unread} not read");
    assert!(valid > 5_000);
}

/// What a fresh query of `document` lists, and what a live one shows once it
/// had time to wake for `written`.
#[cfg(feature = "postgres")]
async fn fresh_and_live(db: &Db, arguments: &str, written: RowValues) -> (String, String) {
    let schema = schema();
    db.create_tables([schema]).await;
    let catalog = ReadModelCatalog::new("review").table_schema(schema.clone());
    let engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("a catalog")
        .identity(IdentityConfig::dev_headers())
        .statement_timeout(Duration::from_secs(60))
        .change_stream(db.read_model_changes())
        .roles(&["reader"])
        .permission::<Listed>("reader", read().all_columns())
        .build()
        .expect("an engine");
    let session = session("reader", "a");
    let query = format!("{TABLE}{arguments} {{ key0 }}");
    let mut frames = engine.execute_stream(
        &session,
        Request::new(format!("subscription {{ {query} }}")),
    );
    let first = frames.next().await.expect("the first frame");
    let mut shown = first.data.to_string();
    write(db, vec![upsert(schema, "row", written)]).await;
    while let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(3), frames.next()).await {
        shown = frame.data.to_string();
    }
    let fresh = engine
        .execute(&session, Request::new(format!("{{ {query} }}")))
        .await;
    (fresh.data.to_string(), shown)
}

/// Text that names no instant of its own is one value when it is written and
/// another when it is compared, so equal text is no equal instant.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn a_time_that_moves_wakes_a_live_read() {
    for condition in [r#"_lt: "now""#, r#"_neq: "now""#, r#"_nin: ["now"]"#] {
        let Some(db) = Db::postgres("a moving time").await else {
            return;
        };
        let mut row = RowValues::new();
        row.insert("seen_at", RowValue::String("now".into()));
        let where_ = format!("(where: {{ seen_at: {{ {condition} }} }})");
        let (fresh, live) = fresh_and_live(&db, &where_, row).await;
        assert!(fresh.contains("row"), "{condition}: {fresh}");
        assert_eq!(live, fresh, "{condition}");
    }
}
