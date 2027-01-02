//! The checker's own copy of the data, and its own reading of it: which rows
//! and columns a user may see, and what a query therefore answers. It is
//! written from the documentation of the permissions, not from the compiler
//! that it judges, and evaluates row by row instead of making SQL.

use serde_json::{json, Map, Value};
use spec::{App, Cell, Commit, Op, Operand, Policy, Rel, RelKind, Row, Ty, Write};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Sqlite,
    Postgres,
}

/// Why there is no expectation.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// The query is refused: this user has no usable claim for a policy.
    Refused,
    /// The old version fails on it, and the new one does not: a list of
    /// timestamps on PostgreSQL.
    OldFails,
    /// This evaluator does not model the comparison; only the versions and the
    /// fresh query can be compared.
    Unknown(&'static str),
}

type Truth = Option<bool>;

pub type Claims = BTreeMap<String, String>;

#[derive(Clone, Debug)]
pub struct Page {
    pub table: usize,
    pub filter: Option<Filter>,
    pub order: Vec<(String, Dir)>,
    pub limit: Option<i64>,
    pub offset: Option<u64>,
    pub fields: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dir {
    pub descending: bool,
    pub nulls_first: Option<bool>,
}

#[derive(Clone, Debug)]
pub enum Field {
    Typename,
    Column(String, String),
    One(String, String, Vec<Field>),
    Many(String, String, Page),
    Aggregate {
        alias: String,
        rel: String,
        filter: Option<Filter>,
        count: bool,
        nodes: Option<Vec<Field>>,
    },
}

/// A client's `where`.
#[derive(Clone, Debug)]
pub enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
    Column(String, Test, Cell),
    In(String, bool, Vec<Cell>),
    IsNull(String, bool),
    Rel(String, Box<Filter>),
    /// An object without a member: every row.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Test {
    Is(Op),
    Icontains,
}

#[derive(Clone)]
pub struct World {
    pub app: Arc<App>,
    pub dialect: Dialect,
    pub tables: Vec<BTreeMap<String, Row>>,
}

impl World {
    pub fn new(app: Arc<App>, dialect: Dialect) -> Self {
        let tables = vec![BTreeMap::new(); app.tables.len()];
        Self {
            app,
            dialect,
            tables,
        }
    }

    pub fn key(&self, table: usize, row: &Row) -> String {
        let key = self.app.tables[table].key.iter().map(|name| &row[name]);
        serde_json::to_string(&key.collect::<Vec<_>>()).expect("JSON")
    }

    /// Apply `commit`, and say which rows it wrote.
    pub fn apply(&mut self, commit: &Commit) -> BTreeSet<(usize, String)> {
        let mut touched = BTreeSet::new();
        for write in &commit.writes {
            let (table, key) = match write {
                Write::Put { table, row } | Write::Insert { table, row } => {
                    let key = self.key(*table, row);
                    self.tables[*table].insert(key.clone(), row.clone());
                    (*table, key)
                }
                Write::Patch { table, key, set } => {
                    let key = self.key(*table, key);
                    let row = self.tables[*table].get_mut(&key);
                    let row = row.expect("the generator patches rows that exist");
                    row.extend(set.iter().map(|(name, cell)| (name.clone(), cell.clone())));
                    (*table, key)
                }
                Write::Delete { table, key } => {
                    let key = self.key(*table, key);
                    self.tables[*table].remove(&key);
                    (*table, key)
                }
            };
            touched.insert((table, key));
        }
        touched
    }

    /// The rows of `rel` under `row` of `table`, before any permission, each
    /// with the join row that led there.
    fn related(&self, rel: &Rel, table: usize, row: &Row) -> Vec<(&String, &Row, Option<&String>)> {
        let own = &self.app.tables[table].key;
        let target = &self.app.tables[rel.target];
        let meets = |left: &Row, names: &[String], right: &Row, others: &[String]| {
            names.len() == others.len()
                && names.iter().zip(others).all(|(name, other)| {
                    let (a, b) = (&left[name], &right[other]);
                    !matches!(a, Cell::Null) && self.same(a, b)
                })
        };
        let all = self.tables[rel.target].iter();
        match rel.kind {
            RelKind::HasMany => all
                .filter(|(_, other)| meets(row, own, other, &rel.keys))
                .map(|(key, other)| (key, other, None))
                .collect(),
            RelKind::BelongsTo => all
                .filter(|(_, other)| meets(row, &rel.keys, other, &target.key))
                .map(|(key, other)| (key, other, None))
                .collect(),
            RelKind::ManyToMany => {
                let edges = &self.tables[rel.through.expect("a join table")];
                let edges = edges
                    .iter()
                    .filter(|(_, edge)| meets(row, own, edge, &rel.keys));
                let mut found = Vec::new();
                for (at, edge) in edges {
                    for (key, other) in &self.tables[rel.target] {
                        if meets(edge, &rel.target_keys, other, &target.key) {
                            found.push((key, other, Some(at)));
                        }
                    }
                }
                found
            }
        }
    }

    fn same(&self, a: &Cell, b: &Cell) -> bool {
        matches!(self.compare(a, b), Ok(Some(Ordering::Equal)))
    }

    /// SQL's comparison: `None` when either side is null.
    pub fn compare(&self, a: &Cell, b: &Cell) -> Result<Option<Ordering>, Stop> {
        use Cell::*;
        Ok(match (a, b) {
            (Null, _) | (_, Null) => None,
            (Bool(a), Bool(b)) => Some(a.cmp(b)),
            (Text(a), Text(b)) => Some(a.as_bytes().cmp(b.as_bytes())),
            (Bytes(a), Bytes(b)) => Some(a.cmp(b)),
            (Time(a) | Text(a), Time(b) | Text(b)) => match self.dialect {
                Dialect::Sqlite => Some(a.as_bytes().cmp(b.as_bytes())),
                Dialect::Postgres => Some(instant(a).cmp(&instant(b))),
            },
            (Json(_), _) | (_, Json(_)) => return Err(Stop::Unknown("a comparison of JSON")),
            (a, b) => match (whole(a), whole(b)) {
                (Some(a), Some(b)) => Some(a.cmp(&b)),
                _ => real(a).partial_cmp(&real(b)),
            },
        })
    }

    /// The value as GraphQL answers it. The `old` version spelled three values
    /// otherwise, which the new one changed on purpose ("BREAKING CHANGE" in
    /// its history): on SQLite a boolean was a number and no bytes were empty
    /// bytes, and on PostgreSQL long base64 had line breaks.
    pub fn output(&self, ty: Ty, cell: &Cell, old: bool) -> Value {
        use base64::Engine as _;
        match (cell, self.dialect) {
            (Cell::Bool(value), Dialect::Sqlite) if old => return json!(u8::from(*value)),
            (Cell::Null, Dialect::Sqlite) if old && ty == Ty::Bytes => return json!(""),
            (Cell::Bytes(value), Dialect::Postgres) if old => {
                let text = base64::engine::general_purpose::STANDARD.encode(value);
                // A break follows each full line, also the last one.
                let mut lines = String::new();
                for (place, letter) in text.chars().enumerate() {
                    lines.push(letter);
                    if place % 76 == 75 {
                        lines.push('\n');
                    }
                }
                return json!(lines);
            }
            _ => {}
        }
        match cell {
            Cell::Null => Value::Null,
            Cell::Bool(value) => json!(value),
            Cell::Int(value) => json!(value),
            Cell::Uint(value) => json!(value),
            Cell::Float(value) => json!(value),
            Cell::Text(value) => json!(value),
            Cell::Bytes(value) => {
                json!(base64::engine::general_purpose::STANDARD.encode(value))
            }
            Cell::Json(value) => value.clone(),
            Cell::Time(value) => match self.dialect {
                Dialect::Sqlite => json!(value),
                Dialect::Postgres => json!(postgres_time(instant(value))),
            },
        }
    }
}

fn whole(cell: &Cell) -> Option<i128> {
    match cell {
        Cell::Int(value) => Some(i128::from(*value)),
        Cell::Uint(value) => Some(i128::from(*value)),
        _ => None,
    }
}

fn real(cell: &Cell) -> f64 {
    match cell {
        Cell::Int(value) => *value as f64,
        Cell::Uint(value) => *value as f64,
        Cell::Float(value) => *value,
        other => panic!("{other:?} is no number"),
    }
}

/// Microseconds since 1970 of a timestamp as the generator spells them:
/// `YYYY-MM-DD[T ]HH:MM:SS[.f](Z|±HH[:MM])`.
pub fn instant(text: &str) -> i64 {
    let number = |range: std::ops::Range<usize>| -> i64 {
        text[range.clone()]
            .parse()
            .unwrap_or_else(|_| panic!("no timestamp: {text}"))
    };
    let days = days_from_civil(number(0..4), number(5..7), number(8..10));
    let mut micros = ((days * 24 + number(11..13)) * 60 + number(14..16)) * 60_000_000
        + number(17..19) * 1_000_000;
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.chars().take_while(char::is_ascii_digit).count();
        let padded = format!("{:0<6}", &fraction[..digits]);
        micros += padded[..6].parse::<i64>().expect("digits");
        rest = &fraction[digits..];
    }
    if rest != "Z" {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let hours: i64 = rest[1..3].parse().expect("an offset");
        let minutes: i64 = rest.get(4..6).map_or(0, |m| m.parse().expect("an offset"));
        micros -= sign * (hours * 60 + minutes) * 60_000_000;
    }
    micros
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

/// As PostgreSQL writes a `timestamptz` in UTC.
fn postgres_time(micros: i64) -> String {
    let seconds = micros.div_euclid(1_000_000);
    let fraction = micros.rem_euclid(1_000_000);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (mut year, mut day) = (1970, days);
    let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    while day < 0 {
        year -= 1;
        day += if leap(year) { 366 } else { 365 };
    }
    while day >= if leap(year) { 366 } else { 365 } {
        day -= if leap(year) { 366 } else { 365 };
        year += 1;
    }
    let february = if leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < length {
            break;
        }
        day -= length;
        month += 1;
    }
    let mut text = format!(
        "{year:04}-{month:02}-{:02} {:02}:{:02}:{:02}",
        day + 1,
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    );
    if fraction > 0 {
        text += format!(".{fraction:06}").trim_end_matches('0');
    }
    text + "+00"
}

/// One user's reading of a world.
pub struct Viewer<'a> {
    pub world: &'a World,
    pub role: &'a str,
    pub claims: &'a Claims,
    /// Whether the old version answers.
    pub old: bool,
    /// The rows that took part in the last answer.
    pub shown: RefCell<BTreeSet<(usize, String)>>,
    /// Whether that answer has an error: a JSON `null` in a column that GraphQL
    /// promises a value of. Its field is then missing, and the rest is there.
    pub erred: std::cell::Cell<bool>,
}

impl<'a> Viewer<'a> {
    pub fn new(world: &'a World, role: &'a str, claims: &'a Claims) -> Self {
        Self {
            world,
            role,
            claims,
            old: false,
            shown: RefCell::default(),
            erred: std::cell::Cell::default(),
        }
    }

    /// The `data` that `page` answers as the root field of its table.
    pub fn answer(&self, page: &Page) -> Result<Value, Stop> {
        self.admit(page.table)?;
        self.admit_fields(page.table, &page.fields)?;
        if let Some(filter) = &page.filter {
            self.admit_filter(page.table, filter)?;
        }
        let rows = self.world.tables[page.table]
            .iter()
            .map(|(key, row)| (key, row, None))
            .collect();
        let name = self.world.app.tables[page.table].name.clone();
        Ok(json!({ name: self.page(page, rows)? }))
    }

    /// Whether the user lacks a claim that some policy of their role compares.
    /// With the protocol each request names the claims of all policies that the
    /// role's clients are told of, so it may be refused whatever it asks for.
    pub fn lacks_a_claim(&self) -> bool {
        self.world.app.protocol_key.is_some()
            && (0..self.world.app.tables.len())
                .filter(|table| self.world.app.grant(self.role, *table).is_some())
                .any(|table| self.admit(table).is_err())
    }

    /// Whether every claim that the policy of `table` needs is one that the
    /// user has and the column can be compared with. Also without a row.
    fn admit(&self, table: usize) -> Result<(), Stop> {
        let grant = self.world.app.grant(self.role, table);
        match &grant.expect("queries ask for granted tables").rows {
            Some(policy) => self.admit_policy(table, policy),
            None => Ok(()),
        }
    }

    fn admit_policy(&self, table: usize, policy: &Policy) -> Result<(), Stop> {
        let table_of = &self.world.app.tables[table];
        match policy {
            Policy::And(items) | Policy::Or(items) => items
                .iter()
                .try_for_each(|item| self.admit_policy(table, item)),
            Policy::Not(item) => self.admit_policy(table, item),
            Policy::Cmp(column, _, rhs) => {
                self.operand(table_of.column(column).ty, rhs).map(|_| ())
            }
            Policy::In { column, values, .. } => {
                let ty = table_of.column(column).ty;
                values
                    .iter()
                    .try_for_each(|value| self.operand(ty, value).map(|_| ()))
            }
            Policy::IsNull(..) => Ok(()),
            Policy::Rel(field, predicate) => {
                self.admit_policy(table_of.rel(field).target, predicate)
            }
        }
    }

    fn admit_fields(&self, table: usize, fields: &[Field]) -> Result<(), Stop> {
        for field in fields {
            match field {
                Field::Typename | Field::Column(..) => {}
                Field::One(_, rel, fields) => {
                    let target = self.world.app.tables[table].rel(rel).target;
                    self.admit(target)?;
                    self.admit_fields(target, fields)?;
                }
                Field::Many(_, _, page) => {
                    self.admit(page.table)?;
                    self.admit_fields(page.table, &page.fields)?;
                    if let Some(filter) = &page.filter {
                        self.admit_filter(page.table, filter)?;
                    }
                }
                Field::Aggregate {
                    rel, filter, nodes, ..
                } => {
                    let target = self.world.app.tables[table].rel(rel).target;
                    self.admit(target)?;
                    self.admit_fields(target, nodes.as_deref().unwrap_or_default())?;
                    if let Some(filter) = filter {
                        self.admit_filter(target, filter)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn admit_filter(&self, table: usize, filter: &Filter) -> Result<(), Stop> {
        match filter {
            Filter::And(items) | Filter::Or(items) => items
                .iter()
                .try_for_each(|item| self.admit_filter(table, item)),
            Filter::Not(item) => self.admit_filter(table, item),
            Filter::Rel(rel, item) => {
                let target = self.world.app.tables[table].rel(rel).target;
                self.admit(target)?;
                self.admit_filter(target, item)
            }
            Filter::In(column, ..)
                if self.old
                    && self.world.dialect == Dialect::Postgres
                    && self.world.app.tables[table].column(column).ty == Ty::Time =>
            {
                Err(Stop::OldFails)
            }
            _ => Ok(()),
        }
    }

    fn operand(&self, ty: Ty, operand: &Operand) -> Result<Cell, Stop> {
        let name = match operand {
            Operand::Lit(cell) => return Ok(cell.clone()),
            Operand::Claim(name) => name,
        };
        let raw = self.claims.get(name).ok_or(Stop::Refused)?;
        let parsed = match ty {
            Ty::Text => Some(Cell::Text(raw.clone())),
            Ty::Time => Some(Cell::Time(raw.clone())),
            // Also below zero for a column that is not: nothing equals that, and
            // every row is above it.
            Ty::Int | Ty::Uint => raw.parse().ok().map(Cell::Int),
            Ty::Float => raw.parse().ok().map(Cell::Float),
            Ty::Bool => match raw.as_str() {
                "true" | "TRUE" | "1" => Some(Cell::Bool(true)),
                "false" | "FALSE" | "0" => Some(Cell::Bool(false)),
                _ => None,
            },
            Ty::Json | Ty::Bytes => None,
        };
        parsed.ok_or(Stop::Refused)
    }

    fn policy(&self, table: usize, row: &Row, policy: &Policy) -> Result<Truth, Stop> {
        let of = &self.world.app.tables[table];
        match policy {
            Policy::And(items) => all(items.iter().map(|item| self.policy(table, row, item))),
            Policy::Or(items) => any(items.iter().map(|item| self.policy(table, row, item))),
            Policy::Not(item) => Ok(self.policy(table, row, item)?.map(|truth| !truth)),
            Policy::Cmp(column, op, rhs) => {
                let rhs = self.operand(of.column(column).ty, rhs)?;
                self.test(&row[column], *op, &rhs)
            }
            Policy::In {
                column,
                values,
                negated,
            } => {
                let ty = of.column(column).ty;
                let values: Result<Vec<Cell>, Stop> =
                    values.iter().map(|value| self.operand(ty, value)).collect();
                self.is_in(&row[column], &values?, *negated)
            }
            Policy::IsNull(column, is_null) => {
                Ok(Some(matches!(row[column], Cell::Null) == *is_null))
            }
            // A policy reads the related rows themselves, whether this role
            // may see them or not.
            Policy::Rel(field, predicate) => {
                let rel = of.rel(field);
                let related = self.world.related(rel, table, row);
                exists(
                    related
                        .iter()
                        .map(|(_, other, _)| self.policy(rel.target, other, predicate)),
                )
            }
        }
    }

    /// Whether `row` meets one policy.
    pub fn meets(&self, table: usize, row: &Row, policy: &Policy) -> Result<bool, Stop> {
        Ok(self.policy(table, row, policy)? == Some(true))
    }

    fn filter(&self, table: usize, row: &Row, filter: &Filter) -> Result<Truth, Stop> {
        match filter {
            Filter::All => Ok(Some(true)),
            Filter::And(items) => all(items.iter().map(|item| self.filter(table, row, item))),
            // No alternative at all adds no condition.
            Filter::Or(items) if items.is_empty() => Ok(Some(true)),
            Filter::Or(items) => any(items.iter().map(|item| self.filter(table, row, item))),
            Filter::Not(item) => Ok(self.filter(table, row, item)?.map(|truth| !truth)),
            // `null` as an operand adds no condition.
            Filter::Column(_, _, Cell::Null) => Ok(Some(true)),
            Filter::Column(column, Test::Is(op), rhs) => self.test(&row[column], *op, rhs),
            Filter::Column(column, Test::Icontains, rhs) => Ok(match (&row[column], rhs) {
                (Cell::Text(text), Cell::Text(part)) => Some(
                    text.to_ascii_lowercase()
                        .contains(&part.to_ascii_lowercase()),
                ),
                _ => None,
            }),
            Filter::In(column, negated, values) => self.is_in(&row[column], values, *negated),
            Filter::IsNull(column, is_null) => {
                Ok(Some(matches!(row[column], Cell::Null) == *is_null))
            }
            // A client's condition counts only the related rows it may see.
            Filter::Rel(field, item) => {
                let rel = self.world.app.tables[table].rel(field);
                let related = self.world.related(rel, table, row);
                exists(related.iter().map(|(_, other, _)| {
                    all([
                        self.visible(rel.target, other).map(Some),
                        self.filter(rel.target, other, item),
                    ]
                    .into_iter())
                }))
            }
        }
    }

    fn test(&self, value: &Cell, op: Op, rhs: &Cell) -> Result<Truth, Stop> {
        if let Op::Like | Op::Ilike = op {
            return Ok(match (value, rhs) {
                (Cell::Text(text), Cell::Text(pattern)) => {
                    let fold = |text: &str| match op {
                        Op::Ilike => text.to_ascii_lowercase(),
                        _ => text.to_owned(),
                    };
                    let (text, pattern) = (fold(text), fold(pattern));
                    let text: Vec<char> = text.chars().collect();
                    Some(like(&text, &pattern.chars().collect::<Vec<char>>()))
                }
                _ => None,
            });
        }
        let order = self.world.compare(value, rhs)?;
        Ok(order.map(|order| match op {
            Op::Eq => order.is_eq(),
            Op::Neq => order.is_ne(),
            Op::Gt => order.is_gt(),
            Op::Gte => order.is_ge(),
            Op::Lt => order.is_lt(),
            Op::Lte => order.is_le(),
            Op::Like | Op::Ilike => unreachable!("handled above"),
        }))
    }

    fn is_in(&self, value: &Cell, values: &[Cell], negated: bool) -> Result<Truth, Stop> {
        let found = any(values.iter().map(|other| self.test(value, Op::Eq, other)))?;
        Ok(if negated {
            found.map(|found| !found)
        } else {
            found
        })
    }

    /// Whether the row policy of `table` lets this user read `row`.
    pub fn visible(&self, table: usize, row: &Row) -> Result<bool, Stop> {
        match self.world.app.grant(self.role, table) {
            None => Ok(false),
            Some(grant) => match &grant.rows {
                None => Ok(true),
                Some(policy) => Ok(self.policy(table, row, policy)? == Some(true)),
            },
        }
    }

    fn page(
        &self,
        page: &Page,
        rows: Vec<(&String, &Row, Option<&String>)>,
    ) -> Result<Value, Stop> {
        let app = &self.world.app;
        let mut found = Vec::new();
        for (key, row, _) in rows {
            if self.visible(page.table, row)?
                && match &page.filter {
                    Some(filter) => self.filter(page.table, row, filter)? == Some(true),
                    None => true,
                }
            {
                found.push((key, row));
            }
        }
        let mut stop = None;
        found.sort_by(|(_, a), (_, b)| {
            for (column, dir) in &page.order {
                match self.order(&a[column], &b[column], *dir) {
                    Ok(Ordering::Equal) => {}
                    Ok(order) => return order,
                    Err(reason) => {
                        stop = Some(reason);
                        return Ordering::Equal;
                    }
                }
            }
            for column in &app.tables[page.table].key {
                match self.world.compare(&a[column], &b[column]) {
                    Ok(Some(Ordering::Equal)) => {}
                    Ok(Some(order)) => return order,
                    _ => stop = Some(Stop::Unknown("the order of a key")),
                }
            }
            Ordering::Equal
        });
        if let Some(stop) = stop {
            return Err(stop);
        }
        let grant = app.grant(self.role, page.table).expect("granted");
        let asked = match page.limit {
            Some(limit) if limit >= 0 => limit as u64,
            _ => 100,
        };
        let limit = asked.min(grant.limit.unwrap_or(u64::MAX)).min(1000) as usize;
        let offset = page.offset.unwrap_or(0) as usize;
        let rows = found.into_iter().skip(offset).take(limit);
        rows.map(|(key, row)| {
            self.shown.borrow_mut().insert((page.table, key.clone()));
            self.object(page.table, row, &page.fields)
        })
        .collect::<Result<Vec<Value>, Stop>>()
        .map(Value::Array)
    }

    fn order(&self, a: &Cell, b: &Cell, dir: Dir) -> Result<Ordering, Stop> {
        let (a_null, b_null) = (matches!(a, Cell::Null), matches!(b, Cell::Null));
        if a_null || b_null {
            // SQLite sorts nulls below every value, PostgreSQL above.
            let first = dir.nulls_first.unwrap_or(match self.world.dialect {
                Dialect::Sqlite => !dir.descending,
                Dialect::Postgres => dir.descending,
            });
            return Ok(match (a_null, b_null) {
                (true, true) => Ordering::Equal,
                (true, false) if first => Ordering::Less,
                (false, true) if !first => Ordering::Less,
                _ => Ordering::Greater,
            });
        }
        let order = self.world.compare(a, b)?.expect("neither is null");
        Ok(if dir.descending {
            order.reverse()
        } else {
            order
        })
    }

    fn object(&self, table: usize, row: &Row, fields: &[Field]) -> Result<Value, Stop> {
        let of = &self.world.app.tables[table];
        let mut object = Map::new();
        for field in fields {
            match field {
                Field::Typename => {
                    object.insert("__typename".into(), json!(of.model));
                }
                Field::Column(alias, name) => {
                    let column = of.column(name);
                    let value = self.world.output(column.ty, &row[name], self.old);
                    if value.is_null() && !column.nullable {
                        self.erred.set(true);
                        continue;
                    }
                    object.insert(alias.clone(), value);
                }
                Field::One(alias, field, fields) => {
                    let rel = of.rel(field);
                    let mut value = Value::Null;
                    for (key, other, _) in self.world.related(rel, table, row) {
                        if self.visible(rel.target, other)? {
                            self.shown.borrow_mut().insert((rel.target, key.clone()));
                            value = self.object(rel.target, other, fields)?;
                        }
                    }
                    object.insert(alias.clone(), value);
                }
                Field::Many(alias, field, page) => {
                    let rel = of.rel(field);
                    let related = self.world.related(rel, table, row);
                    object.insert(alias.clone(), self.page(page, related)?);
                }
                Field::Aggregate {
                    alias,
                    rel,
                    filter,
                    count,
                    nodes,
                } => {
                    let rel = of.rel(rel);
                    let related = self.world.related(rel, table, row);
                    let mut answer = Map::new();
                    if *count {
                        let mut number = 0;
                        for (key, other, _) in &related {
                            let passes = self.visible(rel.target, other)?
                                && match filter {
                                    Some(filter) => {
                                        self.filter(rel.target, other, filter)? == Some(true)
                                    }
                                    None => true,
                                };
                            if passes {
                                self.shown.borrow_mut().insert((rel.target, (*key).clone()));
                                number += 1;
                            }
                        }
                        answer.insert("aggregate".into(), json!({ "count": number }));
                    }
                    if let Some(nodes) = nodes {
                        let page = Page {
                            table: rel.target,
                            filter: filter.clone(),
                            order: Vec::new(),
                            limit: None,
                            offset: None,
                            fields: nodes.clone(),
                        };
                        answer.insert("nodes".into(), self.page(&page, related)?);
                    }
                    object.insert(alias.clone(), Value::Object(answer));
                }
            }
        }
        // A row of which every field was left out is null, in both versions.
        Ok(match object.is_empty() {
            true => Value::Null,
            false => Value::Object(object),
        })
    }

    /// Everything that this user may read at all, whatever they ask: each
    /// visible row's granted columns, and the links of a many-to-many
    /// relationship between two rows that they see.
    pub fn sight(&self) -> Result<Sight, Stop> {
        let app = &self.world.app;
        let mut sight = Sight::default();
        for (table, of) in app.tables.iter().enumerate() {
            let Some(grant) = app.grant(self.role, table) else {
                continue;
            };
            // Without the claims for its policy this user reads none of it.
            if self.admit(table).is_err() {
                continue;
            }
            for (key, row) in &self.world.tables[table] {
                if !self.visible(table, row)? {
                    continue;
                }
                let granted = |name: &&String| match &grant.columns {
                    None => true,
                    Some(columns) => columns.contains(name),
                };
                let columns = of.columns.iter().map(|column| &column.name);
                let cells = columns
                    .filter(granted)
                    .map(|name| (name.clone(), row[name].clone()));
                sight.rows.insert((table, key.clone()), cells.collect());
                for rel in of.rels.iter().filter(|rel| rel.kind == RelKind::ManyToMany) {
                    if app.grant(self.role, rel.target).is_none() || self.admit(rel.target).is_err()
                    {
                        continue;
                    }
                    for (_, other, edge) in self.world.related(rel, table, row) {
                        if self.visible(rel.target, other)? {
                            let through = rel.through.expect("a join table");
                            let edge = edge.expect("the join row").clone();
                            sight.edges.insert((through, edge));
                        }
                    }
                }
            }
        }
        Ok(sight)
    }
}

/// What one user may see at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub rows: BTreeMap<(usize, String), Row>,
    pub edges: BTreeSet<(usize, String)>,
}

fn all(items: impl Iterator<Item = Result<Truth, Stop>>) -> Result<Truth, Stop> {
    let mut truth = Some(true);
    for item in items {
        truth = match (truth, item?) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (None, _) | (_, None) => None,
            _ => Some(true),
        };
    }
    Ok(truth)
}

fn any(items: impl Iterator<Item = Result<Truth, Stop>>) -> Result<Truth, Stop> {
    let mut truth = Some(false);
    for item in items {
        truth = match (truth, item?) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (None, _) | (_, None) => None,
            _ => Some(false),
        };
    }
    Ok(truth)
}

/// `EXISTS`, which is never null.
fn exists(items: impl Iterator<Item = Result<Truth, Stop>>) -> Result<Truth, Stop> {
    Ok(Some(any(items)? == Some(true)))
}

/// SQL `LIKE` with `\` as its escape character.
fn like(text: &[char], pattern: &[char]) -> bool {
    match pattern {
        [] => text.is_empty(),
        ['%', rest @ ..] => (0..=text.len()).any(|skip| like(&text[skip..], rest)),
        ['_', rest @ ..] => !text.is_empty() && like(&text[1..], rest),
        ['\\', escaped, rest @ ..] => text.first() == Some(escaped) && like(&text[1..], rest),
        [same, rest @ ..] => text.first() == Some(same) && like(&text[1..], rest),
    }
}

/// Whether two JSON values are the same answer. Numbers are compared by
/// value: one database writes the float 2 as `2`, the other as `2.0`.
pub fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let whole = |n: &serde_json::Number| {
                n.as_i64()
                    .map(i128::from)
                    .or_else(|| n.as_u64().map(i128::from))
            };
            match (whole(x), whole(y)) {
                (Some(x), Some(y)) => x == y,
                _ => x.as_f64() == y.as_f64(),
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_json(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(name, x)| y.get(name).is_some_and(|y| same_json(x, y)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_written_as_postgres_does() {
        for (spelled, written) in [
            ("2024-02-29T23:30:00-01:00", "2024-03-01 00:30:00+00"),
            ("1969-12-31 23:59:59.5Z", "1969-12-31 23:59:59.5+00"),
            (
                "2000-01-01T00:00:00.000120+00",
                "2000-01-01 00:00:00.00012+00",
            ),
            (
                "2024-12-31T23:59:59.999999Z",
                "2024-12-31 23:59:59.999999+00",
            ),
        ] {
            assert_eq!(postgres_time(instant(spelled)), written, "{spelled}");
        }
    }

    #[test]
    fn like_knows_wildcards_and_escapes() {
        let like = |text: &str, pattern: &str| {
            let chars = |text: &str| text.chars().collect::<Vec<_>>();
            super::like(&chars(text), &chars(pattern))
        };
        assert!(like("abc", "a%"));
        assert!(like("abc", "%b%"));
        assert!(like("a%c", "a\\%c"));
        assert!(!like("abc", "a\\%c"));
        assert!(like("abc", "a_c"));
        assert!(!like("abbc", "a_c"));
        assert!(like("", "%"));
    }
}
