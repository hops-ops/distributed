//! What a seed means: tables, roles, subscribers and commits.
//!
//! Values come from small domains, so filters match, claims own rows, sort
//! keys tie and foreign keys sometimes dangle.

use std::collections::BTreeSet;
use std::time::Duration;

use distributed::graphql::{claim, col, rel, FilterExpr};
use distributed::microsvc::USER_ID_KEY;
use distributed::table::{
    ColumnType, DeleteTableRowMutation, ExpectedVersion, PatchMode, PatchTableRowMutation,
    PrimaryKey, RelationshipDef, RelationshipKind, RowKey, RowPatch, RowValue, RowValues,
    RowWriteMode, TableColumn, TableIndex, TableKind, TableMutation, TableRowMutation, TableSchema,
};
use serde_json::json;

use super::model::{Claims, Grant, Selection, State, Table};

pub const TENANT_CLAIM: &str = "x-tenant-id";
pub const LEVEL_CLAIM: &str = "x-level";

/// Rows a table can hold: every id is one of these many.
const IDS: usize = 8;
const USERS: [&str; 3] = ["u0", "u1", "u2"];
pub const TENANTS: [&str; 2] = ["a", "b"];
const LEVELS: usize = 4;
/// Case, accents and pattern characters: where text order and `_like` differ
/// between a database and a reimplementation.
const TEXTS: [&str; 6] = ["", "a", "B", "ab", "\u{e9}", "a%_"];
/// Bytes and the base64 the surface shows them as.
pub const BLOBS: [(&[u8], &str); 2] = [(b"hi", "aGk="), (b"\x00\xff", "AP8=")];

/// SplitMix64. Written out so that a seed keeps its meaning: a generator from
/// a crate may change its sequence in any release.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// One or two different items.
    fn one_or_two<T: Clone>(&mut self, mut items: Vec<T>) -> Vec<T> {
        let wanted = 1 + self.below(2);
        let mut picked = Vec::new();
        while picked.len() < wanted && !items.is_empty() {
            picked.push(items.remove(self.below(items.len())));
        }
        picked
    }
}

/// One to three tables, most of them related. With three, the last one is
/// often a join table between the first two.
///
/// A mutation holds its schema for `'static`, so each seed leaks its few.
pub fn schemas(rng: &mut Rng) -> Vec<&'static TableSchema> {
    let count = *rng.pick(&[1, 2, 2, 3, 3, 3]);
    let mut schemas: Vec<TableSchema> = (0..count).map(|n| schema(rng, n)).collect();
    if count > 1 && rng.chance(85) {
        link(rng, &mut schemas, 1, 0);
    }
    if count == 3 {
        let join = rng.chance(75);
        if join || rng.chance(50) {
            link(rng, &mut schemas, 2, 0);
        }
        if join || rng.chance(50) {
            link(rng, &mut schemas, 2, 1);
        }
        if join {
            for (source, target) in [(0, 1), (1, 0)] {
                schemas[source].relationships.push(RelationshipDef {
                    through: Some("t2".into()),
                    target_foreign_key: Some(format!("t{target}_id")),
                    ..relationship(
                        format!("joined_{target}"),
                        RelationshipKind::ManyToMany,
                        target,
                        format!("t{source}_id"),
                    )
                });
            }
        }
    }
    // An index decides whether the rows of a relationship condition are held
    // or their table is watched as a whole.
    for schema in &mut schemas {
        for column in &schema.columns[1..] {
            let indexable = !matches!(column.column_type, ColumnType::Json | ColumnType::Bytes);
            if indexable && rng.chance(60) {
                schema.indexes.push(TableIndex::new([&column.column_name]));
            }
        }
    }
    schemas
        .into_iter()
        .map(|schema| &*Box::leak(Box::new(schema)))
        .collect()
}

fn column(name: &str, kind: ColumnType, nullable: bool) -> TableColumn {
    TableColumn {
        nullable,
        ..TableColumn::new(name, name, kind)
    }
}

fn schema(rng: &mut Rng, n: usize) -> TableSchema {
    let id = rng.pick(&[ColumnType::Text, ColumnType::Text, ColumnType::Integer]);
    let mut columns = vec![
        TableColumn {
            primary_key: true,
            ..column("id", id.clone(), false)
        },
        column("owner", ColumnType::Text, rng.chance(30)),
        column("tenant", ColumnType::Text, false),
        column("is_public", ColumnType::Boolean, rng.chance(30)),
        column("level", ColumnType::Integer, rng.chance(30)),
    ];
    for (name, kind) in [
        ("note", ColumnType::Text),
        ("score", ColumnType::Float),
        ("seen_at", ColumnType::Timestamp),
        ("doc", ColumnType::Json),
        ("blob", ColumnType::Bytes),
    ] {
        if rng.chance(45) {
            columns.push(column(name, kind, rng.chance(60)));
        }
    }
    table(&format!("t{n}"), columns)
}

/// `name` in lower case, its model in upper case, keyed by `id`.
pub fn table(name: &str, columns: Vec<TableColumn>) -> TableSchema {
    TableSchema {
        model_name: name.to_uppercase(),
        table_name: name.into(),
        columns,
        primary_key: PrimaryKey::new(["id"]),
        version_column: Some("_sourced_version".into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
}

fn relationship(
    field_name: String,
    kind: RelationshipKind,
    target: usize,
    foreign_key: String,
) -> RelationshipDef {
    RelationshipDef {
        references: None,
        field_name,
        kind,
        target_model: format!("T{target}"),
        foreign_key: Some(foreign_key),
        through: None,
        target_foreign_key: None,
    }
}

/// Give `child` a foreign key to `parent`, and both sides their relationship.
fn link(rng: &mut Rng, schemas: &mut [TableSchema], child: usize, parent: usize) {
    let key = format!("t{parent}_id");
    let kind = schemas[parent].columns[0].column_type.clone();
    schemas[child]
        .columns
        .push(column(&key, kind, rng.chance(50)));
    schemas[child].relationships.push(relationship(
        format!("parent_{parent}"),
        RelationshipKind::BelongsTo,
        parent,
        key.clone(),
    ));
    schemas[parent].relationships.push(relationship(
        format!("children_{child}"),
        RelationshipKind::HasMany,
        child,
        key,
    ));
}

/// Grants per role and table. Every role reads at least one table.
pub fn roles(rng: &mut Rng, state: &State) -> Vec<Vec<Option<Grant>>> {
    let count = 2 + rng.below(2);
    (0..count)
        .map(|_| {
            // Sees every row: only such a role's live queries can resume.
            if rng.chance(20) {
                let open = |table| Grant {
                    rows: None,
                    ..grant(rng, state, table)
                };
                return (0..state.tables.len()).map(open).map(Some).collect();
            }
            let always = rng.below(state.tables.len());
            (0..state.tables.len())
                .map(|table| (table == always || rng.chance(85)).then(|| grant(rng, state, table)))
                .collect()
        })
        .collect()
}

fn grant(rng: &mut Rng, state: &State, table: usize) -> Grant {
    let all = state.tables[table].schema.columns.iter();
    let mut columns: Vec<String> = all
        .filter(|_| rng.chance(75))
        .map(|column| column.column_name.clone())
        .collect();
    // Something to select, filter and sort by.
    if !columns.iter().any(|column| column == "id") && (columns.len() < 2 || rng.chance(60)) {
        columns.push("id".into());
    }
    Grant {
        columns,
        rows: rng.chance(85).then(|| policy(rng, state, table, 2)),
        limit: rng.chance(15).then(|| 2 + rng.below(4) as u64),
        aggregations: rng.chance(60),
    }
}

/// A row policy at most `depth` combinations deep.
fn policy(rng: &mut Rng, state: &State, table: usize, depth: usize) -> FilterExpr {
    if depth > 0 && rng.chance(60) {
        let relationships = &state.tables[table].schema.relationships;
        return match rng.below(5) {
            0 => policy(rng, state, table, depth - 1).and(policy(rng, state, table, depth - 1)),
            1 => policy(rng, state, table, depth - 1).or(policy(rng, state, table, depth - 1)),
            2 => policy(rng, state, table, depth - 1).not(),
            _ if relationships.is_empty() => policy(rng, state, table, depth - 1),
            _ => {
                let through = rng.pick(relationships);
                let target = state.table_of(&through.target_model);
                rel(&through.field_name, policy(rng, state, target, depth - 1))
            }
        };
    }
    match rng.below(9) {
        0..=2 => col("owner").eq(claim(USER_ID_KEY)),
        3 | 4 => col("tenant").eq(claim(TENANT_CLAIM)),
        5 | 6 => col("is_public").eq(true),
        7 => col("level").lte(claim(LEVEL_CLAIM)),
        _ if rng.chance(50) => col("level").is_null(rng.chance(50)),
        _ => col("owner").is_in([USERS[0], USERS[1]]),
    }
}

pub struct Subscriber {
    pub role: usize,
    pub claims: Claims,
    pub read: Selection,
    /// Whether it asks for the root field under another name.
    pub renamed: bool,
    pub pace: Duration,
}

/// Four to seven subscribers. Some repeat an earlier one's read, with the
/// same claims (they share a producer) or with others (they must not).
pub fn subscribers(rng: &mut Rng, state: &State, roles: &[Vec<Option<Grant>>]) -> Vec<Subscriber> {
    let mut subscribers: Vec<Subscriber> = Vec::new();
    // A crowd reads few documents, each with claims of its own.
    let (count, again) = match super::crowd() {
        true => (24, 85),
        false => (4 + rng.below(4), 50),
    };
    for _ in 0..count {
        let pace = Duration::from_millis(*rng.pick(&[0, 0, 0, 120]));
        let mut claims = claims(rng);
        if !subscribers.is_empty() && rng.chance(again) {
            let earlier = rng.pick(&subscribers);
            if rng.chance(30) {
                claims = earlier.claims.clone();
            }
            let (role, read) = (earlier.role, earlier.read.clone());
            subscribers.push(Subscriber {
                role,
                claims,
                read,
                renamed: rng.chance(20),
                pace,
            });
            continue;
        }
        let role = rng.below(roles.len());
        let granted: Vec<usize> = (0..state.tables.len())
            .filter(|table| roles[role][*table].is_some())
            .collect();
        let table = *rng.pick(&granted);
        let field = state.tables[table].schema.table_name.clone();
        let read = selection(rng, state, &roles[role], field, table, true, 2);
        subscribers.push(Subscriber {
            role,
            claims,
            read,
            renamed: false,
            pace,
        });
    }
    subscribers
}

fn claims(rng: &mut Rng) -> Claims {
    Claims::from([
        (USER_ID_KEY, rng.pick(&USERS).to_string()),
        (TENANT_CLAIM, rng.pick(&TENANTS).to_string()),
        (LEVEL_CLAIM, rng.below(LEVELS).to_string()),
    ])
}

/// A list (`many`) or an object of `table`, related rows at most `depth` deep.
fn selection(
    rng: &mut Rng,
    state: &State,
    grants: &[Option<Grant>],
    field: String,
    table: usize,
    many: bool,
    depth: usize,
) -> Selection {
    let grant = grants[table].as_ref().expect("a granted table");
    let mut columns: Vec<String> = grant.columns.clone();
    columns.retain(|_| rng.chance(70));
    if columns.is_empty() {
        columns.push(rng.pick(&grant.columns).clone());
    }
    let mut related = Vec::new();
    for relationship in &state.tables[table].schema.relationships {
        let target = state.table_of(&relationship.target_model);
        let Some(granted) = &grants[target] else {
            continue;
        };
        if depth == 0 {
            continue;
        }
        let many = relationship.kind != RelationshipKind::BelongsTo;
        let nested = |rng: &mut Rng| {
            let field = relationship.field_name.clone();
            selection(rng, state, grants, field, target, many, depth - 1)
        };
        if rng.chance(45) {
            related.push(nested(rng));
        }
        if many && granted.aggregations && rng.chance(40) {
            related.push(Selection {
                aggregate: true,
                arguments: match rng.chance(50) {
                    true => format!("(where: {})", filter(rng, state, grants, target, 1)),
                    false => String::new(),
                },
                ..nested(rng)
            });
        }
    }
    Selection {
        field,
        table,
        arguments: if many {
            arguments(rng, state, grants, table)
        } else {
            String::new()
        },
        columns,
        related,
        aggregate: false,
    }
}

/// Nothing, one row by primary key, or any of filter, order and window.
fn arguments(rng: &mut Rng, state: &State, grants: &[Option<Grant>], table: usize) -> String {
    let grant = grants[table].as_ref().expect("a granted table");
    if grant.columns.iter().any(|column| column == "id") && rng.chance(20) {
        let id = present(rng, &state.tables[table].schema.columns[0]);
        return format!("(where: {{ id: {{ _eq: {} }} }})", literal(&id));
    }
    let mut parts = Vec::new();
    if rng.chance(50) {
        parts.push(format!("where: {}", filter(rng, state, grants, table, 2)));
    }
    if rng.chance(50) {
        let sortable = comparable(state, grants, table);
        let columns = sortable.into_iter().map(|column| &column.column_name);
        let columns = columns.collect();
        let entries: Vec<String> = rng
            .one_or_two(columns)
            .into_iter()
            .map(|column| {
                let direction = rng.pick(&[
                    "asc",
                    "desc",
                    "asc_nulls_first",
                    "asc_nulls_last",
                    "desc_nulls_first",
                    "desc_nulls_last",
                ]);
                format!("{{ {column}: {direction} }}")
            })
            .collect();
        parts.push(format!("order_by: [{}]", entries.join(", ")));
    }
    if rng.chance(50) {
        parts.push(format!("limit: {}", rng.below(5)));
        if rng.chance(30) {
            parts.push(format!("offset: {}", 1 + rng.below(2)));
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    format!("({})", parts.join(", "))
}

/// The granted columns of `table` a client may filter and sort by.
fn comparable<'a>(
    state: &'a State,
    grants: &[Option<Grant>],
    table: usize,
) -> Vec<&'a TableColumn> {
    let grant = grants[table].as_ref().expect("a granted table");
    state.tables[table]
        .schema
        .columns
        .iter()
        .filter(|column| grant.columns.contains(&column.column_name))
        .filter(|column| !matches!(column.column_type, ColumnType::Json | ColumnType::Bytes))
        .collect()
}

/// A client `where` value at most `depth` combinations deep.
fn filter(
    rng: &mut Rng,
    state: &State,
    grants: &[Option<Grant>],
    table: usize,
    depth: usize,
) -> String {
    if depth > 0 && rng.chance(50) {
        let related: Vec<_> = state.tables[table]
            .schema
            .relationships
            .iter()
            .map(|relationship| {
                let target = state.table_of(&relationship.target_model);
                (&relationship.field_name, target)
            })
            .filter(|(_, target)| grants[*target].is_some())
            .collect();
        let inner = |rng: &mut Rng, table| filter(rng, state, grants, table, depth - 1);
        return match rng.below(5) {
            0 => format!("{{ _and: [{}, {}] }}", inner(rng, table), inner(rng, table)),
            1 => format!("{{ _or: [{}, {}] }}", inner(rng, table), inner(rng, table)),
            2 => format!("{{ _not: {} }}", inner(rng, table)),
            _ if related.is_empty() => inner(rng, table),
            _ => {
                let (field, target) = *rng.pick(&related);
                format!("{{ {field}: {} }}", inner(rng, target))
            }
        };
    }
    let columns = comparable(state, grants, table);
    if columns.is_empty() {
        return "{}".into();
    }
    let column = *rng.pick(&columns);
    let operand = |rng: &mut Rng| literal(&present(rng, column));
    let comparison = match rng.below(10) {
        0 | 1 => format!("_eq: {}", operand(rng)),
        2 => format!("_neq: {}", operand(rng)),
        3 | 4 => {
            let operator = *rng.pick(&["_in", "_nin"]);
            format!("{operator}: [{}, {}]", operand(rng), operand(rng))
        }
        5 => format!("_is_null: {}", rng.chance(50)),
        6 | 7 if column.column_type == ColumnType::Text => {
            let operator = *rng.pick(&["_like", "_ilike", "_icontains"]);
            let pattern = *rng.pick(&["a%", "%b", "_", "u"]);
            format!("{operator}: \"{pattern}\"")
        }
        _ if column.column_type == ColumnType::Boolean => format!("_eq: {}", operand(rng)),
        _ => {
            let operator = *rng.pick(&["_gt", "_gte", "_lt", "_lte"]);
            format!("{operator}: {}", operand(rng))
        }
    };
    format!("{{ {}: {{ {comparison} }} }}", column.column_name)
}

/// A GraphQL literal; the generated strings need no escape GraphQL lacks.
fn literal(value: &RowValue) -> String {
    value.clone().into_json().to_string()
}

/// The `n`th id, for a primary key or a reference to one.
pub fn id(kind: &ColumnType, n: usize) -> RowValue {
    match kind {
        ColumnType::Integer => RowValue::I64(n as i64),
        _ => RowValue::String(format!("r{n}")),
    }
}

fn value(rng: &mut Rng, column: &TableColumn) -> RowValue {
    if column.nullable && rng.chance(25) {
        return RowValue::Null;
    }
    present(rng, column)
}

fn present(rng: &mut Rng, column: &TableColumn) -> RowValue {
    match column.column_name.as_str() {
        "owner" => return RowValue::String(rng.pick(&USERS).to_string()),
        "tenant" => return RowValue::String(rng.pick(&TENANTS).to_string()),
        name if name.ends_with("id") => return id(&column.column_type, rng.below(IDS)),
        _ => {}
    }
    match &column.column_type {
        ColumnType::Text => RowValue::String(rng.pick(&TEXTS).to_string()),
        ColumnType::Boolean => RowValue::Bool(rng.chance(50)),
        ColumnType::Integer => RowValue::I64(rng.below(LEVELS) as i64),
        // Exact in binary, so no dialect rounds them; the last is a whole
        // number to one of them.
        ColumnType::Float => RowValue::F64([0.0, 0.5, -1.5, 2.0, 1e16][rng.below(5)]),
        ColumnType::Timestamp => {
            RowValue::String(format!("2026-01-0{}T00:00:00Z", 1 + rng.below(4)))
        }
        ColumnType::Json => {
            let n = rng.below(3);
            let documents = [
                json!({ "n": n, "tags": ["x", null, n] }),
                json!("text"),
                json!("1"),
                json!(1),
                json!(true),
            ];
            RowValue::Json(rng.pick(&documents).clone())
        }
        ColumnType::Bytes => RowValue::Bytes(rng.pick(&BLOBS).0.to_vec()),
        other => unreachable!("no generated column is {other:?}"),
    }
}

/// The rows a table starts with: one commit of inserts.
pub fn first_commit(rng: &mut Rng, state: &State) -> Vec<TableMutation> {
    let mut mutations = Vec::new();
    for table in &state.tables {
        for n in 0..IDS {
            if rng.chance(70) {
                let id = id(&table.schema.columns[0].column_type, n);
                let row = random_row(rng, table.schema, id);
                mutations.push(write(table.schema, row, RowWriteMode::Insert));
            }
        }
    }
    mutations
}

/// One transaction: one to three changes, each to a different row.
pub fn commit(rng: &mut Rng, state: &State) -> Vec<TableMutation> {
    let mut rows = BTreeSet::new();
    for _ in 0..1 + rng.below(3) {
        rows.insert((rng.below(state.tables.len()), rng.below(IDS)));
    }
    rows.into_iter()
        .map(|(table, n)| {
            let table = &state.tables[table];
            let id = id(&table.schema.columns[0].column_type, n);
            mutation(rng, table, id)
        })
        .collect()
}

fn mutation(rng: &mut Rng, table: &Table, id: RowValue) -> TableMutation {
    let schema = table.schema;
    let key = RowKey::new([("id", id.clone())]);
    let expected_version = ExpectedVersion::Any;
    let Some(row) = table.find(&id) else {
        return write(schema, random_row(rng, schema, id), RowWriteMode::Insert);
    };
    match rng.below(10) {
        0 | 1 => TableMutation::DeleteRow(DeleteTableRowMutation {
            schema,
            key,
            expected_version,
        }),
        // The same values again: a write that changes nothing a client sees.
        2 => write(schema, row.clone(), RowWriteMode::Upsert),
        3 => write(schema, random_row(rng, schema, id), RowWriteMode::Upsert),
        _ => {
            let columns = schema.columns[1..].iter().collect();
            let patch = rng
                .one_or_two(columns)
                .into_iter()
                .fold(RowPatch::new(), |patch, column| {
                    patch.set(&column.column_name, value(rng, column))
                });
            TableMutation::PatchRow(PatchTableRowMutation {
                schema,
                key,
                patch,
                expected_version,
                mode: PatchMode::UpdateExisting,
            })
        }
    }
}

pub fn random_row(rng: &mut Rng, schema: &TableSchema, id: RowValue) -> RowValues {
    let mut row = RowValues::new();
    row.insert("id", id);
    for column in &schema.columns[1..] {
        row.insert(&column.column_name, value(rng, column));
    }
    row
}

pub fn write(schema: &'static TableSchema, values: RowValues, mode: RowWriteMode) -> TableMutation {
    let id = values.get("id").expect("a row has an id").clone();
    TableMutation::UpsertRow(TableRowMutation {
        schema,
        key: RowKey::new([("id", id)]),
        values,
        expected_version: ExpectedVersion::Any,
        mode,
    })
}
