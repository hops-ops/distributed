//! Independent review of row routing: random schemas, policies, reads and
//! commits, checked commit by commit without a clock.
//!
//! Unlike `tests/graphql/graphql_live_oracle` this one asks the hub directly:
//! after each commit a read that was not woken (or that decided the change
//! does not touch it) must still show what a fresh execution returns. A read
//! that is not touched keeps what it held, however old, as a producer does.
//! No debounce is waited for, so thousands of seeds fit in minutes.
//!
//! It also makes what the oracle does not: composite, unsigned and
//! unroutable keys, self-referential relationships, several relationships
//! between the same two tables, keys referenced by `references`, columns whose
//! field has another name, one relationship selected twice in one object,
//! lists past the alternatives limit, three levels of nesting, keys that
//! differ in case, trailing space or NUL.
//!
//! ```text
//! REVIEW_SEEDS=2000 cargo test … --lib -- routing_tests::review::random --nocapture
//! REVIEW_SEED=7 …
//! ```

use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::*;
use crate::graphql::compile::{
    compile_query, CompileError, QueryPlan, RootKind, SelectionNode, SqlPlan,
};
use crate::graphql::execute::execute_plan;
use crate::graphql::filter::{claim, col, rel, CmpOp, LitValue, Operand};
use crate::graphql::live_engine::{all_rows, HeldRows};
use crate::read_model::RelationalReadModelIncludes;
use crate::table::{
    ColumnType, PrimaryKey, RelationshipDef, RelationshipKind, TableColumn, TableIndex, TableKind,
    TableSchema, TableStoreError,
};

struct Rng {
    state: u64,
    /// Conditions are mostly equalities, which route a change to few reads.
    narrow: bool,
}

impl Rng {
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Names a generated model for `GraphqlEngineBuilder::permission`, which reads
/// only the name.
#[derive(Clone, Debug)]
struct Row<const N: usize>;

static NAMED: LazyLock<Vec<TableSchema>> =
    LazyLock::new(|| (0..4).map(|n| empty_table(&format!("t{n}"))).collect());

impl<const N: usize> RelationalReadModel for Row<N> {
    fn schema() -> &'static TableSchema {
        &NAMED[N]
    }
    fn primary_key(&self) -> Result<RowKey, TableStoreError> {
        unreachable!()
    }
    fn to_row(&self) -> Result<RowValues, TableStoreError> {
        unreachable!()
    }
    fn from_row(_: RowValues) -> Result<Self, TableStoreError> {
        unreachable!()
    }
}

impl<const N: usize> RelationalReadModelIncludes for Row<N> {
    fn hydrate_include(&mut self, _: &str, _: Vec<RowValues>) -> Result<(), TableStoreError> {
        unreachable!()
    }
    fn include_rows(&self, _: &str) -> Result<Vec<RowValues>, TableStoreError> {
        unreachable!()
    }
    fn include_target_schema(_: &str) -> Result<&'static TableSchema, TableStoreError> {
        unreachable!()
    }
}

fn empty_table(name: &str) -> TableSchema {
    TableSchema {
        model_name: name.to_uppercase(),
        table_name: name.into(),
        columns: Vec::new(),
        primary_key: PrimaryKey::new(Vec::<String>::new()),
        version_column: Some("_sourced_version".into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
}

fn column(field: &str, name: &str, kind: ColumnType, nullable: bool) -> TableColumn {
    TableColumn {
        nullable,
        ..TableColumn::new(field, name, kind)
    }
}

fn base_table(rng: &mut Rng, n: usize) -> TableSchema {
    use ColumnType::*;
    let mut table = empty_table(&format!("t{n}"));
    let keys: &[(&str, ColumnType)] = match rng.below(12) {
        0..=4 => &[("id", Text)],
        5 | 6 => &[("id", Integer)],
        7 => &[("id", UnsignedInteger)],
        8 => &[("ka", Text), ("kb", Integer)],
        9 => &[("kb", Text), ("ka", Text)],
        10 => &[("ka", Text), ("kb", Boolean)],
        _ => &[("id", Timestamp)],
    };
    for (name, kind) in keys {
        table.columns.push(TableColumn {
            primary_key: true,
            ..column(name, name, kind.clone(), false)
        });
    }
    table.primary_key = PrimaryKey::new(keys.iter().map(|(name, _)| *name));
    // The field of one column is the name of another.
    for (field, name, kind, share) in [
        ("owner", "owner", Text, 100),
        ("level", "rank", Integer, 90),
        ("rank", "level", Integer, 60),
        ("flag", "flag", Boolean, 70),
        ("size", "size", UnsignedInteger, 30),
        ("score", "score", Float, 40),
        ("seen", "seen", Timestamp, 40),
        ("doc", "doc", Json, 25),
        ("note", "note", Text, 50),
    ] {
        if rng.chance(share) {
            table
                .columns
                .push(column(field, name, kind, rng.chance(60)));
        }
    }
    if rng.chance(30) {
        table.columns.push(column("slug", "slug", Text, false));
        table.indexes.push(TableIndex {
            unique: true,
            ..TableIndex::new(["slug"])
        });
    }
    table
}

fn relationship(
    field: String,
    kind: RelationshipKind,
    target: usize,
    foreign_key: &[String],
) -> RelationshipDef {
    RelationshipDef {
        references: None,
        field_name: field,
        kind,
        target_model: format!("T{target}"),
        foreign_key: Some(foreign_key.join(",")),
        through: None,
        target_foreign_key: None,
    }
}

fn schemas(rng: &mut Rng) -> Vec<&'static TableSchema> {
    let count = 2 + rng.below(3);
    let mut tables: Vec<_> = (0..count).map(|n| base_table(rng, n)).collect();
    // (child, parent, the child's columns), for those that refer to a primary key.
    let mut links: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for link in 0..2 + rng.below(4) {
        let (child, parent) = (rng.below(count), rng.below(count));
        let by_slug = rng.chance(40)
            && tables[parent]
                .columns
                .iter()
                .any(|c| c.column_name == "slug");
        let keys = match by_slug {
            true => vec!["slug".to_string()],
            false => tables[parent].primary_key.columns.clone(),
        };
        let mut foreign: Vec<String> = Vec::new();
        for (at, key) in keys.iter().enumerate() {
            let kind = tables[parent]
                .columns
                .iter()
                .find(|c| c.column_name == *key)
                .unwrap()
                .column_type
                .clone();
            let known: Vec<String> = tables[child]
                .columns
                .iter()
                .filter(|c| c.column_type == kind && c.column_name != "slug")
                .map(|c| c.column_name.clone())
                .filter(|name| !foreign.contains(name))
                .collect();
            if !known.is_empty() && rng.chance(25) {
                foreign.push(rng.pick(&known).clone());
            } else {
                let name = format!("fk{link}_{at}");
                let nullable = rng.chance(60);
                tables[child]
                    .columns
                    .push(column(&name, &name, kind, nullable));
                foreign.push(name);
            }
        }
        let references = by_slug.then(|| "slug".to_string());
        tables[child].relationships.push(RelationshipDef {
            references: references.clone(),
            ..relationship(
                format!("up{link}"),
                RelationshipKind::BelongsTo,
                parent,
                &foreign,
            )
        });
        tables[parent].relationships.push(RelationshipDef {
            references,
            ..relationship(
                format!("down{link}"),
                RelationshipKind::HasMany,
                child,
                &foreign,
            )
        });
        if !by_slug {
            links.push((child, parent, foreign));
        }
    }
    for (a, (through, source, from)) in links.iter().enumerate() {
        for (b, (same, target, to)) in links.iter().enumerate() {
            if a != b && through == same && rng.chance(50) {
                tables[*source].relationships.push(RelationshipDef {
                    through: Some(format!("t{through}")),
                    target_foreign_key: Some(to.join(",")),
                    ..relationship(
                        format!("many{a}_{b}"),
                        RelationshipKind::ManyToMany,
                        *target,
                        from,
                    )
                });
            }
        }
    }
    for table in &mut tables {
        for at in 0..table.columns.len() {
            let name = table.columns[at].column_name.clone();
            if table.columns[at].column_type != ColumnType::Json && rng.chance(55) {
                table.indexes.push(TableIndex::new([name]));
            }
        }
    }
    tables
        .into_iter()
        .map(|table| &*Box::leak(Box::new(table)))
        .collect()
}

const TEXTS: [&str; 7] = ["r0", "r1", "r2", "R1", "r1 ", "\u{e9}", ""];
const INTS: [i64; 5] = [0, 1, 2, -1, 9_007_199_254_740_993];
const FLOATS: [f64; 6] = [0.0, -0.0, 0.1, 1.5, 0.30000000000000004, 1e300];
const TIMES: [&str; 5] = [
    "2026-01-01T00:00:00Z",
    "2026-01-01T01:00:00+01:00",
    "2026-01-02T00:00:00Z",
    "2026-01-01T00:00:00.5Z",
    "2026-01-02 00:00:00+00",
];

fn json_value(rng: &mut Rng) -> Json {
    rng.pick(&[
        json!(null),
        json!("x"),
        json!(1),
        json!(1.0),
        json!({"a": 1, "b": [null]}),
        json!(true),
    ])
    .clone()
}

/// A stored value of the type.
fn present(rng: &mut Rng, column: &TableColumn, sqlite: bool) -> RowValue {
    if column.column_name == "slug" {
        return RowValue::String(format!("r{}", rng.below(6)));
    }
    match &column.column_type {
        ColumnType::Text if sqlite && rng.chance(3) => RowValue::String("r\u{0}1".into()),
        ColumnType::Text => {
            // Most of them match something.
            let most = if rng.chance(75) { 3 } else { TEXTS.len() };
            RowValue::String(TEXTS[rng.below(most)].into())
        }
        ColumnType::Boolean => RowValue::Bool(rng.chance(50)),
        ColumnType::Integer => {
            let most = if rng.chance(80) { 3 } else { INTS.len() };
            RowValue::I64(INTS[rng.below(most)])
        }
        ColumnType::UnsignedInteger => match rng.below(5) {
            0 => RowValue::U64(i64::MAX as u64),
            1 => RowValue::I64(rng.below(3) as i64),
            _ => RowValue::U64(rng.below(3) as u64),
        },
        // Postgres: see `a_float_is_stored_as_written`.
        ColumnType::Float if sqlite && rng.chance(20) => RowValue::I64(rng.below(3) as i64),
        ColumnType::Float => RowValue::F64(*rng.pick(&FLOATS)),
        ColumnType::Timestamp => RowValue::String(rng.pick(&TIMES).to_string()),
        ColumnType::Json => RowValue::Json(json_value(rng)),
        other => unreachable!("{other:?}"),
    }
}

fn claims(rng: &mut Rng) -> Vec<(&'static str, String)> {
    let mut text = || TEXTS[rng.below(4)].to_string();
    vec![
        ("x-a", text()),
        ("x-b", text()),
        ("x-int", INTS[rng.below(4)].to_string()),
        ("x-size", rng.below(3).to_string()),
        (
            "x-float",
            ["0", "0.1", "1.5", "NaN", "inf"][rng.below(5)].to_string(),
        ),
        (
            "x-bool",
            ["true", "0", "FALSE", "1"][rng.below(4)].to_string(),
        ),
        ("x-time", rng.pick(&TIMES).to_string()),
    ]
}

fn operand(rng: &mut Rng, column: &TableColumn, op: Option<CmpOp>) -> Operand {
    let json = column.column_type == ColumnType::Json;
    if op.is_none() && rng.chance(4) {
        return LitValue::Null.into();
    }
    if !json && rng.chance(65) {
        return claim(match &column.column_type {
            ColumnType::Text => *rng.pick(&["x-a", "x-b"]),
            ColumnType::Integer => *rng.pick(&["x-int", "x-size"]),
            ColumnType::UnsignedInteger => "x-size",
            ColumnType::Float => "x-float",
            ColumnType::Boolean => "x-bool",
            _ => "x-time",
        })
        .into();
    }
    Operand::Lit(match present(rng, column, false) {
        RowValue::String(text) => LitValue::String(text),
        RowValue::Bool(value) => LitValue::Bool(value),
        RowValue::I64(value) => LitValue::I64(value),
        RowValue::U64(value) => LitValue::I64(value as i64),
        RowValue::F64(value) => LitValue::F64(value),
        RowValue::Json(value) => LitValue::Json(value),
        other => unreachable!("{other:?}"),
    })
}

/// Any column, or mostly one whose equality is looked up.
fn pick_column(rng: &mut Rng, table: &TableSchema) -> TableColumn {
    let equal = |column: &&TableColumn| {
        use ColumnType::*;
        matches!(
            column.column_type,
            Text | Integer | Boolean | UnsignedInteger
        )
    };
    let looked_up: Vec<_> = table.columns.iter().filter(equal).collect();
    if rng.narrow && !looked_up.is_empty() && rng.chance(90) {
        return (*rng.pick(&looked_up)).clone();
    }
    rng.pick(&table.columns).clone()
}

fn policy(
    rng: &mut Rng,
    tables: &[&'static TableSchema],
    table: usize,
    depth: usize,
) -> FilterExpr {
    if depth > 0 && rng.chance(65) {
        let way = match rng.below(8) {
            4 if rng.narrow => 5,
            way => way,
        };
        return match way {
            0 | 1 => FilterExpr::And(
                (0..2 + rng.below(2))
                    .map(|_| policy(rng, tables, table, depth - 1))
                    .collect(),
            ),
            2 | 3 => FilterExpr::Or(
                (0..2 + rng.below(2))
                    .map(|_| policy(rng, tables, table, depth - 1))
                    .collect(),
            ),
            4 => FilterExpr::Not(Box::new(policy(rng, tables, table, depth - 1))),
            _ if tables[table].relationships.is_empty() => policy(rng, tables, table, depth - 1),
            _ => {
                let through = rng.pick(&tables[table].relationships);
                let target = table_of(&through.target_model);
                rel(&through.field_name, policy(rng, tables, target, depth - 1))
            }
        };
    }
    let column = pick_column(rng, tables[table]);
    let name = column.column_name.clone();
    if rng.narrow && rng.chance(85) {
        return col(&name).eq(operand(rng, &column, Some(CmpOp::Eq)));
    }
    match rng.below(12) {
        0 => return col(&name).is_null(rng.chance(50)),
        1 | 2 if column.column_type != ColumnType::Json => {
            let values: Vec<_> = (0..rng.below(4))
                .map(|_| operand(rng, &column, None))
                .collect();
            return FilterExpr::In {
                column: name,
                values,
                negated: rng.chance(40),
            };
        }
        3 if column.column_type == ColumnType::Text => {
            return match rng.chance(50) {
                true => col(&name).like(*rng.pick(&["r%", "%1", "_1", "R%"])),
                false => col(&name).ilike(*rng.pick(&["r%", "%1", "_1", "R%"])),
            }
        }
        _ => {}
    }
    use CmpOp::*;
    let op = match column.column_type {
        ColumnType::Json => *rng.pick(&[Eq, Neq]),
        _ => *rng.pick(&[Eq, Eq, Eq, Eq, Neq, Gt, Gte, Lt, Lte]),
    };
    FilterExpr::Cmp {
        rhs: operand(rng, &column, Some(op)),
        column: name,
        op,
    }
}

fn table_of(model: &str) -> usize {
    model[1..].parse().unwrap()
}

fn literal(rng: &mut Rng, column: &TableColumn) -> Json {
    if column.column_type == ColumnType::Float && rng.chance(20) {
        return json!(rng.below(3));
    }
    match present(rng, column, false) {
        RowValue::I64(value) if rng.chance(30) => json!(value.to_string()),
        value => value.into_json(),
    }
}

/// A filter for `table`, often one that was used before: reads that ask for the
/// same, and one read that asks for it twice.
fn filter(rng: &mut Rng, tables: &[&'static TableSchema], table: usize, depth: usize) -> Json {
    thread_local! {
        static USED: std::cell::RefCell<Vec<(u64, usize, Json)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let seed = tables[0] as *const _ as u64;
    if rng.chance(20) {
        let used = USED.with_borrow(|used| {
            let known: Vec<_> = used
                .iter()
                .filter(|(s, t, _)| (*s, *t) == (seed, table))
                .collect();
            (!known.is_empty()).then(|| rng.pick(&known).2.clone())
        });
        if let Some(mut used) = used {
            if rng.chance(50) {
                other_values(rng, &mut used);
            }
            return used;
        }
    }
    let new = new_filter(rng, tables, table, depth);
    USED.with_borrow_mut(|used| {
        used.retain(|(s, _, _)| *s == seed);
        used.push((seed, table, new.clone()));
    });
    new
}

/// The same form of a filter, comparing to other values.
fn other_values(rng: &mut Rng, filter: &mut Json) {
    match filter {
        Json::Object(members) => members.values_mut().for_each(|v| other_values(rng, v)),
        Json::Array(items) => items.iter_mut().for_each(|v| other_values(rng, v)),
        Json::String(text) if TEXTS[..4].contains(&text.as_str()) => {
            *text = rng.pick(&TEXTS[..4]).to_string();
        }
        Json::Number(number) if number.as_i64().is_some_and(|n| (0..3).contains(&n)) => {
            *filter = json!(rng.below(3));
        }
        _ => {}
    }
}

fn new_filter(rng: &mut Rng, tables: &[&'static TableSchema], table: usize, depth: usize) -> Json {
    if depth > 0 && rng.chance(60) {
        let mut inner = |rng: &mut Rng| filter(rng, tables, table, depth - 1);
        let way = match rng.below(8) {
            3 if rng.narrow => 4,
            way => way,
        };
        return match way {
            0 => json!({ "_and": [inner(rng), inner(rng)] }),
            1 | 2 => json!({ "_or": [inner(rng), inner(rng)] }),
            3 => json!({ "_not": inner(rng) }),
            _ if tables[table].relationships.is_empty() => inner(rng),
            _ => {
                let through = rng.pick(&tables[table].relationships);
                let target = table_of(&through.target_model);
                let field = &through.field_name;
                json!({ field: filter(rng, tables, target, depth - 1) })
            }
        };
    }
    match rng.below(40) {
        0 => return json!({}),
        1 => return json!({ "_or": [] }),
        2 => return json!({ "_and": [] }),
        3 => return json!({ "_not": {} }),
        _ => {}
    }
    let column = pick_column(rng, tables[table]);
    let name = &column.column_name;
    let json = column.column_type == ColumnType::Json;
    let way = match rng.below(14) {
        1 => 1,
        way if rng.narrow && way < 9 => 9,
        way => way,
    };
    let comparison = match way {
        0 => json!({ "_is_null": rng.chance(50) }),
        1..=3 if !json => {
            // Past 64 values a condition is not split into alternatives.
            let length = *rng.pick(&[0, 1, 2, 2, 3, 63, 64, 65]);
            // The first of a long list match nothing.
            let values = (0..length).map(|n| match &column.column_type {
                ColumnType::Text if n + 4 < length => json!(format!("none-{n}")),
                ColumnType::Integer if n + 4 < length => json!(1_000 + n),
                _ => literal(rng, &column),
            });
            let values: Vec<_> = values.collect();
            json!({ *rng.pick(&["_in", "_in", "_in", "_nin"]): values })
        }
        4 if column.column_type == ColumnType::Text => {
            let operator = *rng.pick(&["_like", "_ilike", "_icontains"]);
            json!({ operator: *rng.pick(&["r%", "%1", "_", "R1"]) })
        }
        5 if !json => json!({
            "_gte": literal(rng, &column),
            "_lte": literal(rng, &column),
        }),
        6 if !json => {
            let operator = *rng.pick(&["_gt", "_gte", "_lt", "_lte"]);
            json!({ operator: literal(rng, &column) })
        }
        7 => json!({ "_neq": literal(rng, &column) }),
        8 => json!({ "_eq": null }),
        _ => json!({ "_eq": literal(rng, &column) }),
    };
    json!({ name: comparison })
}

fn node(key: String, field: &str, children: Vec<SelectionNode>) -> SelectionNode {
    SelectionNode {
        response_key: key,
        field_name: field.into(),
        args: BTreeMap::new(),
        children,
    }
}

fn arguments(
    rng: &mut Rng,
    tables: &[&'static TableSchema],
    table: usize,
    window: bool,
) -> BTreeMap<String, Value> {
    let mut args = BTreeMap::new();
    let mut set = |name: &str, value: Json| {
        args.insert(name.to_string(), Value::from_json(value).unwrap());
    };
    if rng.chance(55) {
        let depth = rng.below(4);
        set("where", filter(rng, tables, table, depth));
    }
    if window && rng.chance(50) {
        let entries: Vec<_> = (0..1 + rng.below(2))
            .map(|_| {
                let column = &rng.pick(&tables[table].columns).column_name;
                let direction = *rng.pick(&["asc", "desc", "asc_nulls_last", "desc_nulls_last"]);
                json!({ column: direction })
            })
            .collect();
        set("order_by", json!(entries));
    }
    if window && rng.chance(50) {
        set("limit", json!(rng.below(4)));
        if rng.chance(12) {
            set("offset", json!(1 + rng.below(2)));
        }
    }
    args
}

/// Children of an object of `table`.
fn fields(
    rng: &mut Rng,
    tables: &[&'static TableSchema],
    table: usize,
    depth: usize,
) -> Vec<SelectionNode> {
    let mut children = Vec::new();
    for column in &tables[table].columns {
        if rng.chance(35) {
            let key = format!("c{}", children.len());
            children.push(node(key, &column.column_name, Vec::new()));
        }
    }
    let relationships = &tables[table].relationships;
    if depth > 0 && !relationships.is_empty() {
        for _ in 0..rng.below(4) {
            let through = rng.pick(relationships);
            let target = table_of(&through.target_model);
            let many = through.kind != RelationshipKind::BelongsTo;
            let key = format!("r{}", children.len());
            if many && rng.chance(45) {
                let mut child = aggregate(rng, tables, target, depth - 1);
                child.response_key = key;
                child.field_name = format!("{}_aggregate", through.field_name);
                children.push(child);
            } else {
                let mut child = node(
                    key,
                    &through.field_name,
                    fields(rng, tables, target, depth - 1),
                );
                if many {
                    child.args = arguments(rng, tables, target, true);
                }
                children.push(child);
            }
        }
    }
    if children.is_empty() {
        let name = &tables[table].columns[0].column_name;
        children.push(node("c".into(), name, Vec::new()));
    }
    children
}

fn aggregate(
    rng: &mut Rng,
    tables: &[&'static TableSchema],
    table: usize,
    depth: usize,
) -> SelectionNode {
    let count = |n: usize| {
        let counts = (0..n).map(|n| node(format!("n{n}"), "count", Vec::new()));
        counts.collect::<Vec<_>>()
    };
    let mut children = Vec::new();
    for _ in 0..1 + rng.below(3) {
        let key = format!("a{}", children.len());
        children.push(match rng.chance(65) {
            true => node(key, "aggregate", count(1 + rng.below(2))),
            false => node(key, "nodes", fields(rng, tables, table, depth)),
        });
    }
    SelectionNode {
        args: arguments(rng, tables, table, true),
        ..node(String::new(), "", children)
    }
}

fn describe(node: &SelectionNode) -> String {
    let args: Vec<_> = node
        .args
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    let children: Vec<_> = node.children.iter().map(describe).collect();
    format!(
        "{}:{}({}){{{}}}",
        node.response_key,
        node.field_name,
        args.join(", "),
        children.join(" ")
    )
}

fn random_row(rng: &mut Rng, schema: &TableSchema, sqlite: bool) -> RowValues {
    let mut row = RowValues::new();
    for column in &schema.columns {
        // Some writers leave a nullable column out.
        if column.nullable && rng.chance(8) {
            continue;
        }
        let value = match column.nullable && rng.chance(18) {
            true => RowValue::Null,
            false => present(rng, column, sqlite),
        };
        row.insert(&column.column_name, value);
    }
    row
}

fn key_of(schema: &TableSchema, row: &RowValues) -> RowKey {
    let columns = schema.primary_key.columns.iter();
    RowKey::new(columns.map(|name| (name.clone(), row.get(name).unwrap().clone())))
}

fn mutation(rng: &mut Rng, schema: &'static TableSchema, sqlite: bool) -> TableMutation {
    let values = random_row(rng, schema, sqlite);
    let key = key_of(schema, &values);
    let expected_version = ExpectedVersion::Any;
    match rng.below(10) {
        0..=2 => TableMutation::DeleteRow(DeleteTableRowMutation {
            schema,
            key,
            expected_version,
        }),
        3..=5 => {
            let plain: Vec<_> = schema.columns.iter().filter(|c| !c.primary_key).collect();
            let mut patch = RowPatch::new();
            for _ in 0..1 + rng.below(2) {
                let column = *rng.pick(&plain);
                let value = match column.nullable && rng.chance(25) {
                    true => RowValue::Null,
                    false => present(rng, column, sqlite),
                };
                patch = patch.set(&column.column_name, value);
            }
            TableMutation::PatchRow(PatchTableRowMutation {
                schema,
                key,
                patch,
                expected_version,
                mode: PatchMode::UpdateExisting,
            })
        }
        _ => TableMutation::UpsertRow(TableRowMutation {
            schema,
            key,
            values,
            expected_version,
            mode: RowWriteMode::Upsert,
        }),
    }
}

/// A live read as its producer keeps it.
pub(super) struct Live {
    pub(super) plan: Arc<SqlPlan>,
    pub(super) changes: Changes,
    pub(super) held: Option<HeldRows>,
    pub(super) shows: Json,
    pub(super) about: String,
}

impl Live {
    pub(super) fn query(&self) -> &SqlPlan {
        self.plan
            .routed
            .as_ref()
            .map_or(&self.plan, |routed| &routed.query)
    }

    pub(super) fn interest(&self) -> Interest {
        match (&self.plan.routed, &self.held) {
            (Some(routed), Some(held)) => routed.rows.interest(held),
            _ => Interest::tables(&self.plan.tables_touched),
        }
    }

    pub(super) fn touched_by(&self, change: &ReadModelChange) -> bool {
        match (&self.plan.routed, &self.held) {
            (Some(routed), Some(held)) => routed.rows.touched_by(held, change),
            _ => names_a_table(change, &self.plan.tables_touched),
        }
    }
}

pub(super) async fn run(
    inner: &EngineInner,
    plan: &SqlPlan,
    about: &str,
) -> (Json, Option<HeldRows>) {
    let executed = execute_plan(inner, &inner.pool, true, plan, None)
        .await
        .unwrap_or_else(|error| panic!("{error}\n{about}\n{}\n{:?}", plan.sql, plan.binds));
    (executed.value.into_json().unwrap(), executed.held)
}

#[derive(Debug, Default)]
struct Seen {
    reads: usize,
    routed: usize,
    held: usize,
    commits: usize,
    refused: usize,
    /// Read and commit pairs: the commit changed what the read shows, …
    news: usize,
    /// … or did not and was not offered to it, …
    unoffered: usize,
    /// … or was offered and declined, …
    declined: usize,
    /// … or executed for nothing.
    vain: usize,
}

const ROLES: [&str; 3] = ["a", "b", "c"];

fn build(
    rng: &mut Rng,
    tables: &[&'static TableSchema],
    pool: GraphqlPool,
    log: &mut String,
) -> GraphqlEngine {
    let mut builder = GraphqlEngine::builder(pool)
        .identity(IdentityConfig::dev_headers())
        .roles(&ROLES)
        .max_rows(u64::MAX);
    for table in tables {
        builder = builder.register_schema_exposed((*table).clone()).unwrap();
    }
    for role in ROLES {
        for n in 0..tables.len() {
            let mut grant = read().all_columns().aggregations();
            if rng.chance(75) {
                let depth = rng.below(4);
                let rows = policy(rng, tables, n, depth);
                log.push_str(&format!("role {role} t{n}: {rows:?}\n"));
                grant = grant.rows(rows);
            }
            builder = match n {
                0 => builder.permission::<Row<0>>(role, grant),
                1 => builder.permission::<Row<1>>(role, grant),
                2 => builder.permission::<Row<2>>(role, grant),
                _ => builder.permission::<Row<3>>(role, grant),
            };
        }
    }
    builder
        .build()
        .unwrap_or_else(|error| panic!("{error:?}\n{log}"))
}

/// Append what ordinary queries return to the file `REVIEW_DUMP` names, to be
/// compared with what another build of the compiler returns: the list, an
/// aggregate and a row by its key.
async fn dump(
    inner: &EngineInner,
    session: &Session,
    seed: u64,
    schema: &TableSchema,
    list: SelectionNode,
) {
    use std::io::Write;
    let Ok(path) = std::env::var("REVIEW_DUMP") else {
        return;
    };
    let role = session.get(ROLE_KEY).unwrap();
    let count = node("n".into(), "count", Vec::new());
    let nodes = SelectionNode {
        args: BTreeMap::new(),
        response_key: "nodes".into(),
        field_name: "nodes".into(),
        ..list.clone()
    };
    let aggregate = SelectionNode {
        children: vec![node("a".into(), "aggregate", vec![count]), nodes],
        ..list.clone()
    };
    let mut kinds = vec![
        (RootKind::List, list.clone()),
        (RootKind::Aggregate, aggregate),
    ];
    if schema.primary_key.columns == ["id"] {
        for id in [
            json!("r0"),
            json!("r1"),
            json!(0),
            json!(1),
            json!(TIMES[0]),
        ] {
            let mut row = list.clone();
            row.args.retain(|name, _| name == "where");
            row.args.insert("id".into(), Value::from_json(id).unwrap());
            kinds.push((RootKind::ByPk, row));
        }
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    let mut file = file.unwrap();
    for (kind, selection) in kinds {
        let about = format!("{seed}\t{role}\t{}", describe(&selection));
        let shows = match compile_query(inner, session, role, &schema.model_name, kind, &selection)
        {
            Ok(QueryPlan::Sql(plan)) => {
                match execute_plan(inner, &inner.pool, true, &plan, None).await {
                    Ok(executed) => executed.value.into_json().unwrap().to_string(),
                    Err(error) => format!("execution failed: {error}"),
                }
            }
            Ok(_) => unreachable!(),
            Err(error) => format!("refused: {error}"),
        };
        writeln!(file, "{about}\t{shows}").unwrap();
    }
}

async fn check_seed<S>(
    seed: u64,
    store: S,
    pool: GraphqlPool,
    registry: impl AsyncFnOnce(&S, &TableSchemaRegistry),
    sqlite: bool,
) -> Seen
where
    S: ReadModelWritePlanStore,
    S: ChangeSource,
{
    let rng = &mut Rng {
        state: seed,
        narrow: seed % 2 == 1,
    };
    let mut seen = Seen::default();
    let tables = schemas(rng);
    let mut log = format!("seed {seed}\n");
    for table in &tables {
        let columns = table.columns.iter().map(|c| {
            let (field, name, kind) = (&c.field_name, &c.column_name, &c.column_type);
            format!("{field}/{name}:{kind:?}")
        });
        let relationships = table.relationships.iter().map(|r| {
            format!(
                "{}->{} {:?} fk {:?} refs {:?} through {:?} {:?}",
                r.field_name,
                r.target_model,
                r.kind,
                r.foreign_key,
                r.references,
                r.through,
                r.target_foreign_key
            )
        });
        let indexes: Vec<_> = table.indexes.iter().map(|i| i.columns.join("+")).collect();
        log.push_str(&format!(
            "{} key {:?}\n  {}\n  {}\n  indexes {indexes:?}\n",
            table.table_name,
            table.primary_key.columns,
            columns.collect::<Vec<_>>().join(" "),
            relationships.collect::<Vec<_>>().join("\n  "),
        ));
    }
    let mut known = TableSchemaRegistry::new();
    for table in &tables {
        known.register_schema((*table).clone()).unwrap();
    }
    registry(&store, &known).await;
    let mut published = store.changes();
    let engine = build(rng, &tables, pool, &mut log);
    let inner = &engine.inner;

    for _ in 0..12 * tables.len() {
        let schema = *rng.pick(&tables);
        let values = random_row(rng, schema, sqlite);
        let plan = TableWritePlan::new(vec![TableMutation::UpsertRow(TableRowMutation {
            schema,
            key: key_of(schema, &values),
            values,
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Upsert,
        })]);
        let _ = store.commit_write_plan(plan).await;
    }
    while published.try_recv().is_ok() {}

    // As many forms as are told apart, read by somebody else.
    let mut others = Vec::new();
    if std::env::var("REVIEW_FULL").is_ok() || seed % 16 == 0 {
        for table in &tables {
            for level in 0..512_i64 {
                let form = [all_rows(), col(&table.columns[0].column_name).neq(level)];
                others.push(engine.change_hub().shape(table, form, Vec::new()));
            }
        }
    }

    let mut lives = Vec::new();
    for _ in 0..10 {
        let role = *rng.pick(&ROLES);
        let mut session = session(role, "r0", 0);
        let claims = claims(rng);
        for (claim, value) in &claims {
            session.set(*claim, value.clone());
        }
        let table = rng.below(tables.len());
        let depth = rng.below(4);
        let selection = SelectionNode {
            args: arguments(rng, &tables, table, true),
            ..node(
                "root".into(),
                &tables[table].table_name,
                fields(rng, &tables, table, depth),
            )
        };
        let about = format!("{role} {claims:?}\n{}", describe(&selection));
        let model = &tables[table].model_name;
        let compiled = compile_query(inner, &session, role, model, RootKind::Live, &selection);
        let plan = match compiled {
            Ok(QueryPlan::Sql(plan)) => plan,
            Ok(_) => unreachable!(),
            // A filter used again inside others may nest too deep for a query.
            Err(CompileError::TooDeep) => continue,
            Err(error) => panic!("{error}\n{about}\n{log}"),
        };
        let changes = engine.change_hub().changes();
        let (shows, held) = run(inner, &plan, &about).await;
        let mut live = Live {
            plan,
            changes,
            held,
            shows,
            about,
        };
        let (fresh, _) = run(inner, live.query(), &live.about).await;
        assert_eq!(live.shows, fresh, "routed and plain\n{}\n{log}", live.about);
        dump(inner, &session, seed, tables[table], selection).await;
        seen.reads += 1;
        seen.routed += usize::from(live.plan.routed.is_some());
        seen.held += usize::from(live.held.is_some());
        let interest = live.interest();
        assert!(live.changes.next(&interest).now_or_never().is_none());
        live.shows = fresh;
        lives.push(live);
    }

    for _ in 0..14 {
        let burst = 1 + usize::from(rng.chance(25));
        let mut history = String::new();
        let mut sent = 0;
        for _ in 0..burst {
            let mutations: Vec<_> = (0..1 + rng.below(4))
                .map(|_| {
                    let schema = *rng.pick(&tables);
                    mutation(rng, schema, sqlite)
                })
                .collect();
            let text = format!("{mutations:?}");
            match store
                .commit_write_plan(TableWritePlan::new(mutations))
                .await
            {
                Ok(_) => {
                    let change = published.try_recv().expect("a commit is published");
                    history.push_str(&format!("{change:?}\n"));
                    engine.change_hub().publish(change);
                    seen.commits += 1;
                    sent += 1;
                }
                Err(_) => {
                    seen.refused += 1;
                    let _ = text;
                }
            }
        }
        if sent == 0 {
            continue;
        }
        for live in &mut lives {
            let interest = live.interest();
            let (mut offered, mut touched) = (false, false);
            while let Some(offer) = live.changes.next(&interest).now_or_never() {
                let offer = offer.expect("the hub lives");
                offered = true;
                touched |= live.touched_by(&offer.change);
            }
            let (fresh, _) = run(inner, live.query(), &live.about).await;
            let news = fresh != live.shows;
            assert!(
                !news || touched,
                "MISSED WAKE (offered: {offered})\nread {}\nwas   {}\nis    {fresh}\ncommits {history}\nsql {}\nbinds {:?}\nscans {:?}\nheld {:?}\n{log}",
                live.about,
                live.shows,
                live.plan.sql,
                live.plan.binds,
                live.plan.routed.as_ref().map(|routed| &routed.rows),
                live.held,
            );
            seen.news += usize::from(news);
            seen.vain += usize::from(!news && touched);
            seen.declined += usize::from(!touched && offered);
            seen.unoffered += usize::from(!offered);
            if touched {
                live.changes.skip();
                let (shows, held) = run(inner, &live.plan, &live.about).await;
                assert_eq!(shows, fresh, "routed and plain\n{}\n{log}", live.about);
                live.shows = shows;
                live.held = held;
                let interest = live.interest();
                assert!(live.changes.next(&interest).now_or_never().is_none());
            }
        }
    }
    seen
}

trait ChangeSource {
    fn changes(&self) -> broadcast::Receiver<ReadModelChange>;
}

fn seeds() -> Vec<u64> {
    let number = |name: &str| std::env::var(name).ok().map(|n| n.parse::<u64>().unwrap());
    if let Some(seed) = number("REVIEW_SEED") {
        return vec![seed];
    }
    let first = number("REVIEW_FIRST").unwrap_or(1);
    (first..first + number("REVIEW_SEEDS").unwrap_or(60)).collect()
}

fn report(seen: &[Seen]) {
    let mut total = Seen::default();
    let seeds = seen.len();
    for seen in seen {
        total.reads += seen.reads;
        total.routed += seen.routed;
        total.held += seen.held;
        total.commits += seen.commits;
        total.refused += seen.refused;
        total.news += seen.news;
        total.unoffered += seen.unoffered;
        total.declined += seen.declined;
        total.vain += seen.vain;
    }
    println!("{seeds} seeds: {total:?}");
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;

    impl ChangeSource for crate::SqliteRepository {
        fn changes(&self) -> broadcast::Receiver<ReadModelChange> {
            self.read_model_changes()
        }
    }

    #[tokio::test]
    async fn random_reads_miss_no_commit() {
        let mut seen = Vec::new();
        let mut failed = Vec::new();
        for seed in seeds() {
            let run = tokio::spawn(async move {
                let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
                    .await
                    .unwrap();
                let pool: GraphqlPool = store.pool().clone().into();
                let bootstrap =
                    async |store: &crate::SqliteRepository, known: &TableSchemaRegistry| {
                        store.bootstrap_table_schema_for_dev(known).await.unwrap();
                    };
                check_seed(seed, store, pool, bootstrap, true).await
            });
            if seed % 100 == 0 {
                report(&seen);
            }
            match run.await {
                Ok(this) => seen.push(this),
                Err(_) => failed.push(seed),
            }
        }
        report(&seen);
        assert!(failed.is_empty(), "seeds failed: {failed:?}");
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;

    impl ChangeSource for crate::PostgresRepository {
        fn changes(&self) -> broadcast::Receiver<ReadModelChange> {
            self.read_model_changes()
        }
    }

    #[tokio::test]
    async fn random_reads_miss_no_commit() {
        let mut seen = Vec::new();
        let mut failed = Vec::new();
        for seed in seeds() {
            let Some((schema, url)) = postgres_test_schema(
                "DISTRIBUTED_TEST_POSTGRES_URL",
                "Postgres row routing",
                "live_review",
            )
            .await
            else {
                return;
            };
            let run = tokio::spawn(async move {
                let store = crate::PostgresRepository::connect_and_migrate(&url)
                    .await
                    .unwrap();
                let pool: GraphqlPool = store.pool().clone().into();
                let bootstrap =
                    async |store: &crate::PostgresRepository, known: &TableSchemaRegistry| {
                        store.bootstrap_table_schema_for_dev(known).await.unwrap();
                    };
                check_seed(seed, store, pool, bootstrap, false).await
            });
            if seed % 100 == 0 {
                report(&seen);
            }
            match run.await {
                Ok(this) => seen.push(this),
                Err(_) => failed.push(seed),
            }
            drop(schema);
        }
        report(&seen);
        assert!(failed.is_empty(), "seeds failed: {failed:?}");
    }

    /// A write binds each value by its own variant, and the driver keeps the
    /// parameter types of the first statement it prepared: a float written
    /// after an integer is read as that integer's bits. What the change then
    /// says of the row is not what the database holds.
    #[tokio::test]
    #[ignore = "review finding, not of this branch: a float is stored as another number"]
    async fn a_float_is_stored_as_written() {
        let Some((_schema, url)) = postgres_test_schema(
            "DISTRIBUTED_TEST_POSTGRES_URL",
            "Postgres floats",
            "live_review",
        )
        .await
        else {
            return;
        };
        let mut table = empty_table("t0");
        table.columns.push(TableColumn {
            primary_key: true,
            ..TableColumn::new("id", "id", ColumnType::Text)
        });
        table
            .columns
            .push(TableColumn::new("score", "score", ColumnType::Float));
        table.primary_key = PrimaryKey::new(["id"]);
        let schema: &'static TableSchema = Box::leak(Box::new(table));
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        crate::PostgresRepository::migrate_pool(&pool)
            .await
            .unwrap();
        let store = crate::PostgresRepository::new(pool.clone());
        let mut known = TableSchemaRegistry::new();
        known.register_schema(schema.clone()).unwrap();
        store.bootstrap_table_schema_for_dev(&known).await.unwrap();
        for (id, score) in [("a", RowValue::I64(2)), ("b", RowValue::F64(1.5))] {
            let mut values = RowValues::new();
            values.insert("id", RowValue::String(id.into()));
            values.insert("score", score);
            let row = TableMutation::UpsertRow(TableRowMutation {
                schema,
                key: key_of(schema, &values),
                values,
                expected_version: ExpectedVersion::Any,
                mode: RowWriteMode::Upsert,
            });
            let plan = TableWritePlan::new(vec![row]);
            store.commit_write_plan(plan).await.unwrap();
        }
        let stored: Vec<f64> = sqlx::query_scalar("SELECT score FROM t0 ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(stored, [2.0, 1.5]);
    }
}
