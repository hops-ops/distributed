//! `tests/fixtures/client-list-corpus.json`: what one changed row does to a
//! list somebody already holds.
//!
//! A case is a query, the list it returned (`before`), one row inserted,
//! updated or deleted, and the list it returns then (`after`). Both lists are
//! what the engine's own SQL returned; nothing here computes one.
//!
//! Sometimes the first list and the change do not decide the second: a row
//! leaves a full page, and what follows the page was never sent. Such a case
//! carries the proof as `ask`: another table that also gives `before`, and
//! gives a different `after`. List rules must then ask the server. In every
//! other case they give `after`, or ask although they need not.
//!
//! What list rules may use is the query, the listed rows, how many of them
//! there are, and the changed row as it was and as it is.
//!
//! `js/tests/replica-list-corpus.test.mjs` holds the client replica to the
//! file, and [`rules`] holds `distributed::graphql::live_list` to it. Rewrite
//! it, with `DATABASE_URL` set to a Postgres, by:
//!
//! ```text
//! DISTRIBUTED_BLESS_CORPUS=1 cargo test --all-features --test graphql -- list_corpus::sqlite
//! ```

use std::collections::BTreeMap;
use std::sync::LazyLock;

use common::graphql::Db;
use common::{on_each_dialect, with_repository};
use distributed::graphql::{claim, col, read, FilterExpr, GraphqlEngine, IdentityConfig};
use distributed::microsvc::{Session, USER_ID_KEY};
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::{
    ColumnType, DeleteTableRowMutation, ExpectedVersion, ReadModelCatalog, RowKey, RowValue,
    RowWriteMode, TableMutation, TableRowMutation, TableSchema, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as Json};

use super::{
    blessing, claims_session, corpus_ids, corpus_section, corpus_text, graphql_input,
    graphql_order, manifest_fields, CorpusClaim, CORPUS_TIMEOUT,
};
use crate::graphql_live_oracle::Rng;

mod rules;

const CORPUS_PATH: &str = "tests/fixtures/client-list-corpus.json";
const TABLE: &str = "list_rows";

const SEED: u64 = 1;
/// Queries tried, and changes tried on each.
const QUERIES: usize = 400;
const CHANGES: usize = 4;
/// Changes of one kind looked at, and kept: so many with one answer, and so
/// many that must ask.
const TRIES: usize = 12;
const PER_KIND: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[serde(deny_unknown_fields)]
#[table("list_rows")]
struct ListRow {
    #[id("id")]
    id: String,
    owner: String,
    priority: i64,
    note: Option<String>,
    total: Option<i64>,
    score: Option<f64>,
    flagged: Option<bool>,
    seen_at: Option<String>,
}

/// Every column, and whether it is nullable.
const COLUMNS: [(&str, bool); 8] = [
    ("id", false),
    ("owner", false),
    ("priority", false),
    ("note", true),
    ("total", true),
    ("score", true),
    ("flagged", true),
    ("seen_at", true),
];

/// `ListRow`'s table, with `seen_at` as the timestamp no Rust type derives.
static SCHEMA: LazyLock<TableSchema> = LazyLock::new(|| {
    let mut schema = ListRow::schema().clone();
    for column in &mut schema.columns {
        if column.column_name == "seen_at" {
            column.column_type = ColumnType::Timestamp;
        }
    }
    schema
});

#[derive(Serialize, Deserialize)]
struct ListCorpus {
    /// The manifest's description of each field, as in the query-plan corpus.
    fields: Vec<Json>,
    claims: Vec<CorpusClaim>,
    /// The manifest's page sizes: without a `limit`, and at most.
    pagination: Json,
    /// The table before the change of every case.
    records: Vec<ListRow>,
    cases: Vec<ListCase>,
}

#[derive(Serialize, Deserialize)]
struct ListCase {
    /// What the change does on SQLite, and a number.
    name: String,
    #[serde(flatten)]
    query: Query,
    change: Change,
    #[serde(flatten)]
    lists: Lists,
    /// What Postgres returned, where that is not what SQLite did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    postgres: Option<Lists>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Query {
    #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
    where_: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row_policy: Option<FilterExpr>,
    order_by: Json,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Insert(ListRow),
    /// The id, and the columns that change.
    Update(Map<String, Json>),
    Delete(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Lists {
    before: Vec<String>,
    after: Vec<String>,
    /// Set when `before` and the change do not decide `after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ask: Option<OtherTable>,
}

/// `records` without some rows and with others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OtherTable {
    without: Vec<String>,
    with: Vec<ListRow>,
    after: Vec<String>,
}

impl Query {
    fn arguments(&self) -> String {
        let mut arguments = format!("order_by: {}", graphql_order(&self.order_by));
        if let Some(filter) = &self.where_ {
            arguments += &format!(", where: {}", graphql_input(filter));
        }
        for (name, value) in [("limit", self.limit), ("offset", self.offset)] {
            if let Some(value) = value {
                arguments += &format!(", {name}: {value}");
            }
        }
        arguments
    }

    /// Whether SQLite and Postgres may order or compare these rows apart:
    /// each puts NULL on its own side when `order_by` does not say, and SQLite
    /// keeps a timestamp as text, while Postgres compares instants.
    fn depends_on_the_backend(&self) -> bool {
        let entries = self.order_by.as_array().expect("orderBy array");
        entries.iter().any(|entry| {
            COLUMNS.iter().any(|(column, nullable)| {
                *nullable && matches!(entry[column].as_str(), Some("asc" | "desc"))
            })
        }) || format!("{self:?}").contains("seen_at")
    }
}

impl Change {
    fn id(&self) -> &str {
        match self {
            Self::Insert(row) => &row.id,
            Self::Update(columns) => columns["id"].as_str().expect("an id"),
            Self::Delete(id) => id,
        }
    }
}

/// The corpus table in one database. Every method leaves `records` in it.
struct Table {
    db: Db,
    records: Vec<ListRow>,
    session: Session,
    /// One engine per row policy.
    engines: Vec<(Option<FilterExpr>, GraphqlEngine)>,
}

impl Table {
    async fn open(db: Db, records: Vec<ListRow>) -> Self {
        db.create_tables([&*SCHEMA]).await;
        let table = Self {
            db,
            session: claims_session(&claims()),
            engines: Vec::new(),
            records: Vec::new(),
        };
        let rows = records.iter().map(|row| (row.id.clone(), Some(row)));
        table.write(rows.collect()).await;
        Self { records, ..table }
    }

    fn record(&self, id: &str) -> Option<&ListRow> {
        self.records.iter().find(|row| row.id == id)
    }

    /// Write each row under its id; `None` deletes the one that is there.
    async fn write(&self, rows: Vec<(String, Option<&ListRow>)>) {
        let mutations = rows.into_iter().map(|(id, row)| {
            let schema = &*SCHEMA;
            let key = RowKey::new([("id", RowValue::String(id))]);
            let expected_version = ExpectedVersion::Any;
            match row {
                Some(row) => TableMutation::UpsertRow(TableRowMutation {
                    schema,
                    key,
                    values: row.to_row().expect("a row"),
                    expected_version,
                    mode: RowWriteMode::Upsert,
                }),
                None => TableMutation::DeleteRow(DeleteTableRowMutation {
                    schema,
                    key,
                    expected_version,
                }),
            }
        });
        let plan = TableWritePlan::new(mutations.collect());
        with_repository!(&self.db, repository => repository.commit_write_plan(plan).await)
            .expect("write corpus rows");
    }

    async fn ids(&mut self, query: &Query) -> Vec<String> {
        let known = |(policy, _): &(_, _)| *policy == query.row_policy;
        let at = self.engines.iter().position(known).unwrap_or_else(|| {
            let engine = engine(&self.db, query.row_policy.clone());
            self.engines.push((query.row_policy.clone(), engine));
            self.engines.len() - 1
        });
        let engine = &self.engines[at].1;
        corpus_ids(engine, &self.session, TABLE, &query.arguments()).await
    }

    /// The changed row as the change leaves it.
    fn changed(&self, change: &Change) -> Option<ListRow> {
        match change {
            Change::Insert(row) => Some(row.clone()),
            Change::Update(columns) => {
                let mut row = serde_json::to_value(self.record(change.id())).expect("a row");
                let fields = row.as_object_mut().expect("an updated row exists");
                fields.extend(columns.clone());
                Some(serde_json::from_value(row).expect("an updated row"))
            }
            Change::Delete(_) => None,
        }
    }

    /// What `query` returns after `change`.
    async fn after(&mut self, query: &Query, change: &Change) -> Vec<String> {
        let id = change.id().to_string();
        let changed = self.changed(change);
        self.write(vec![(id.clone(), changed.as_ref())]).await;
        let after = self.ids(query).await;
        self.write(vec![(id.clone(), self.record(&id))]).await;
        after
    }

    /// Another table that gives `before` too and not `after`, if there is one.
    async fn ask(
        &mut self,
        query: &Query,
        change: &Change,
        before: &[String],
        after: &[String],
    ) -> Option<OtherTable> {
        for other in self.others(query, change, before, after).await {
            let removed = other.without.iter().map(|id| (id.clone(), None));
            let added = other.with.iter().map(|row| (row.id.clone(), Some(row)));
            self.write(removed.chain(added).collect()).await;
            let different = match self.ids(query).await == before {
                true => self.after(query, change).await,
                false => after.to_vec(),
            };
            let removed = other.without.iter().map(|id| (id.clone(), self.record(id)));
            let added = other.with.iter().map(|row| (row.id.clone(), None));
            self.write(removed.chain(added).collect()).await;
            if different != after {
                return Some(OtherTable {
                    after: different,
                    ..other
                });
            }
        }
        None
    }

    /// Tables that may give `before` too. SQL decides whether they do.
    ///
    /// They differ in rows nobody was sent. The change lets in at most the
    /// closest one behind the page or, with an offset, in front of it. None is
    /// closer than a copy of the last or the first listed row under a
    /// neighbouring id. In front of a page there are as many rows as it skips,
    /// so there the copy takes the place of another row.
    async fn others(
        &mut self,
        query: &Query,
        change: &Change,
        before: &[String],
        after: &[String],
    ) -> Vec<OtherTable> {
        let other = |without: Option<&String>, with: Option<ListRow>| OtherTable {
            without: without.into_iter().cloned().collect(),
            with: with.into_iter().collect(),
            after: Vec::new(),
        };
        let unsent = |id: &&String| *id != change.id() && !before.contains(id);
        let mut others = Vec::new();
        others.extend(after.iter().filter(unsent).map(|id| other(Some(id), None)));
        if let Some(last) = before.last().and_then(|id| self.record(id)) {
            others.extend(neighbours(last).map(|row| other(None, Some(row))));
        }
        if query.offset.is_some() {
            let skipped = Query {
                limit: query.offset,
                offset: None,
                ..query.clone()
            };
            let skipped = self.ids(&skipped).await;
            let closest = skipped.iter().rfind(unsent);
            let first = before.first().and_then(|id| self.record(id)).cloned();
            for row in first
                .or_else(|| self.changed(change))
                .iter()
                .flat_map(neighbours)
            {
                if before.is_empty() {
                    others.push(other(None, Some(row.clone())));
                }
                others.push(other(closest, Some(row)));
            }
        }
        others
    }

    async fn outcome(&mut self, query: &Query, change: &Change) -> Lists {
        let before = self.ids(query).await;
        let after = self.after(query, change).await;
        let ask = self.ask(query, change, &before, &after).await;
        Lists { before, after, ask }
    }

    /// The page, and what the change does to its row's place in it.
    async fn kind(
        &mut self,
        page: &str,
        query: &Query,
        change: &Change,
        before: &[String],
        after: &[String],
    ) -> String {
        let id = change.id().to_string();
        let size = match query.limit {
            None => "whole",
            Some(limit) if before.len() == limit => "full",
            Some(_) => "short",
        };
        let listed = (before.contains(&id), after.contains(&id));
        // A row that matches before and after crossed an edge of the page.
        // Without a limit a row is listed exactly when it matches.
        let crosses = matches!(change, Change::Update(_)) && listed.0 != listed.1 && {
            let everything = Query {
                limit: Some(1000),
                offset: None,
                ..query.clone()
            };
            self.ids(&everything).await.contains(&id)
                && self.after(&everything, change).await.contains(&id)
        };
        let place = match listed {
            (false, true) if crosses => "crosses in",
            (true, false) if crosses => "crosses out",
            (false, true) => "enters",
            (true, false) => "leaves",
            (true, true) if before == after => "stays",
            (true, true) => "moves",
            (false, false) if before == after => "stays out",
            (false, false) => "shifts the page",
        };
        let change = match change {
            Change::Insert(_) => "insert",
            Change::Update(_) => "update",
            Change::Delete(_) => "delete",
        };
        format!("{size} {page}: {change} {place}")
    }

    async fn generate(&mut self, rng: &mut Rng) -> Vec<ListCase> {
        let mut cases: Vec<ListCase> = Vec::new();
        let mut tries: BTreeMap<String, usize> = BTreeMap::new();
        let mut kept: BTreeMap<(String, bool), usize> = BTreeMap::new();
        for _ in 0..QUERIES {
            let (page, query) = query(rng);
            let before = self.ids(&query).await;
            for _ in 0..CHANGES {
                let change = change(rng, &query, &before);
                let after = self.after(&query, &change).await;
                let kind = self.kind(page, &query, &change, &before, &after).await;
                let tried = tries.entry(kind.clone()).or_default();
                *tried += 1;
                if *tried > TRIES {
                    continue;
                }
                let ask = self.ask(&query, &change, &before, &after).await;
                let kept = kept.entry((kind.clone(), ask.is_some())).or_default();
                if *kept == PER_KIND {
                    continue;
                }
                *kept += 1;
                let asks = if ask.is_some() { ", unknown" } else { "" };
                cases.push(ListCase {
                    name: format!("{kind}{asks} {kept}"),
                    query: query.clone(),
                    change,
                    lists: Lists {
                        before: before.clone(),
                        after,
                        ask,
                    },
                    postgres: None,
                });
            }
        }
        cases.sort_by(|left, right| left.name.cmp(&right.name));
        cases
    }
}

/// Copies of `row` under the first id after its own, and the last before it.
fn neighbours(row: &ListRow) -> [ListRow; 2] {
    let (stem, last) = row.id.split_at(row.id.len() - 1);
    let before = last.as_bytes()[0] - 1;
    [
        format!("{}+", row.id),
        format!("{stem}{}~", char::from(before)),
    ]
    .map(|id| ListRow { id, ..row.clone() })
}

fn engine(db: &Db, policy: Option<FilterExpr>) -> GraphqlEngine {
    let mut permission = read().all_columns();
    if let Some(policy) = policy {
        permission = permission.rows(policy);
    }
    let catalog = ReadModelCatalog::new("corpus").table_schema(SCHEMA.clone());
    GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("the corpus catalog")
        .identity(IdentityConfig::dev_headers())
        .roles(&["user"])
        .permission::<ListRow>("user", permission)
        .statement_timeout(CORPUS_TIMEOUT)
        .build()
        .expect("the corpus engine")
}

fn claims() -> Vec<CorpusClaim> {
    vec![CorpusClaim {
        name: USER_ID_KEY.into(),
        codec: "string".into(),
        value: OWNERS[0].into(),
    }]
}

// What a seed means. Values come from small domains, so sort keys tie, NULLs
// meet and filters match, and hold the spellings two backends or two
// implementations are most likely to read apart.

const RECORDS: usize = 12;
/// Ids a new row may take: before, between and after the records.
const NEW_IDS: [&str; 4] = ["r00", "r045", "r085", "r13"];
const OWNERS: [&str; 3] = ["ana", "bo", "cy"];
/// Case, accents, an empty string, and two characters UTF-16 orders the
/// other way round.
const NOTES: [&str; 7] = ["", "a", "B", "ab", "\u{e9}", "\u{fb01}x", "\u{1f600}"];
/// The last two are one number in JavaScript.
const TOTALS: [i64; 5] = [-1, 0, 7, 9_007_199_254_740_992, 9_007_199_254_740_993];
/// Two zeros, and floats that are written with an exponent.
const SCORES: [f64; 6] = [-0.5, -0.0, 0.0, 1e-7, 2.0, 1e16];
/// The first two are one instant; as text the last is the earliest and as an
/// instant the latest.
const TIMES: [&str; 4] = [
    "2026-01-01T00:00:00Z",
    "2026-01-01T02:00:00+02:00",
    "2026-01-01T00:00:00.5Z",
    "2025-12-31T23:30:00-01:00",
];

fn value(rng: &mut Rng, column: &str) -> Json {
    match column {
        "id" => json!(record_id(rng.below(RECORDS))),
        "owner" => json!(rng.pick(&OWNERS)),
        "priority" => json!(rng.below(4)),
        _ if rng.chance(25) => Json::Null,
        "note" => json!(rng.pick(&NOTES)),
        "total" => json!(rng.pick(&TOTALS)),
        "score" => json!(rng.pick(&SCORES)),
        "flagged" => json!(rng.chance(50)),
        "seen_at" => json!(rng.pick(&TIMES)),
        other => unreachable!("no column {other}"),
    }
}

/// A value to compare `column` with.
fn operand(rng: &mut Rng, column: &str) -> Json {
    loop {
        let value = value(rng, column);
        if !value.is_null() {
            return value;
        }
    }
}

fn record_id(n: usize) -> String {
    format!("r{:02}", n + 1)
}

fn row(rng: &mut Rng, id: String) -> ListRow {
    let mut row = json!({ "id": id });
    for (column, _) in &COLUMNS[1..] {
        row[column] = value(rng, column);
    }
    serde_json::from_value(row).expect("a generated row")
}

/// One row's change: mostly to a `listed` row and to columns `query` reads.
fn change(rng: &mut Rng, query: &Query, listed: &[String]) -> Change {
    let id = if !listed.is_empty() && rng.chance(60) {
        rng.pick(listed).clone()
    } else {
        record_id(rng.below(RECORDS))
    };
    match rng.below(20) {
        0..=4 => {
            let id = rng.pick(&NEW_IDS).to_string();
            Change::Insert(row(rng, id))
        }
        5..=7 => Change::Delete(id),
        _ => {
            let reads = format!("{query:?}");
            let mut columns = COLUMNS[1..].to_vec();
            if rng.chance(75) {
                columns.retain(|(column, _)| reads.contains(column));
            }
            let mut update = Map::new();
            update.insert("id".into(), id.into());
            for _ in 0..columns.len().min(1 + rng.below(2)) {
                let (column, _) = *rng.pick(&columns);
                update.insert(column.into(), value(rng, column));
            }
            Change::Update(update)
        }
    }
}

/// A query, and what its page is called.
fn query(rng: &mut Rng) -> (&'static str, Query) {
    let row_policy = match rng.below(8) {
        0 => Some(col("owner").eq(claim(USER_ID_KEY))),
        1 => Some(
            col("owner")
                .eq(claim(USER_ID_KEY))
                .or(col("flagged").eq(true)),
        ),
        _ => None,
    };
    let filter = rng.chance(50).then(|| filter(rng, 2));
    let page = *rng.pick(&[
        "list",
        "page",
        "page",
        "keyset page",
        "offset page",
        "offset page",
    ]);
    let limit = (page != "list").then(|| 1 + rng.below(6));
    let offset = (page == "offset page").then(|| 1 + rng.below(4));
    let (where_, order_by) = if page == "keyset page" {
        let (cursor, order_by) = keyset(rng);
        let where_ = match filter {
            Some(filter) => json!({ "_and": [filter, cursor] }),
            None => cursor,
        };
        (Some(where_), order_by)
    } else {
        (filter, order(rng))
    };
    let query = Query {
        where_,
        row_policy,
        order_by,
        limit,
        offset,
    };
    (page, query)
}

/// A client `where` at most `depth` combinations deep.
fn filter(rng: &mut Rng, depth: usize) -> Json {
    if depth > 0 && rng.chance(35) {
        let mut inner = || filter(rng, depth - 1);
        let (left, right) = (inner(), inner());
        return match rng.below(3) {
            0 => json!({ "_and": [left, right] }),
            1 => json!({ "_or": [left, right] }),
            _ => json!({ "_not": left }),
        };
    }
    let (column, nullable) = *rng.pick(&COLUMNS[1..]);
    let comparison = match rng.below(12) {
        0..=2 => json!({ "_eq": operand(rng, column) }),
        3 => json!({ "_neq": operand(rng, column) }),
        4 | 5 => {
            let operator = *rng.pick(&["_in", "_nin"]);
            json!({ operator: [operand(rng, column), operand(rng, column)] })
        }
        6 if nullable => json!({ "_is_null": rng.chance(50) }),
        7..=9 if matches!(column, "owner" | "note") => json!({ "_icontains": "a" }),
        _ => {
            let operator = *rng.pick(&["_gt", "_gte", "_lt", "_lte"]);
            json!({ operator: operand(rng, column) })
        }
    };
    json!({ column: comparison })
}

fn order(rng: &mut Rng) -> Json {
    let mut columns = COLUMNS.to_vec();
    let entries = (0..*rng.pick(&[0, 1, 1, 2, 2])).map(|_| {
        let (column, nullable) = columns.remove(rng.below(columns.len()));
        let direction = if nullable && rng.chance(80) {
            *rng.pick(&[
                "asc_nulls_first",
                "asc_nulls_last",
                "desc_nulls_first",
                "desc_nulls_last",
            ])
        } else {
            *rng.pick(&["asc", "desc"])
        };
        json!({ column: direction })
    });
    entries.collect()
}

/// The `where` and `order_by` a `@window` operation sends: the rows after a
/// cursor, or with a null cursor the first page.
fn keyset(rng: &mut Rng) -> (Json, Json) {
    let columns: &[&str] = rng.pick(&[
        &["priority"][..],
        &["owner"],
        &["priority", "owner"],
        &["owner", "priority"],
    ]);
    let head = rng.chance(20);
    // The server appends the primary key, ascending.
    let mut keys: Vec<(&str, &str)> = Vec::new();
    for column in columns {
        keys.push((column, *rng.pick(&["asc", "desc"])));
    }
    let order_by = keys
        .iter()
        .map(|(column, direction)| json!({ *column: direction }));
    let order_by = order_by.collect();
    keys.push(("id", "asc"));
    let cursor: Vec<Json> = keys
        .iter()
        .map(|(column, _)| if head { Json::Null } else { value(rng, column) })
        .collect();
    let after = (0..keys.len()).map(|at| {
        let mut predicate = Map::new();
        for (tied, (column, _)) in keys[..at].iter().enumerate() {
            predicate.insert(column.to_string(), json!({ "_eq": cursor[tied] }));
        }
        let (column, direction) = keys[at];
        let operator = if direction == "asc" { "_gt" } else { "_lt" };
        predicate.insert(column.into(), json!({ operator: cursor[at] }));
        Json::Object(predicate)
    });
    (json!({ "_or": after.collect::<Vec<_>>() }), order_by)
}

/// The manifest's page sizes for the corpus list.
fn pagination(engine: &GraphqlEngine) -> Json {
    let manifest = engine.client_manifest_for_role("user").expect("a manifest");
    let mut lists = manifest.roots.iter().filter(|root| root.name == TABLE);
    let list = lists.next().expect("the corpus list");
    serde_json::to_value(&list.pagination).expect("pagination")
}

pub async fn list_corpus_matches_server_semantics(db: Db) {
    let committed = (!blessing()).then(|| {
        let text = std::fs::read_to_string(CORPUS_PATH).expect("read the list corpus");
        let corpus: ListCorpus = serde_json::from_str(&text).expect("parse the list corpus");
        (text, corpus)
    });
    if db.is_postgres() {
        // Blessing asks both databases in the SQLite run.
        let Some((_, corpus)) = committed else { return };
        let mut table = Table::open(db, corpus.records).await;
        for case in &corpus.cases {
            let expected = case.postgres.as_ref().unwrap_or(&case.lists);
            let lists = table.outcome(&case.query, &case.change).await;
            assert_eq!(&lists, expected, "{}", case.name);
            assert!(
                case.postgres.is_none() || case.query.depends_on_the_backend(),
                "{}: no known difference between the backends explains this",
                case.name
            );
        }
        return;
    }

    let mut rng = Rng::new(SEED);
    let records = (0..RECORDS)
        .map(|n| row(&mut rng, record_id(n)))
        .collect::<Vec<_>>();
    let mut table = Table::open(db, records.clone()).await;
    let mut cases = table.generate(&mut rng).await;
    assert_broad(&cases);
    match &committed {
        Some((_, corpus)) => {
            for (case, known) in cases.iter_mut().zip(&corpus.cases) {
                case.postgres = known.postgres.clone();
            }
        }
        None => ask_postgres(&records, &mut cases).await,
    }
    let engine = engine(&table.db, None);
    let text = corpus_text(&[
        corpus_section(
            "fields",
            manifest_fields(&engine).as_array().expect("fields"),
        ),
        corpus_section("claims", &claims()),
        format!("  \"pagination\": {}", pagination(&engine)),
        corpus_section("records", &records),
        corpus_section("cases", &cases),
    ]);
    let Some((committed, _)) = committed else {
        std::fs::write(CORPUS_PATH, text).expect("write the list corpus");
        return;
    };
    for (generated, committed) in text.lines().zip(committed.lines()) {
        assert_eq!(
            generated, committed,
            "SQL or the generator changed: regenerate {CORPUS_PATH}"
        );
    }
    assert_eq!(text.len(), committed.len(), "regenerate {CORPUS_PATH}");
}

/// Another seed or generator must still cover what the file is there for.
fn assert_broad(cases: &[ListCase]) {
    let text = serde_json::to_string(cases).expect("cases");
    let ordered = COLUMNS.map(|(column, _)| format!("{{\"{column}\":\""));
    let compared = COLUMNS.map(|(column, _)| format!("\"{column}\":{{\"_"));
    let others = [
        "whole list: insert enters",
        "whole list: update leaves",
        "whole list: update moves",
        "whole list: delete leaves",
        "short page: delete leaves",
        "full page: insert enters",
        "full page: update enters",
        "full page: update moves",
        "full page: update crosses in",
        "full page: update crosses out, unknown",
        "full page: update leaves, unknown",
        "full page: delete leaves, unknown",
        "full keyset page: insert enters",
        "full keyset page: delete leaves, unknown",
        "full offset page: insert shifts the page, unknown",
        "full offset page: update shifts the page, unknown",
        "full offset page: delete shifts the page, unknown",
        "\"orderBy\":[]",
        "\"rowPolicy\"",
        "\"asc\"",
        "\"asc_nulls_first\"",
        "\"asc_nulls_last\"",
        "\"desc\"",
        "\"desc_nulls_first\"",
        "\"desc_nulls_last\"",
        "\"_and\"",
        "\"_or\"",
        "\"_not\"",
        "\"_eq\"",
        "\"_neq\"",
        "\"_gt\"",
        "\"_gte\"",
        "\"_lt\"",
        "\"_lte\"",
        "\"_in\"",
        "\"_nin\"",
        "\"_is_null\"",
        "\"_icontains\"",
    ]
    .map(String::from);
    let wanted = ordered.into_iter().chain(compared).chain(others);
    let missing: Vec<String> = wanted.filter(|form| !text.contains(form)).collect();
    assert!(missing.is_empty(), "no case has {missing:?}");
}

/// Record what Postgres returns for each case SQLite decided.
async fn ask_postgres(records: &[ListRow], cases: &mut [ListCase]) {
    #[cfg(feature = "postgres")]
    let db = Db::postgres("the list corpus").await;
    #[cfg(not(feature = "postgres"))]
    let db = None;
    let db = db.expect("the list corpus records where Postgres differs: set DATABASE_URL");
    let mut table = Table::open(db, records.to_vec()).await;
    for case in cases {
        let lists = table.outcome(&case.query, &case.change).await;
        case.postgres = (lists != case.lists).then_some(lists);
    }
}

on_each_dialect! { ;
    list_corpus_matches_server_semantics,
}
