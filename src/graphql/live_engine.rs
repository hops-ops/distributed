//! Which live reads a committed change can alter, decided from the change
//! itself: no I/O, no clock, no database.
//!
//! A live read is a set of *scans* ([`Scan`]): its root page, each nested
//! relationship, the join table between them, the rows it counts, and each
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
//! This is decided in two steps. The engine finds the reads to wake, under one
//! lock, for every commit; so it asks only what the app's author wrote (row
//! policies and relationships) and what one column of the row equals, and never
//! evaluates a client's `where`.
//! A read that is woken then decides for itself, on its own time and with all
//! of its condition ([`RowRead::touched_by`]). Being woken once too often is
//! harmless; not being woken is a defect.
//!
//! The first step is a [`Lookup`] of some columns' values: a row policy
//! `owner = claim` is one of `owner`. Reads and changes meet on [`Topic`]s. A
//! waiting read is indexed under the topics it asks for; a change offers the
//! topics below, and only the reads found under them wake:
//!
//! | topic | a change offers it | a read asks for it |
//! |---|---|---|
//! | `AnyChange` | always | when it cannot say what it reads |
//! | `Table` | for each table it names | for each table it does not know its rows of |
//! | `Row` | for each row it writes | for each row its last result holds |
//! | `Admitted` | for the values its new row has in a lookup | for its own claims and arguments, with each row it holds at the link |
//! | `Everyone` | when no value singles out the reads it may alter | for each lookup its scans are found by |
//!
//! What a read asks for on its own account singles it out, and it wakes at
//! once. The rest it asks for with many others ([`Interest`]): such a change
//! wakes a crowd, as does one that names no table, after which anything may
//! have changed. A crowd takes turns, whoever has waited longest first.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use serde_json::Value as JsonValue;

use super::compile::{parse_claim, BindValue, Scanned};
use super::filter::{ClaimRef, CmpOp, FilterExpr, LitValue, Operand, Truth};
use crate::read_model::{ReadModelChange, RowChange};
use crate::table::{ColumnType, RowValue, RowValues, TableSchema};

/// Changes kept for reads that are not waiting. One that falls further behind
/// is told that anything may have changed.
const MAX_CHANGES: usize = 1_024;

/// Reads of a crowd that are awake at a time. The others wake as these are
/// done: enough of them to keep every execution busy, few enough that a
/// refresh does not wait behind their tasks.
const AWAKE: usize = 4_096;

/// Ways one condition is split into at most.
const MAX_WAYS: usize = 64;

/// Rows a waiting read asks for by name at most, held ones and ones that would
/// be linked to them. For a scan that needs more it asks for the whole table.
const MAX_TOPICS: usize = 8_192;

/// What a [`Topic`] stands for.
#[derive(Hash)]
enum Subject<'a> {
    AnyChange,
    Table(&'a str),
    Row(&'a str, &'a [BindValue]),
    /// The values of linked columns, whichever scan they are from.
    Key(&'a [BindValue]),
    /// Lookup, the values of its columns, and the [`Key`](Self::Key) of its
    /// link.
    Admitted(u64, &'a [BindValue], Option<Topic>),
    /// Lookup.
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

/// The topics a waiting read asks for, sorted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Interest {
    /// Those that wake it for its own rows.
    own: Vec<Topic>,
    /// Those that wake many reads at once: every read of a table or of a
    /// lookup.
    wholesale: Vec<Topic>,
}

impl Interest {
    fn new(wholesale: BTreeSet<Topic>, own: BTreeSet<Topic>) -> Self {
        Self {
            own: sorted(own),
            wholesale: sorted(wholesale),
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

    /// Whether a change that offers `topic` wakes many reads at once.
    fn is_wholesale(&self, topic: &Topic) -> bool {
        self.wholesale.binary_search(topic).is_ok()
    }
}

fn sorted(topics: BTreeSet<Topic>) -> Vec<Topic> {
    topics.into_iter().collect()
}

/// A published change and the topics it offers.
#[derive(Debug, Default)]
pub(crate) struct Offer {
    pub(crate) change: ReadModelChange,
    topics: BTreeSet<Topic>,
}

impl Offer {
    /// Whether the change wakes a read for its own rows, and not every read
    /// of its tables or its lookups with it.
    pub(crate) fn singles_out(&self, interest: &Interest) -> bool {
        let wholesale = &interest.wholesale;
        !self.change.is_empty() && !wholesale.iter().any(|topic| self.topics.contains(topic))
    }
}

/// Which rows of a table are read: those that meet a row policy and what the
/// client asks of them. An app has few policies, a client any number of
/// filters, so nobody else's commits or reads may depend on the second.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Condition {
    pub(crate) policy: FilterExpr,
    pub(crate) client: FilterExpr,
}

/// Every row.
impl Default for Condition {
    fn default() -> Self {
        Self {
            policy: all_rows(),
            client: all_rows(),
        }
    }
}

impl From<Condition> for FilterExpr {
    fn from(condition: Condition) -> Self {
        Self::And(vec![condition.policy, condition.client])
    }
}

/// Ties a row to one that another scan of the read holds: its `columns` equal
/// what the source selects of that row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    pub(crate) columns: Vec<String>,
    /// Its place in [`RowRead::sources`].
    pub(crate) source: usize,
}

/// Columns of the rows one scan holds, for links to compare to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub(crate) scan: usize,
    /// Places in [`ScannedRow::values`](super::compile::ScannedRow::values),
    /// and their types.
    pub(crate) values: Vec<(usize, ColumnType)>,
}

/// One table as one read scans it.
#[derive(Clone, Debug)]
pub(crate) struct Scan {
    /// What the statement calls the scan
    /// ([`ScannedRow::scan`](super::compile::ScannedRow::scan)). Its rows'
    /// first values are their primary key.
    pub(crate) id: usize,
    pub(crate) schema: Arc<TableSchema>,
    pub(crate) condition: Condition,
    /// The claims the condition reads, as the session spells them.
    pub(crate) claims: Vec<(String, String)>,
    /// Every row of the scan is tied to a row by this.
    pub(crate) within: Option<Link>,
    /// Relationships of the condition. Each is true for exactly the rows its
    /// link ties to a held one.
    pub(crate) related: Vec<(FilterExpr, Link)>,
    /// How the engine finds the scan, from [`LiveEngine::watch`].
    pub(crate) found_by: Vec<FoundBy>,
}

/// One [`Lookup`] that leads to a scan, and what to look up.
#[derive(Clone, Debug)]
pub(crate) struct FoundBy {
    lookup: Arc<Lookup>,
    values: Vec<BindValue>,
    /// The [`Link::source`] whose rows a row must be tied to.
    source: Option<usize>,
    /// Whether every read that brings the same arguments is found together.
    shared: bool,
}

/// One way for a row to meet a condition. What is left out of it only widens
/// it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Way {
    /// Columns that equal a claim, with the session's value.
    claimed: Vec<(String, BindValue)>,
    /// A column that equals a value of the client's own. One is enough: a
    /// table then has no more lookups than columns, whatever clients combine.
    asked: Option<(String, BindValue)>,
    /// A link that must be met.
    link: Option<Link>,
    /// What else must hold, as far as the policy says it.
    rest: Vec<FilterExpr>,
}

impl Way {
    /// Whether nothing in it tells one read from another.
    fn is_open(&self) -> bool {
        self.claimed.is_empty() && self.asked.is_none() && self.link.is_none()
    }
}

/// Every pairing of two conjuncts' ways.
fn conjoin(left: Vec<Way>, right: Vec<Way>) -> Vec<Way> {
    if left.len() * right.len() > MAX_WAYS {
        return left;
    }
    left.iter()
        .flat_map(|left| {
            right.iter().map(|right| Way {
                claimed: [left.claimed.as_slice(), &right.claimed].concat(),
                asked: left.asked.clone().or_else(|| right.asked.clone()),
                link: left.link.clone().or_else(|| right.link.clone()),
                rest: [left.rest.as_slice(), &right.rest].concat(),
            })
        })
        .collect()
}

impl Scan {
    fn table(&self) -> &str {
        &self.schema.table_name
    }

    fn claim(&self, claim: &ClaimRef, column_type: &ColumnType) -> Option<BindValue> {
        let (_, value) = self.claims.iter().find(|(name, _)| *name == claim.header)?;
        parse_claim(value, column_type).ok()
    }

    /// How a row can come to be in the scan, for the engine to look up.
    ///
    /// A list of the client's multiplies what the read asks for, so it is
    /// looked up only where no held rows do so already.
    pub(crate) fn ways(&self) -> Vec<Way> {
        let within = Way {
            link: self.within.clone(),
            ..Way::default()
        };
        let ways = conjoin(vec![within], self.split(&self.condition.policy, false));
        let asked = self.split(&self.condition.client, true);
        if asked.len() > 1 && ways.iter().any(|way| way.link.is_some()) {
            return ways;
        }
        conjoin(ways, asked)
    }

    /// Split a filter into ways to meet it, so that each `column = value` and
    /// each link in it can be looked up.
    fn split(&self, filter: &FilterExpr, of_client: bool) -> Vec<Way> {
        let ways = match filter {
            FilterExpr::Or(any) => any
                .iter()
                .flat_map(|filter| self.split(filter, of_client))
                .collect(),
            FilterExpr::And(all) => all
                .iter()
                .map(|filter| self.split(filter, of_client))
                .fold(vec![Way::default()], conjoin),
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
                    self.split(&equal, of_client)
                })
                .collect(),
            FilterExpr::Cmp {
                column,
                op: CmpOp::Eq,
                rhs,
            } => self.equal(column, rhs, of_client).into_iter().collect(),
            FilterExpr::Rel { .. } => self
                .related(filter)
                .map(|link| Way {
                    link: Some(link.clone()),
                    ..Way::default()
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        if ways.iter().all(Way::is_open) || ways.len() > MAX_WAYS {
            return vec![Way {
                // What the client asks, only the read itself decides.
                rest: (!of_client).then(|| filter.clone()).into_iter().collect(),
                ..Way::default()
            }];
        }
        ways
    }

    /// `column = value` as a lookup. A literal of the policy is none: it is
    /// the same for every read.
    fn equal(&self, column: &str, value: &Operand, of_client: bool) -> Option<Way> {
        let column_type = column_type(&self.schema, column)?;
        let mut way = Way::default();
        match value {
            Operand::Claim(claim) if has_one_spelling(column_type) => {
                let value = self.claim(claim, column_type)?;
                way.claimed.push((column.to_string(), value));
            }
            Operand::Lit(literal) if of_client => {
                let value = match (column_type, literal) {
                    (ColumnType::Text, LitValue::String(text)) => BindValue::Text(text.clone()),
                    (ColumnType::Boolean, LitValue::Bool(value)) => BindValue::Bool(*value),
                    (ColumnType::Integer | ColumnType::UnsignedInteger, LitValue::I64(value)) => {
                        BindValue::I64(*value)
                    }
                    _ => return None,
                };
                way.asked = Some((column.to_string(), value));
            }
            _ => return None,
        }
        Some(way)
    }

    /// The link that decides a relationship of the condition.
    fn related(&self, relationship: &FilterExpr) -> Option<&Link> {
        let known = |(related, _): &&(FilterExpr, Link)| related == relationship;
        self.related.iter().find(known).map(|(_, link)| link)
    }

    fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        change.tables.contains(self.table())
            && change.rows.get(self.table()).is_none_or(|rows| {
                rows.iter().any(|change| {
                    let row = change.row.as_ref();
                    self.holds(held, change) != Some(false)
                        || row.is_some_and(|row| self.may_admit(held, row))
                })
            })
    }

    /// Whether the reader certainly sees the row that `change` wrote, or saw
    /// it, and the row wakes no crowd.
    fn shows(&self, held: &HeldRows, interest: &Interest, change: &RowChange) -> bool {
        let row = change.row.as_ref();
        let admits = |row| {
            self.may_admit(held, row) && self.meets(held, &self.condition.policy, row) == Some(true)
        };
        let wakes_a_crowd = |row| {
            let mut offered = self.found_by.iter().filter_map(|by| by.lookup.offer(row));
            offered.any(|topic| interest.is_wholesale(&topic))
        };
        (self.holds(held, change) == Some(true) || row.is_some_and(admits))
            && !row.is_some_and(wakes_a_crowd)
    }

    /// Whether the last result was made from the row that `change` wrote.
    /// `None`: it cannot be told which row that is.
    fn holds(&self, held: &HeldRows, change: &RowChange) -> Option<bool> {
        let row = written_row(&self.schema, change)?;
        Some(held.rows.binary_search(&row).is_ok())
    }

    fn may_admit(&self, held: &HeldRows, row: &RowValues) -> bool {
        let within = self.within.as_ref();
        within.map(|link| self.tied(held, link, row)) != Some(Truth::False)
            && self.meets(held, &self.condition.policy, row) != Some(false)
            && self.meets(held, &self.condition.client, row) != Some(false)
    }

    fn tied(&self, held: &HeldRows, link: &Link, row: &RowValues) -> Truth {
        match values(&self.schema, &link.columns, row) {
            None => Truth::Unknown,
            Some(key) => held.has(link.source, key),
        }
    }

    /// Whether `row` meets `filter`. `None`: only the database can tell.
    fn meets(&self, held: &HeldRows, filter: &FilterExpr, row: &RowValues) -> Option<bool> {
        let claims = |claim: &ClaimRef, column_type: &ColumnType| {
            Some(match self.claim(claim, column_type)? {
                BindValue::Text(value) => LitValue::String(value),
                BindValue::I64(value) => LitValue::I64(value),
                BindValue::F64(value) => LitValue::F64(value),
                BindValue::Bool(value) => LitValue::Bool(value),
                _ => return None,
            })
        };
        let related = |relationship: &FilterExpr| {
            let link = self.related(relationship);
            link.map_or(Truth::Unknown, |link| self.tied(held, link, row))
        };
        filter.met_by(&self.schema, row, &claims, &related)
    }
}

/// Finds the scans of a table that a written row may enter by the values of
/// its columns. Reads that compare the same columns share one, whoever reads
/// and whatever they compare them to. So the number a written row is held
/// against is up to the author of the schema and its policies, and not to how
/// many reads there are or what clients ask for.
#[derive(Debug)]
pub(crate) struct Lookup {
    id: u64,
    schema: Arc<TableSchema>,
    /// Columns that equal a value of the read's.
    columns: Vec<String>,
    /// Columns that equal those of one row the read holds.
    link: Vec<String>,
    /// What a row must meet as well, whoever reads.
    rest: Vec<FilterExpr>,
}

impl Lookup {
    /// What a change offers for a row with these values, and what a read asks
    /// for with its own and the `key` of a row it holds.
    fn admitted(&self, values: &[BindValue], key: Option<Topic>) -> Topic {
        Subject::Admitted(self.id, values, key).into()
    }

    fn everyone(&self) -> Topic {
        Subject::Everyone(self.id).into()
    }

    fn is_open(&self) -> bool {
        self.columns.is_empty() && self.link.is_empty()
    }

    /// The topics `change` offers the reads that are found by this lookup.
    fn offers(&self, change: &ReadModelChange, topics: &mut BTreeSet<Topic>) {
        let Some(rows) = change.rows.get(&self.schema.table_name) else {
            topics.insert(self.everyone());
            return;
        };
        for change in rows {
            let row = written_row(&self.schema, change);
            topics.insert(row.unwrap_or_else(|| self.everyone()));
            topics.extend(change.row.as_ref().and_then(|row| self.offer(row)));
        }
    }

    /// The topic of a row's new version, or `None` when it enters no scan.
    fn offer(&self, row: &RowValues) -> Option<Topic> {
        let fails = |filter: &FilterExpr| {
            filter.met_by(&self.schema, row, &|_, _| None, &|_| Truth::Unknown) == Some(false)
        };
        if self.rest.iter().any(fails) {
            return None;
        }
        let values = |columns| values(&self.schema, columns, row);
        match (values(&self.columns), values(&self.link)) {
            (Some(own), Some(key)) if !self.is_open() => {
                let (own, key) = (own?, key?);
                let key = (!key.is_empty()).then(|| Subject::Key(&key).into());
                Some(self.admitted(&own, key))
            }
            _ => Some(self.everyone()),
        }
    }
}

/// A written row's values in `columns`. `None` when one of them cannot be
/// told; `Some(None)` when one is NULL, which equals nothing.
fn values(
    schema: &TableSchema,
    columns: &[String],
    row: &RowValues,
) -> Option<Option<Vec<BindValue>>> {
    let value = |column: &String| stored(column_type(schema, column)?, row.get(column)?);
    let values = columns.iter().map(value).collect::<Option<Vec<_>>>()?;
    Some((!values.contains(&BindValue::Null)).then_some(values))
}

/// The identity of a row of `schema`, or `None` when a key column has no one
/// spelling.
fn row_topic(
    schema: &TableSchema,
    mut value: impl FnMut(&str, &ColumnType) -> Option<BindValue>,
) -> Option<Topic> {
    let key = schema.primary_key.columns.iter();
    let key = key
        .map(|name| value(name, column_type(schema, name)?))
        .collect::<Option<Vec<_>>>()?;
    Some(Subject::Row(&schema.table_name, &key).into())
}

fn written_row(schema: &TableSchema, change: &RowChange) -> Option<Topic> {
    row_topic(schema, |column, column_type| {
        stored(column_type, change.key.get(column)?)
    })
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

/// One subscriber's live read, as the scans its statement consists of.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowRead {
    pub(crate) scans: Vec<Scan>,
    /// Where the links of the scans find the rows they compare to.
    pub(crate) sources: Vec<Source>,
    /// The tables it also reads in a way that no scan describes: any change
    /// to them may alter it.
    pub(crate) tables: BTreeSet<String>,
    /// The tables it looks in to tell what its reader may see: join tables, and
    /// where a relationship condition looks. Their rows are not shown.
    pub(crate) unseen: BTreeSet<String>,
}

/// What a read knows of the rows its last result was made from. What it does
/// not know widens what wakes it, table by table.
#[derive(Debug)]
pub(crate) struct HeldRows {
    /// The [`Subject::Row`] of each, sorted.
    rows: Vec<Topic>,
    /// For each of [`RowRead::sources`], the [`Subject::Key`]s it holds,
    /// sorted. `None` when they are not all known.
    keys: Vec<Option<Vec<Topic>>>,
    /// The tables any change to which may alter the read.
    pub(crate) tables: BTreeSet<String>,
}

impl HeldRows {
    /// Whether a row with this `key` is tied to one that `source` holds.
    fn has(&self, source: usize, key: Option<Vec<BindValue>>) -> Truth {
        // A NULL ties nothing.
        let Some(key) = key else {
            return Truth::False;
        };
        match &self.keys[source] {
            None => Truth::Unknown,
            Some(keys) => {
                let found = keys.binary_search(&Subject::Key(&key).into()).is_ok();
                if found {
                    Truth::True
                } else {
                    Truth::False
                }
            }
        }
    }
}

impl Source {
    /// The [`Subject::Key`] of a scanned row. `None` when it cannot be told;
    /// `Some(None)` when the row ties nothing.
    fn key(&self, row: &[JsonValue]) -> Option<Option<Topic>> {
        let value = |(place, column_type): &(usize, _)| scanned(column_type, row.get(*place)?);
        let key = self.values.iter().map(value).collect::<Option<Vec<_>>>()?;
        Some((!key.contains(&BindValue::Null)).then(|| Subject::Key(&key).into()))
    }
}

impl RowRead {
    /// The rows one execution's result was made from.
    pub(crate) fn hold(&self, result: &Scanned) -> HeldRows {
        let scan = |id: usize| self.scans.iter().find(|scan| scan.id == id);
        let mut rows = BTreeSet::new();
        let mut keys = vec![Some(BTreeSet::new()); self.sources.len()];
        let mut tables = self.tables.clone();
        for row in &result.rows {
            if let Some(scan) = scan(row.scan) {
                let mut key = row.values.iter();
                let row = row_topic(&scan.schema, |_, column_type| {
                    scanned(column_type, key.next()?)
                });
                if row.is_none() {
                    tables.insert(scan.table().to_string());
                }
                rows.extend(row);
            }
            for (source, keys) in self.sources.iter().zip(&mut keys) {
                if source.scan == row.scan {
                    match source.key(&row.values) {
                        Some(key) => keys.iter_mut().for_each(|keys| keys.extend(key)),
                        None => *keys = None,
                    }
                }
            }
        }
        for untold in &result.untold {
            tables.extend(scan(*untold).map(|scan| scan.table().to_string()));
            for (source, keys) in self.sources.iter().zip(&mut keys) {
                if source.scan == *untold {
                    *keys = None;
                }
            }
        }
        HeldRows {
            rows: sorted(rows),
            keys: keys.into_iter().map(|keys| keys.map(sorted)).collect(),
            tables,
        }
    }

    pub(crate) fn interest(&self, held: &HeldRows) -> Interest {
        let whole = |table: &str| Topic::from(Subject::Table(table));
        let mut wholesale: BTreeSet<_> = held.tables.iter().map(|table| whole(table)).collect();
        let mut own: BTreeSet<_> = held.rows.iter().copied().collect();
        let in_doubt = |scan: &&Scan| !held.tables.contains(scan.table());
        for scan in self.scans.iter().filter(in_doubt) {
            for found in &scan.found_by {
                let admitted = |key| found.lookup.admitted(&found.values, key);
                wholesale.insert(found.lookup.everyone());
                match found.source.map(|source| &held.keys[source]) {
                    None if found.shared => {
                        wholesale.insert(admitted(None));
                    }
                    None => {
                        own.insert(admitted(None));
                    }
                    Some(Some(keys)) if own.len() + keys.len() <= MAX_TOPICS => {
                        own.extend(keys.iter().map(|key| admitted(Some(*key))));
                    }
                    Some(_) => {
                        wholesale.insert(whole(scan.table()));
                    }
                }
            }
        }
        Interest::new(wholesale, own)
    }

    /// Whether `change` can alter the read whose last result holds `held`.
    pub(crate) fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        change.is_empty()
            || !held.tables.is_disjoint(&change.tables)
            || self.scans.iter().any(|scan| scan.touched_by(held, change))
    }

    /// Whether `change` alters the read by a row that its reader certainly sees,
    /// or saw, and that wakes no crowd. Of any other row they must not learn
    /// that it was written, or it concerns too many to execute at once.
    pub(crate) fn shows(
        &self,
        held: &HeldRows,
        interest: &Interest,
        change: &ReadModelChange,
    ) -> bool {
        self.scans.iter().any(|scan| {
            let table = scan.table();
            let rows = change.rows.get(table);
            !self.unseen.contains(table)
                && !interest.is_wholesale(&Subject::Table(table).into())
                && rows.is_some_and(|rows| rows.iter().any(|row| scan.shows(held, interest, row)))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ReadId(u64);

/// The live reads of one engine and the changes they have yet to see. `W`
/// wakes a waiting read.
#[derive(Debug)]
pub(crate) struct LiveEngine<W> {
    /// The lookups that lead to a read, by table.
    lookups: HashMap<String, Vec<Arc<Lookup>>>,
    reads: HashMap<ReadId, Read<W>>,
    /// Who asks for a topic for its own rows, and who with many others.
    own: Index,
    wholesale: Index,
    /// The newest changes, from the first one that some read has yet to see.
    changes: VecDeque<Arc<Offer>>,
    /// How many changes were ever published: the position after the newest.
    published: u64,
    /// How many reads are not waiting, by the position they are at.
    behind: BTreeMap<u64, usize>,
    /// Reads whose turn has yet to come, by the position of the change that
    /// woke their crowd: whoever has waited longest is first.
    crowd: BTreeSet<(u64, ReadId)>,
    /// How many reads have their turn.
    awake: usize,
    next_id: u64,
}

/// The reads that ask for a topic.
#[derive(Debug, Default)]
struct Index(BTreeSet<(Topic, ReadId)>);

impl Index {
    /// `read` asks for the topics of `now` and no longer for those of `last`,
    /// both sorted. Most results differ from the last in a row or two.
    fn replace(&mut self, read: ReadId, last: &[Topic], now: &[Topic]) {
        for topic in last {
            if now.binary_search(topic).is_err() {
                self.0.remove(&(*topic, read));
            }
        }
        for topic in now {
            if last.binary_search(topic).is_err() {
                self.0.insert((*topic, read));
            }
        }
    }

    fn reads(&self, topics: &BTreeSet<Topic>) -> Vec<ReadId> {
        topics
            .iter()
            .flat_map(|topic| {
                self.0
                    .range((*topic, ReadId(0))..=(*topic, ReadId(u64::MAX)))
                    .map(|(_, read)| *read)
            })
            .collect()
    }
}

#[derive(Debug)]
struct Read<W> {
    /// What the indexes hold for this read. It stays indexed while it is
    /// behind, so a read whose interest did not change waits again for free.
    interest: Interest,
    state: State<W>,
    turn: Turn,
}

/// Where a read stands in the crowd that a change woke.
#[derive(Debug, Default)]
enum Turn {
    #[default]
    Over,
    /// It has yet to learn of the change at this position. It wakes for a
    /// change that singles it out all the same.
    Comes(u64),
    /// It learned of it, and has yet to execute or to wait again.
    Now,
}

#[derive(Debug)]
enum State<W> {
    /// Has seen every change; the next one that offers one of its topics
    /// wakes it.
    Waiting(W),
    /// Has yet to see the changes from this position on.
    Behind(u64),
}

impl<W> Read<W> {
    fn waits(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }
}

impl<W> Default for LiveEngine<W> {
    fn default() -> Self {
        Self {
            lookups: HashMap::new(),
            reads: HashMap::new(),
            own: Index::default(),
            wholesale: Index::default(),
            changes: VecDeque::new(),
            published: 0,
            behind: BTreeMap::new(),
            crowd: BTreeSet::new(),
            awake: 0,
            next_id: 0,
        }
    }
}

impl<W> LiveEngine<W> {
    /// Look rows up for the scans of `read` until it is dropped, each by its
    /// [`Scan::ways`].
    pub(crate) fn watch(&mut self, read: &mut RowRead, ways: Vec<Vec<Way>>) {
        for (scan, ways) in read.scans.iter_mut().zip(ways) {
            let ways = ways.into_iter();
            scan.found_by = ways.map(|way| self.find_by(&scan.schema, way)).collect();
        }
    }

    fn find_by(&mut self, schema: &Arc<TableSchema>, way: Way) -> FoundBy {
        let shared = way.claimed.is_empty() && way.link.is_none();
        let equal = way.claimed.into_iter().chain(way.asked);
        let (columns, values): (Vec<_>, Vec<_>) = equal.unzip();
        let source = way.link.as_ref().map(|link| link.source);
        let link = way.link.map_or_else(Vec::new, |link| link.columns);
        let id = self.next_id();
        let lookups = self.lookups.entry(schema.table_name.clone()).or_default();
        let known = lookups.iter().find(|known| {
            known.schema.model_name == schema.model_name
                && known.columns == columns
                && known.link == link
                && known.rest == way.rest
        });
        let lookup = known.cloned().unwrap_or_else(|| {
            let lookup = Arc::new(Lookup {
                id,
                schema: Arc::clone(schema),
                columns,
                link,
                rest: way.rest,
            });
            lookups.push(Arc::clone(&lookup));
            lookup
        });
        FoundBy {
            lookup,
            values,
            source,
            shared,
        }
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
        let all_wait = self.behind.is_empty() && self.crowd.is_empty() && self.awake == 0;
        all_wait.then_some(self.published)
    }

    /// How many lookups a row written to `table` is held against.
    #[cfg(test)]
    pub(crate) fn lookups(&self, table: &str) -> usize {
        self.lookups.get(table).map_or(0, Vec::len)
    }

    /// Open a read. It sees every change published from here on.
    pub(crate) fn open(&mut self) -> ReadId {
        let read = ReadId(self.next_id());
        self.arrive(self.published);
        self.reads.insert(
            read,
            Read {
                interest: Interest::default(),
                state: State::Behind(self.published),
                turn: Turn::Over,
            },
        );
        read
    }

    /// Returns the wake handles of the reads whose turn it is now.
    pub(crate) fn close(&mut self, read: ReadId) -> Vec<W> {
        let Some(closed) = self.reads.remove(&read) else {
            return Vec::new();
        };
        self.own.replace(read, &closed.interest.own, &[]);
        self.wholesale
            .replace(read, &closed.interest.wholesale, &[]);
        if let State::Behind(position) = closed.state {
            self.leave(position);
        }
        self.over(read, closed.turn)
    }

    /// `read` executes now, on a snapshot that holds every change published
    /// so far. It no longer waits: a change published from here on may alter
    /// the result to come and nothing it asked for. Returns the wake handles
    /// of the reads whose turn it is now.
    pub(crate) fn skip(&mut self, read: ReadId) -> Vec<W> {
        self.move_to(read, self.published);
        let Some(executes) = self.reads.get_mut(&read) else {
            return Vec::new();
        };
        let turn = std::mem::take(&mut executes.turn);
        self.over(read, turn)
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
            self.move_to(read, self.published);
            return Some(Arc::default());
        };
        let change = Arc::clone(&self.changes[index]);
        self.move_to(read, position + 1);
        Some(change)
    }

    /// `read` has seen every change (see [`next`](Self::next)) and need not
    /// execute: it waits for a change that offers a topic of `interest`.
    /// Returns the wake handles of the reads whose turn it is now.
    pub(crate) fn wait(&mut self, read: ReadId, interest: &Interest, wake: W) -> Vec<W> {
        self.stand_by(read, interest, wake);
        let turn = match self.reads.get_mut(&read) {
            Some(waiting) if matches!(waiting.turn, Turn::Now) => std::mem::take(&mut waiting.turn),
            // One whose turn has yet to come woke for a later change only.
            _ => Turn::Over,
        };
        self.over(read, turn)
    }

    /// As [`wait`](Self::wait), but `read` is about to execute, so it has its
    /// turn: nobody else wakes, nor does it for a change that wakes a crowd.
    pub(crate) fn stand_by(&mut self, read: ReadId, interest: &Interest, wake: W) -> Vec<W> {
        let Some(waiting) = self.reads.get_mut(&read) else {
            return Vec::new();
        };
        if let Turn::Over = waiting.turn {
            waiting.turn = Turn::Now;
            self.awake += 1;
        }
        let last = &mut waiting.interest;
        if last.own != interest.own {
            self.own.replace(read, &last.own, &interest.own);
            last.own = interest.own.clone();
        }
        if last.wholesale != interest.wholesale {
            self.wholesale
                .replace(read, &last.wholesale, &interest.wholesale);
            last.wholesale = interest.wholesale.clone();
        }
        let was = std::mem::replace(&mut waiting.state, State::Waiting(wake));
        if let State::Behind(position) = was {
            self.leave(position);
        }
        Vec::new()
    }

    /// The first change `read` has yet to see, unless it waits.
    fn position(&self, read: ReadId) -> Option<u64> {
        match self.reads.get(&read)?.state {
            State::Behind(position) => Some(position),
            State::Waiting(_) => None,
        }
    }

    /// `read` has yet to see the changes from `position` on. Returns its wake
    /// handle if it waited.
    fn move_to(&mut self, read: ReadId, position: u64) -> Option<W> {
        let read = self.reads.get_mut(&read)?;
        let was = std::mem::replace(&mut read.state, State::Behind(position));
        self.arrive(position);
        match was {
            State::Waiting(wake) => Some(wake),
            State::Behind(position) => {
                self.leave(position);
                None
            }
        }
    }

    fn arrive(&mut self, position: u64) {
        *self.behind.entry(position).or_default() += 1;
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

    /// The `turn` of `read` is over: the next of the crowd take its place.
    fn over(&mut self, read: ReadId, turn: Turn) -> Vec<W> {
        match turn {
            Turn::Over => return Vec::new(),
            Turn::Comes(position) => {
                self.crowd.remove(&(position, read));
            }
            Turn::Now => self.awake -= 1,
        }
        self.wake_crowd()
    }

    fn wake_crowd(&mut self) -> Vec<W> {
        let mut woken = Vec::new();
        while self.awake < AWAKE {
            let Some((position, read)) = self.crowd.pop_first() else {
                break;
            };
            self.awake += 1;
            // Back to that change, if it woke for a later one meanwhile.
            woken.extend(self.move_to(read, position));
            if let Some(read) = self.reads.get_mut(&read) {
                read.turn = Turn::Now;
            }
        }
        woken
    }

    /// Publish `change`; returns the wake handles of the waiting reads it may
    /// alter and whose turn it is.
    pub(crate) fn publish(&mut self, change: ReadModelChange) -> Vec<W> {
        let topics = self.offers(&change);
        let position = self.published;
        let mut woken = Vec::new();
        for read in self.own.reads(&topics) {
            if self.reads.get(&read).is_some_and(Read::waits) {
                woken.extend(self.move_to(read, position));
            }
        }
        let crowd = match change.is_empty() {
            true => self.reads.keys().copied().collect(),
            false => self.wholesale.reads(&topics),
        };
        for id in crowd {
            // One that does not wait sees the change when it is done, and one
            // whose turn has yet to come sees it then.
            if let Some(read) = self.reads.get_mut(&id).filter(|read| read.waits()) {
                if let Turn::Over = read.turn {
                    read.turn = Turn::Comes(position);
                    self.crowd.insert((position, id));
                }
            }
        }
        woken.extend(self.wake_crowd());
        self.published += 1;
        if !self.behind.is_empty() {
            if self.changes.len() == MAX_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back(Arc::new(Offer { change, topics }));
        }
        woken
    }

    fn offers(&mut self, change: &ReadModelChange) -> BTreeSet<Topic> {
        let mut topics = BTreeSet::from([Subject::AnyChange.into()]);
        for table in &change.tables {
            topics.insert(Subject::Table(table).into());
            let Some(lookups) = self.lookups.get_mut(table) else {
                continue;
            };
            lookups.retain(is_read);
            for lookup in lookups {
                lookup.offers(change, &mut topics);
            }
        }
        topics
    }
}

/// Whether a read still needs `lookup`, beside the engine that knows it.
fn is_read(lookup: &Arc<Lookup>) -> bool {
    Arc::strong_count(lookup) > 1
}

#[cfg(test)]
mod tests;
