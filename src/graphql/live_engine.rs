//! Which live reads a committed change can alter, decided from the change
//! itself: no I/O, no clock, no database.
//!
//! A live read is a set of *scans* ([`Scan`]): its root page, each nested
//! relationship, the join table between them, each set it counts, and each
//! set of rows a relationship condition looks for. A scan holds the rows of
//! one table that meet one condition (row policy and client `where`) and are
//! *linked* to a row another scan of the read holds: a comment to its post by
//! `post_id`, a post to the memberships its policy looks for.
//!
//! A changed row can alter a read in two ways only. A scan of its table holds
//! the row, or the row's new version meets that scan's condition and links.
//! Why no other row can, from the root down: the root page starts at its first
//! row and is totally ordered, so a row it does not hold and does not admit
//! was not in it and still is not. While the root holds the same rows, their
//! links are the same, so the same holds for every scan that hangs on it.
//!
//! What the rows of a scan have in common is its [`Shape`]: the table, the
//! condition with its claims and arguments left open, and which columns link
//! it. Reads and changes meet on [`Topic`]s. A waiting read is indexed under
//! the topics it asks for; a change offers the topics below, and only the
//! reads found under them wake:
//!
//! | topic | a change offers it | a read asks for it |
//! |---|---|---|
//! | `AnyChange` | always | when it cannot say what it reads |
//! | `Table` | for each table it names | for each table it reads that is not routed by row |
//! | `Row` | for each row it writes | for each row its last result holds |
//! | `Admitted` | for the values its new row compares to claims, arguments and a link | for its own claims and arguments, with each row it holds at the link |
//! | `Everyone` | when no value singles out the reads it may alter | for each shape it scans |
//!
//! So a commit costs a few index lookups per row and shape, however many
//! reads wait. What a woken read does with the change is its own decision
//! ([`RowRead::touched_by`]); being offered one too many is harmless.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use serde_json::Value as JsonValue;

use super::compile::{parse_claim, BindValue, ScannedRow};
use super::filter::{ClaimRef, CmpOp, FilterExpr, LitValue, Operand, Truth};
use crate::read_model::{ReadModelChange, RowChange};
use crate::table::{ColumnType, RowValue, RowValues, TableSchema};

/// Changes kept for reads that are not waiting. One that falls further behind
/// is told that anything may have changed.
const MAX_CHANGES: usize = 1_024;

/// Alternatives one condition is split into at most.
const MAX_ALTERNATIVES: usize = 64;

/// Shapes of one table that are read at once before clients' filters are left
/// out of new ones. Every commit to the table is held against each shape, and
/// a client chooses the form of its `where`.
const MAX_SHAPES: usize = 512;

/// Marks a claim that stands for a literal of the condition, by its position.
/// No session has a claim of that name: it is not a header name.
const ARGUMENT: char = '?';

/// What a [`Topic`] stands for.
#[derive(Hash)]
enum Subject<'a> {
    AnyChange,
    Table(&'a str),
    Row(&'a str, &'a [BindValue]),
    /// The values of linked columns, whichever scan they are from.
    Key(&'a [BindValue]),
    /// Shape, alternative, the values that alternative compares to claims and
    /// arguments, and the [`Key`](Self::Key) of its first link.
    Admitted(u64, usize, &'a [BindValue], Option<Topic>),
    /// Shape.
    Everyone(u64),
}

/// An index entry: the hash of a [`Subject`], so that a waiting read costs a
/// few words. Two subjects with one hash only wake a read for nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Topic(u64);

impl From<Subject<'_>> for Topic {
    fn from(subject: Subject<'_>) -> Self {
        let mut hasher = DefaultHasher::new();
        subject.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// The topics a waiting read asks for.
#[derive(Clone, Debug)]
pub(crate) struct Interest {
    topics: Vec<Topic>,
    /// How many of them, from the first, wake many reads at once: every read
    /// of a table or of a shape, and not this one for its own rows.
    wholesale: usize,
}

impl Interest {
    fn new(wholesale: BTreeSet<Topic>, own: BTreeSet<Topic>) -> Self {
        Self {
            wholesale: wholesale.len(),
            topics: wholesale.into_iter().chain(own).collect(),
        }
    }

    pub(crate) fn any_change() -> Self {
        Self::new(BTreeSet::from([Subject::AnyChange.into()]), BTreeSet::new())
    }

    pub(crate) fn tables(tables: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let tables = tables
            .into_iter()
            .map(|table| Subject::Table(table.as_ref()).into());
        Self::new(tables.collect(), BTreeSet::new())
    }
}

/// A published change and the topics it offers.
#[derive(Debug, Default)]
pub(crate) struct Offer {
    pub(crate) change: ReadModelChange,
    topics: BTreeSet<Topic>,
}

impl Offer {
    /// Whether the change wakes a read for its own rows, and not every read
    /// of its tables or its shapes with it.
    pub(crate) fn singles_out(&self, interest: &Interest) -> bool {
        let wholesale = &interest.topics[..interest.wholesale];
        !self.change.is_empty() && !wholesale.iter().any(|topic| self.topics.contains(topic))
    }
}

/// One table as one condition admits its rows: what every scan of it under
/// that condition shares, whoever reads.
#[derive(Debug)]
pub(crate) struct Shape {
    id: u64,
    schema: TableSchema,
    condition: FilterExpr,
    links: Vec<Link>,
    /// The claims and arguments the condition reads, in the order
    /// [`Scan::claims`] holds them.
    claims: Vec<String>,
    /// The condition as a disjunction: a row it admits meets one of these.
    alternatives: Vec<Alternative>,
}

/// A row meets a link if a row that some other scan of the read holds has the
/// same values as its `columns`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    /// The relationship of the condition that is true exactly when the link
    /// is met. `None`: the scan has only rows that meet the link.
    pub(crate) relationship: Option<FilterExpr>,
    pub(crate) columns: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct Alternative {
    /// Links that must be met. The index looks the first one up.
    links: Vec<usize>,
    /// `column = claim` pairs, which the index looks up.
    equal: Vec<Equality>,
    /// Everything else that must hold.
    rest: Vec<FilterExpr>,
}

impl Alternative {
    /// Whether nothing in it tells one read of the shape from another.
    fn is_open(&self) -> bool {
        self.links.is_empty() && self.equal.is_empty()
    }

    /// Whether every read that brings the same arguments meets it together.
    fn is_shared(&self) -> bool {
        self.links.is_empty()
            && self
                .equal
                .iter()
                .all(|equality| equality.claim.header.starts_with(ARGUMENT))
    }
}

/// An alternative a row may meet, and the row's values that decide whose.
struct Met {
    alternative: usize,
    /// What its equalities compare to a claim.
    values: Vec<BindValue>,
    /// The [`Subject::Key`] of the row's columns at each of its links.
    links: Vec<Topic>,
}

#[derive(Clone, Debug)]
struct Equality {
    column: String,
    column_type: ColumnType,
    claim: ClaimRef,
}

type Claims<'a> = &'a dyn Fn(&ClaimRef, &ColumnType) -> Option<LitValue>;

impl Shape {
    fn new(id: u64, schema: &TableSchema, condition: FilterExpr, links: Vec<Link>) -> Self {
        let mut claims = BTreeSet::new();
        condition.visit_claims(|claim| {
            claims.insert(claim.to_string());
        });
        let linked = Alternative {
            links: (0..links.len())
                .filter(|link| links[*link].relationship.is_none())
                .collect(),
            ..Alternative::default()
        };
        Self {
            id,
            alternatives: conjoin(vec![linked], alternatives(schema, &links, &condition)),
            claims: claims.into_iter().collect(),
            schema: schema.clone(),
            condition,
            links,
        }
    }

    pub(crate) fn table(&self) -> &str {
        &self.schema.table_name
    }

    /// The claims a subscriber must bring, in order.
    pub(crate) fn claims(&self) -> &[String] {
        &self.claims
    }

    /// The row's identity, or `None` when a key column has no one spelling.
    fn row_topic(
        &self,
        mut value: impl FnMut(&str, &ColumnType) -> Option<BindValue>,
    ) -> Option<Topic> {
        let key = self
            .schema
            .primary_key
            .columns
            .iter()
            .map(|name| value(name, column_type(&self.schema, name)?))
            .collect::<Option<Vec<_>>>()?;
        Some(Subject::Row(&self.schema.table_name, &key).into())
    }

    fn written_row(&self, change: &RowChange) -> Option<Topic> {
        self.row_topic(|column, column_type| stored(column_type, change.key.get(column)?))
    }

    /// The alternatives `row` may meet under `claims`. `None` when that is
    /// not decidable from the row.
    fn meets(&self, row: &RowValues, claims: Claims<'_>) -> Option<Vec<Met>> {
        let mut cells = serde_json::Map::new();
        self.condition.visit_columns(|name| {
            let column = self.schema.columns.iter().find(|c| c.column_name == name);
            // A cell that is left out is unknown to the condition, not false.
            if let Some((column, value)) = column.zip(row.get(name)) {
                if let Some(cell) = cell(&column.column_type, value) {
                    cells.insert(column.field_name.clone(), cell);
                }
            }
        });
        // NULL equals no claim and no key: the second `None`.
        let value = |column: &str, column_type| match stored(column_type, row.get(column)?)? {
            BindValue::Null => Some(None),
            value => Some(Some(value)),
        };
        let mut met = Vec::new();
        'alternatives: for (index, alternative) in self.alternatives.iter().enumerate() {
            let fails =
                |filter: &FilterExpr| filter.evaluate(&self.schema, &cells, claims) == Truth::False;
            if alternative.rest.iter().any(fails) {
                continue;
            }
            let mut values = Vec::with_capacity(alternative.equal.len());
            for equality in &alternative.equal {
                match value(&equality.column, &equality.column_type)? {
                    None => continue 'alternatives,
                    Some(value) => values.push(value),
                }
            }
            let mut links = Vec::with_capacity(alternative.links.len());
            for link in &alternative.links {
                let mut key = Vec::new();
                for column in &self.links[*link].columns {
                    match value(column, column_type(&self.schema, column)?)? {
                        None => continue 'alternatives,
                        Some(value) => key.push(value),
                    }
                }
                links.push(Subject::Key(&key).into());
            }
            met.push(Met {
                alternative: index,
                values,
                links,
            });
        }
        Some(met)
    }

    /// What a change offers when a row of it meets an alternative, and what a
    /// read asks for with its own `values` and the `key` of a row it holds.
    fn admitted(&self, alternative: usize, values: &[BindValue], key: Option<Topic>) -> Topic {
        Subject::Admitted(self.id, alternative, values, key).into()
    }

    /// The topics `change` offers the reads it may alter, or `None` when that
    /// may be every read of the shape: it does not name its rows, or a row is
    /// admitted whatever the claims, or that is not decidable.
    fn offers(&self, change: &ReadModelChange) -> Option<Vec<Topic>> {
        let mut topics = Vec::new();
        for change in change.rows.get(&self.schema.table_name)? {
            topics.push(self.written_row(change)?);
            let Some(row) = &change.row else { continue };
            for met in self.meets(row, &|_, _| None)? {
                if self.alternatives[met.alternative].is_open() {
                    return None;
                }
                topics.push(self.admitted(
                    met.alternative,
                    &met.values,
                    met.links.first().copied(),
                ));
            }
        }
        Some(topics)
    }
}

/// Split a filter into alternatives, so that each `column = claim` and each
/// link in it can be looked up. Leaving a conjunct out of an alternative only
/// widens it, so whatever is not split stays whole in `rest`.
fn alternatives(schema: &TableSchema, links: &[Link], filter: &FilterExpr) -> Vec<Alternative> {
    let split = match filter {
        FilterExpr::Or(any) => any
            .iter()
            .flat_map(|filter| alternatives(schema, links, filter))
            .collect(),
        FilterExpr::And(all) => all
            .iter()
            .map(|filter| alternatives(schema, links, filter))
            .fold(vec![Alternative::default()], conjoin),
        FilterExpr::In {
            column,
            values,
            negated: false,
        } => values
            .iter()
            .flat_map(|value| {
                let equal = FilterExpr::Cmp {
                    column: column.clone(),
                    op: CmpOp::Eq,
                    rhs: value.clone(),
                };
                alternatives(schema, links, &equal)
            })
            .collect(),
        FilterExpr::Cmp {
            column,
            op: CmpOp::Eq,
            rhs: Operand::Claim(claim),
        } => column_type(schema, column)
            .filter(|column_type| has_one_spelling(column_type))
            .map(|column_type| Alternative {
                equal: vec![Equality {
                    column: column.clone(),
                    column_type: column_type.clone(),
                    claim: claim.clone(),
                }],
                ..Alternative::default()
            })
            .into_iter()
            .collect(),
        FilterExpr::Rel { .. } => links
            .iter()
            .position(|link| link.relationship.as_ref() == Some(filter))
            .map(|link| Alternative {
                links: vec![link],
                ..Alternative::default()
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    let nothing_to_look_up = split.iter().all(Alternative::is_open);
    if nothing_to_look_up || split.len() > MAX_ALTERNATIVES {
        return vec![Alternative {
            rest: vec![filter.clone()],
            ..Alternative::default()
        }];
    }
    split
}

/// Every pairing of two conjuncts' alternatives.
fn conjoin(left: Vec<Alternative>, right: Vec<Alternative>) -> Vec<Alternative> {
    if left.len() * right.len() > MAX_ALTERNATIVES {
        return left;
    }
    left.iter()
        .flat_map(|left| {
            right.iter().map(|right| Alternative {
                links: [left.links.as_slice(), &right.links].concat(),
                equal: [left.equal.as_slice(), &right.equal].concat(),
                rest: [left.rest.as_slice(), &right.rest].concat(),
            })
        })
        .collect()
}

pub(crate) fn column_type<'s>(schema: &'s TableSchema, name: &str) -> Option<&'s ColumnType> {
    let column = schema.columns.iter().find(|c| c.column_name == name)?;
    Some(&column.column_type)
}

/// Whether SQL calls two values of the type equal exactly when they are
/// spelled the same. Timestamps and floats are not; generated text columns
/// compare bytewise on both backends.
fn has_one_spelling(column_type: &ColumnType) -> bool {
    matches!(
        column_type,
        ColumnType::Text | ColumnType::Boolean | ColumnType::Integer | ColumnType::UnsignedInteger
    )
}

/// A written value as [`parse_claim`] spells it. `None` when the type has more
/// than one spelling, or the writer's type is not the column's (the database
/// may have converted it).
fn stored(column_type: &ColumnType, value: &RowValue) -> Option<BindValue> {
    match (column_type, value) {
        (_, RowValue::Null) => Some(BindValue::Null),
        (ColumnType::Text, RowValue::String(text)) => Some(BindValue::Text(text.clone())),
        (ColumnType::Boolean, RowValue::Bool(value)) => Some(BindValue::Bool(*value)),
        (ColumnType::Integer | ColumnType::UnsignedInteger, RowValue::I64(value)) => {
            Some(BindValue::I64(*value))
        }
        (ColumnType::Integer | ColumnType::UnsignedInteger, RowValue::U64(value)) => {
            i64::try_from(*value).ok().map(BindValue::I64)
        }
        _ => None,
    }
}

/// A written value as [`FilterExpr::evaluate`] reads it. `None` when JSON has
/// no such value (it would read as NULL), or when the database stores another:
/// JSON written to a column of another type.
fn cell(column_type: &ColumnType, value: &RowValue) -> Option<JsonValue> {
    let exact = match value {
        RowValue::F64(number) => number.is_finite(),
        RowValue::Json(json) => *column_type == ColumnType::Json && !json.is_null(),
        _ => true,
    };
    exact.then(|| value.clone().into_json())
}

/// Whether a query result spells a value of the type as [`stored`] does, so
/// that the rows it holds can be told by it.
pub(crate) fn identifies(column_type: &ColumnType) -> bool {
    matches!(
        column_type,
        ColumnType::Text | ColumnType::Integer | ColumnType::UnsignedInteger
    )
}

/// A column of a scanned row, spelled as [`stored`] does. The compiler
/// selects integers as decimal text.
fn scanned(column_type: &ColumnType, value: &JsonValue) -> Option<BindValue> {
    match (column_type, value) {
        (_, JsonValue::Null) => Some(BindValue::Null),
        (ColumnType::Text, JsonValue::String(text)) => Some(BindValue::Text(text.clone())),
        (ColumnType::Integer | ColumnType::UnsignedInteger, JsonValue::String(text)) => {
            text.parse().ok().map(BindValue::I64)
        }
        _ => None,
    }
}

/// `condition` with every literal replaced by an argument, and the values of
/// the arguments as claims are spelled. Reads that differ only in what they
/// compare to then share a shape, and the index looks the values up.
pub(crate) fn parameterize(condition: &FilterExpr) -> (FilterExpr, Vec<String>) {
    fn operand(operand: &mut Operand, arguments: &mut Vec<String>) {
        let text = match operand {
            Operand::Lit(LitValue::String(text)) => std::mem::take(text),
            Operand::Lit(LitValue::I64(value)) => value.to_string(),
            Operand::Lit(LitValue::F64(value)) => value.to_string(),
            Operand::Lit(LitValue::Bool(value)) => value.to_string(),
            // No claim spells these.
            Operand::Lit(LitValue::Null | LitValue::Json(_)) | Operand::Claim(_) => return,
        };
        *operand = Operand::Claim(ClaimRef {
            header: format!("{ARGUMENT}{}", arguments.len()),
        });
        arguments.push(text);
    }
    fn open(filter: &mut FilterExpr, arguments: &mut Vec<String>) {
        match filter {
            FilterExpr::And(filters) | FilterExpr::Or(filters) => {
                filters
                    .iter_mut()
                    .for_each(|filter| open(filter, arguments));
            }
            FilterExpr::Not(filter)
            | FilterExpr::Rel {
                predicate: filter, ..
            } => open(filter, arguments),
            FilterExpr::Cmp { rhs, .. } => operand(rhs, arguments),
            FilterExpr::In { values, .. } => {
                values
                    .iter_mut()
                    .for_each(|value| operand(value, arguments));
            }
            FilterExpr::IsNull { .. } => {}
        }
    }
    let (mut condition, mut arguments) = (condition.clone(), Vec::new());
    open(&mut condition, &mut arguments);
    (condition, arguments)
}

/// The relationship conditions on a model's own rows, outermost first.
pub(crate) fn relationships(filter: &FilterExpr) -> Vec<&FilterExpr> {
    match filter {
        FilterExpr::And(filters) | FilterExpr::Or(filters) => {
            filters.iter().flat_map(relationships).collect()
        }
        FilterExpr::Not(filter) => relationships(filter),
        FilterExpr::Rel { .. } => vec![filter],
        FilterExpr::Cmp { .. } | FilterExpr::In { .. } | FilterExpr::IsNull { .. } => Vec::new(),
    }
}

/// A condition that every row meets.
pub(crate) fn all_rows() -> FilterExpr {
    FilterExpr::And(Vec::new())
}

/// Which of the arguments of [`parameterize`] a claim of its condition is.
pub(crate) fn argument(claim: &str) -> Option<usize> {
    claim.strip_prefix(ARGUMENT)?.parse().ok()
}

/// One subscriber's live read, as the scans its statement consists of.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowRead {
    pub(crate) scans: Vec<Scan>,
    /// Where the links of the scans find the rows they compare to.
    pub(crate) sources: Vec<Source>,
    /// The tables it also reads in a way that no scan describes: any change
    /// to them may alter it.
    pub(crate) tables: BTreeSet<String>,
}

/// One table as one read scans it.
#[derive(Clone, Debug)]
pub(crate) struct Scan {
    /// What the statement calls the scan ([`ScannedRow::scan`]). Its rows'
    /// first values are their primary key.
    pub(crate) id: usize,
    pub(crate) shape: Arc<Shape>,
    /// The values of [`Shape::claims`], as the session spells them.
    pub(crate) claims: Vec<String>,
    /// For each link of the shape, its place in [`RowRead::sources`].
    pub(crate) links: Vec<usize>,
}

/// Columns of the rows one scan holds, for links to compare to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub(crate) scan: usize,
    /// Places in [`ScannedRow::values`], and their types.
    pub(crate) values: Vec<(usize, ColumnType)>,
}

/// The rows a read's last result holds.
#[derive(Debug)]
pub(crate) struct HeldRows {
    /// The [`Subject::Row`] of each, sorted.
    rows: Vec<Topic>,
    /// For each of [`RowRead::sources`], the [`Subject::Key`]s it holds, sorted.
    keys: Vec<Vec<Topic>>,
}

fn sorted(topics: BTreeSet<Topic>) -> Vec<Topic> {
    topics.into_iter().collect()
}

impl RowRead {
    /// The rows of one execution's result, or `None` when one of them cannot
    /// be told.
    pub(crate) fn hold(&self, scanned_rows: &[ScannedRow]) -> Option<HeldRows> {
        let mut rows = BTreeSet::new();
        let mut keys = vec![BTreeSet::new(); self.sources.len()];
        for row in scanned_rows {
            for scan in self.scans.iter().filter(|scan| scan.id == row.scan) {
                let mut key = row.values.iter();
                let topic = scan
                    .shape
                    .row_topic(|_, column_type| scanned(column_type, key.next()?))?;
                rows.insert(topic);
            }
            for (source, keys) in self.sources.iter().zip(&mut keys) {
                if source.scan != row.scan {
                    continue;
                }
                let key = source
                    .values
                    .iter()
                    .map(|(place, column_type)| scanned(column_type, row.values.get(*place)?))
                    .collect::<Option<Vec<_>>>()?;
                // A NULL links to nothing.
                if !key.contains(&BindValue::Null) {
                    keys.insert(Subject::Key(&key).into());
                }
            }
        }
        Some(HeldRows {
            rows: sorted(rows),
            keys: keys.into_iter().map(sorted).collect(),
        })
    }

    pub(crate) fn interest(&self, held: &HeldRows) -> Interest {
        let mut wholesale = BTreeSet::new();
        let mut own: BTreeSet<Topic> = held.rows.iter().copied().collect();
        for table in &self.tables {
            wholesale.insert(Subject::Table(table).into());
        }
        for scan in &self.scans {
            wholesale.insert(Subject::Everyone(scan.shape.id).into());
            if scan.asks(held, &mut wholesale, &mut own).is_none() {
                // The compiler parsed every claim already; if one does not
                // parse here, the whole table is the safe answer.
                wholesale.insert(Subject::Table(&scan.shape.schema.table_name).into());
            }
        }
        Interest::new(wholesale, own)
    }

    /// Whether `change` can alter the read whose last result holds `held`.
    pub(crate) fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        change.is_empty()
            || !self.tables.is_disjoint(&change.tables)
            || self.scans.iter().any(|scan| scan.touched_by(held, change))
    }
}

impl Scan {
    fn claim(&self, claim: &ClaimRef, column_type: &ColumnType) -> Option<BindValue> {
        let index = self.shape.claims.binary_search(&claim.header).ok()?;
        parse_claim(&self.claims[index], column_type).ok()
    }

    /// This scan's claim values for one alternative of its shape.
    fn values(&self, alternative: &Alternative) -> Option<Vec<BindValue>> {
        alternative
            .equal
            .iter()
            .map(|equality| self.claim(&equality.claim, &equality.column_type))
            .collect()
    }

    /// The keys that `held` has at a link of the shape.
    fn keys<'h>(&self, held: &'h HeldRows, link: usize) -> &'h [Topic] {
        &held.keys[self.links[link]]
    }

    /// Ask for every row the scan would admit. `None` when a claim does not
    /// parse.
    fn asks(
        &self,
        held: &HeldRows,
        wholesale: &mut BTreeSet<Topic>,
        own: &mut BTreeSet<Topic>,
    ) -> Option<()> {
        for (index, alternative) in self.shape.alternatives.iter().enumerate() {
            let values = self.values(alternative)?;
            let admitted = |key| self.shape.admitted(index, &values, key);
            match alternative.links.first() {
                Some(link) => own.extend(
                    self.keys(held, *link)
                        .iter()
                        .map(|key| admitted(Some(*key))),
                ),
                None if alternative.is_shared() => {
                    wholesale.insert(admitted(None));
                }
                None => {
                    own.insert(admitted(None));
                }
            }
        }
        Some(())
    }

    fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        let table = &self.shape.schema.table_name;
        change.tables.contains(table)
            && change.rows.get(table).is_none_or(|rows| {
                rows.iter().any(|change| {
                    self.shape
                        .written_row(change)
                        .is_none_or(|row| held.rows.binary_search(&row).is_ok())
                        || change
                            .row
                            .as_ref()
                            .is_some_and(|row| self.may_admit(held, row))
                })
            })
    }

    fn may_admit(&self, held: &HeldRows, row: &RowValues) -> bool {
        let claims = |claim: &ClaimRef, column_type: &ColumnType| {
            Some(match self.claim(claim, column_type)? {
                BindValue::Text(value) => LitValue::String(value),
                BindValue::I64(value) => LitValue::I64(value),
                BindValue::F64(value) => LitValue::F64(value),
                BindValue::Bool(value) => LitValue::Bool(value),
                _ => return None,
            })
        };
        self.shape.meets(row, &claims).is_none_or(|met| {
            met.iter().any(|met| {
                let alternative = &self.shape.alternatives[met.alternative];
                self.values(alternative).is_none_or(|own| own == met.values)
                    && alternative
                        .links
                        .iter()
                        .zip(&met.links)
                        .all(|(link, key)| self.keys(held, *link).binary_search(key).is_ok())
            })
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ReadId(u64);

/// The live reads of one engine and the changes they have yet to see. `W`
/// wakes a waiting read.
#[derive(Debug)]
pub(crate) struct LiveEngine<W> {
    /// The shapes that are read, by table.
    shapes: HashMap<String, Vec<Arc<Shape>>>,
    reads: HashMap<ReadId, Read<W>>,
    index: BTreeSet<(Topic, ReadId)>,
    /// The newest changes, from the first one that some read has yet to see.
    changes: VecDeque<Arc<Offer>>,
    /// How many changes were ever published: the position after the newest.
    published: u64,
    /// How many reads are not waiting, by the position they are at.
    behind: BTreeMap<u64, usize>,
    next_id: u64,
}

#[derive(Debug)]
struct Read<W> {
    /// What the index holds for this read. It stays indexed while it is
    /// behind, so a read whose interest did not change waits again for free.
    topics: Vec<Topic>,
    state: State<W>,
}

#[derive(Debug)]
enum State<W> {
    /// Has seen every change; the next one that offers one of its topics
    /// wakes it.
    Waiting(W),
    /// Has yet to see the changes from this position on.
    Behind(u64),
}

impl<W> Default for LiveEngine<W> {
    fn default() -> Self {
        Self {
            shapes: HashMap::new(),
            reads: HashMap::new(),
            index: BTreeSet::new(),
            changes: VecDeque::new(),
            published: 0,
            behind: BTreeMap::new(),
            next_id: 0,
        }
    }
}

impl<W> LiveEngine<W> {
    /// The shape of the rows of `schema` that meet a row policy and a client's
    /// filter, shared by everyone who reads it. When too many are read, the
    /// filter is left out: that shape is wider, and there is one per policy.
    ///
    /// The links the policy decides come before those of the filter, so
    /// leaving some out moves none that stays.
    pub(crate) fn shape(
        &mut self,
        schema: &TableSchema,
        [policy, client]: [FilterExpr; 2],
        mut links: Vec<Link>,
    ) -> Arc<Shape> {
        let id = self.next_id();
        let shapes = self.shapes.entry(schema.table_name.clone()).or_default();
        let known = |shapes: &[Arc<Shape>], condition: &FilterExpr, links: &[Link]| {
            let same = |shape: &&Arc<Shape>| {
                shape.schema.model_name == schema.model_name
                    && shape.condition == *condition
                    && shape.links == links
            };
            shapes.iter().find(same).cloned()
        };
        let mut condition = FilterExpr::And(vec![policy.clone(), client]);
        if let Some(shape) = known(shapes, &condition, &links) {
            return shape;
        }
        shapes.retain(is_read);
        if shapes.len() >= MAX_SHAPES {
            let decided = relationships(&policy);
            links.retain(|link| {
                let relationship = link.relationship.as_ref();
                relationship.is_none_or(|relationship| decided.contains(&relationship))
            });
            condition = FilterExpr::And(vec![policy, all_rows()]);
            if let Some(shape) = known(shapes, &condition, &links) {
                return shape;
            }
        }
        let shape = Arc::new(Shape::new(id, schema, condition, links));
        shapes.push(Arc::clone(&shape));
        shape
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Reads that are open.
    pub(crate) fn len(&self) -> usize {
        self.reads.len()
    }

    /// How many changes were published, once every read has seen them all.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> Option<u64> {
        self.behind.is_empty().then_some(self.published)
    }

    /// Open a read. It sees every change published from here on.
    pub(crate) fn open(&mut self) -> ReadId {
        let read = ReadId(self.next_id());
        self.arrive(self.published, 1);
        self.reads.insert(
            read,
            Read {
                topics: Vec::new(),
                state: State::Behind(self.published),
            },
        );
        read
    }

    pub(crate) fn close(&mut self, read: ReadId) {
        let Some(closed) = self.reads.remove(&read) else {
            return;
        };
        for topic in closed.topics {
            self.index.remove(&(topic, read));
        }
        if let State::Behind(position) = closed.state {
            self.leave(position);
        }
    }

    /// `read` executes now, on a snapshot that holds every change published
    /// so far.
    pub(crate) fn skip(&mut self, read: ReadId) {
        if let Some(position) = self.position(read) {
            self.advance(read, position, self.published);
        }
    }

    /// The next change `read` has yet to see, whatever it touches. `None`
    /// when there is none: the read may wait.
    pub(crate) fn next(&mut self, read: ReadId) -> Option<Arc<Offer>> {
        let position = self.position(read)?;
        let missing = usize::try_from(self.published - position).unwrap_or(usize::MAX);
        if missing == 0 {
            return None;
        }
        let Some(index) = self.changes.len().checked_sub(missing) else {
            self.advance(read, position, self.published);
            return Some(Arc::default());
        };
        let change = Arc::clone(&self.changes[index]);
        self.advance(read, position, position + 1);
        Some(change)
    }

    /// `read` has seen every change (see [`next`](Self::next)) and waits for
    /// one that offers a topic of `interest`.
    pub(crate) fn wait(&mut self, read: ReadId, interest: &Interest, wake: W) {
        let Some(waiting) = self.reads.get_mut(&read) else {
            return;
        };
        if waiting.topics != interest.topics {
            for topic in std::mem::replace(&mut waiting.topics, interest.topics.clone()) {
                self.index.remove(&(topic, read));
            }
            self.index
                .extend(waiting.topics.iter().map(|topic| (*topic, read)));
        }
        let was = std::mem::replace(&mut waiting.state, State::Waiting(wake));
        if let State::Behind(position) = was {
            self.leave(position);
        }
    }

    /// The first change `read` has yet to see, unless it waits.
    fn position(&self, read: ReadId) -> Option<u64> {
        match self.reads.get(&read)?.state {
            State::Behind(position) => Some(position),
            State::Waiting(_) => None,
        }
    }

    fn advance(&mut self, read: ReadId, from: u64, to: u64) {
        if let Some(read) = self.reads.get_mut(&read) {
            read.state = State::Behind(to);
            self.arrive(to, 1);
            self.leave(from);
        }
    }

    fn arrive(&mut self, position: u64, reads: usize) {
        *self.behind.entry(position).or_default() += reads;
    }

    /// One read leaves `position`. Changes that no other has yet to see go.
    fn leave(&mut self, position: u64) {
        if let Some(reads) = self.behind.get_mut(&position) {
            *reads -= 1;
            if *reads == 0 {
                self.behind.remove(&position);
            }
        }
        let first = self.behind.keys().next().unwrap_or(&self.published);
        let missing = usize::try_from(self.published - first).unwrap_or(usize::MAX);
        while self.changes.len() > missing {
            self.changes.pop_front();
        }
    }

    /// Publish `change`; returns the wake handle of every waiting read it may
    /// alter. An empty change may alter them all.
    pub(crate) fn publish(&mut self, change: ReadModelChange) -> Vec<W> {
        let topics = self.offers(&change);
        let reads = if change.is_empty() {
            self.reads.keys().copied().collect()
        } else {
            self.interested(&topics)
        };
        let position = self.published;
        let mut woken = Vec::new();
        for read in reads {
            let Some(read) = self.reads.get_mut(&read) else {
                continue;
            };
            if matches!(read.state, State::Waiting(_)) {
                let State::Waiting(wake) =
                    std::mem::replace(&mut read.state, State::Behind(position))
                else {
                    unreachable!("matched above");
                };
                woken.push(wake);
            }
        }
        if !woken.is_empty() {
            self.arrive(position, woken.len());
        }
        self.published += 1;
        if !self.behind.is_empty() {
            if self.changes.len() == MAX_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back(Arc::new(Offer { change, topics }));
        }
        woken
    }

    fn interested(&self, topics: &BTreeSet<Topic>) -> Vec<ReadId> {
        topics
            .iter()
            .flat_map(|topic| {
                self.index
                    .range((*topic, ReadId(0))..=(*topic, ReadId(u64::MAX)))
                    .map(|(_, read)| *read)
            })
            .collect()
    }

    fn offers(&mut self, change: &ReadModelChange) -> BTreeSet<Topic> {
        let mut topics = BTreeSet::from([Subject::AnyChange.into()]);
        for table in &change.tables {
            topics.insert(Subject::Table(table).into());
            let Some(shapes) = self.shapes.get_mut(table) else {
                continue;
            };
            shapes.retain(is_read);
            for shape in shapes {
                match shape.offers(change) {
                    Some(offered) => topics.extend(offered),
                    None => {
                        topics.insert(Subject::Everyone(shape.id).into());
                    }
                }
            }
        }
        topics
    }
}

/// Whether a read still scans `shape`, beside the engine that knows it.
fn is_read(shape: &Arc<Shape>) -> bool {
    Arc::strong_count(shape) > 1
}

#[cfg(test)]
mod tests;
