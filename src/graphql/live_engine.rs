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
//!
//! # What is sure
//!
//! A reader must not learn from when a read executes that a row was written
//! which they may not see. So the read tells the changes to rows that they
//! certainly see ([`RowRead::shows`]) from all others, by its last result. A row
//! is sure that the result shows, and so is one that is not shown but leads to
//! such a row: a membership by which the reader sees it, a row of a join table.
//! A new row is sure if its own columns and sure rows say that the reader sees
//! it. Nothing is, once the read waits with a change that wrote a sure row, and
//! may have taken it from the reader ([`Interest::wait_with`]).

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
    /// Those that wake it for its own rows, of rows that are
    /// [sure](self#what-is-sure) or may come to be.
    sure: Vec<Topic>,
    /// The others that wake it for its own rows.
    own: Vec<Topic>,
    /// Those that wake many reads at once: every read of a table or of a
    /// lookup.
    wholesale: Vec<Topic>,
    /// Whether nothing is sure until the read has executed.
    stale: bool,
}

impl Interest {
    pub(crate) fn any_change() -> Self {
        Self {
            wholesale: vec![Subject::AnyChange.into()],
            ..Self::default()
        }
    }

    pub(crate) fn tables(tables: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let tables = tables
            .into_iter()
            .map(|table| Subject::Table(table.as_ref()).into());
        Self {
            wholesale: sorted(tables.collect()),
            ..Self::default()
        }
    }

    /// The read does not execute for `offer` at once. Until it does, nothing is
    /// sure if that wrote a sure row, and so may have taken it from the reader.
    ///
    /// A change that does not say which rows it wrote leaves them sure. It may
    /// have written none that the reader sees, and would tell them of itself if
    /// it made their own next change wait.
    pub(crate) fn wait_with(&mut self, offer: &Offer) {
        let is_sure = |topic| self.sure.binary_search(topic).is_ok();
        self.stale |= offer.wrote.iter().any(is_sure);
    }

    pub(crate) fn is_stale(&self) -> bool {
        self.stale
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
    /// Those of the rows it wrote.
    wrote: BTreeSet<Topic>,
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

    /// What ties its rows to those of other scans by which the reader sees them.
    /// What the client asks of a shown row does not decide that. Of one that is
    /// `unseen`, it has the row policy in it.
    fn rests_on(&self, unseen: bool) -> impl Iterator<Item = &Link> {
        let policy = relationships(&self.condition.policy);
        let decides = move |filter| unseen || policy.contains(&filter);
        let related = self.related.iter().filter(move |(of, _)| decides(of));
        self.within.iter().chain(related.map(|(_, link)| link))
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
                    self.holds(held, change, Truth::True) != Truth::False
                        || row.is_some_and(|row| self.may_admit(held, row))
                })
            })
    }

    /// Whether what is [sure](self#what-is-sure) says that the scan has `row`.
    fn admits(&self, held: &HeldRows, row: &RowValues) -> bool {
        let tied = |link: &Link| self.tied(held, link, row, Truth::Unknown);
        self.within
            .as_ref()
            .is_none_or(|link| tied(link) == Truth::True)
            && self.meets(&self.condition.policy, row, &tied) == Some(true)
            && self.meets(&self.condition.client, row, &tied) != Some(false)
    }

    /// Whether a change to `row` wakes many reads at once.
    fn wakes_a_crowd(&self, interest: &Interest, row: &RowValues) -> bool {
        let mut offered = self.found_by.iter().filter_map(|by| by.lookup.offer(row));
        offered.any(|topic| interest.is_wholesale(&topic))
    }

    /// Whether the last result was made from the row that `change` wrote.
    /// `other`: what to say if the row is not sure.
    fn holds(&self, held: &HeldRows, change: &RowChange, other: Truth) -> Truth {
        let row = written_row(&self.schema, change);
        row.map_or(Truth::Unknown, |row| held.rows.has(&row, other))
    }

    fn may_admit(&self, held: &HeldRows, row: &RowValues) -> bool {
        let tied = |link: &Link| self.tied(held, link, row, Truth::True);
        self.within.as_ref().map(tied) != Some(Truth::False)
            && self.meets(&self.condition.policy, row, &tied) != Some(false)
            && self.meets(&self.condition.client, row, &tied) != Some(false)
    }

    /// Whether `row` is tied to one that the last result was made from. `other`:
    /// what to say if that one is not sure.
    fn tied(&self, held: &HeldRows, link: &Link, row: &RowValues, other: Truth) -> Truth {
        match values(&self.schema, &link.columns, row) {
            None => Truth::Unknown,
            Some(key) => held.has(link.source, key, other),
        }
    }

    /// Whether `row` meets `filter`, where `tied` decides the relationships.
    /// `None`: only the database can tell.
    fn meets(
        &self,
        filter: &FilterExpr,
        row: &RowValues,
        tied: &impl Fn(&Link) -> Truth,
    ) -> Option<bool> {
        let claims = |claim: &ClaimRef, column_type: &ColumnType| {
            Some(match self.claim(claim, column_type)? {
                BindValue::Text(value) => LitValue::String(value),
                BindValue::I64(value) => LitValue::I64(value),
                BindValue::F64(value) => LitValue::F64(value),
                BindValue::Bool(value) => LitValue::Bool(value),
                _ => return None,
            })
        };
        let related =
            |relationship: &FilterExpr| self.related(relationship).map_or(Truth::Unknown, tied);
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

    /// The topics `change` offers the reads that are found by this lookup, and
    /// those of them that are [`Offer::wrote`].
    fn offers(
        &self,
        change: &ReadModelChange,
        topics: &mut BTreeSet<Topic>,
        wrote: &mut BTreeSet<Topic>,
    ) {
        let Some(rows) = change.rows.get(&self.schema.table_name) else {
            topics.insert(self.everyone());
            return;
        };
        for change in rows {
            let row = written_row(&self.schema, change);
            wrote.extend(row);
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

/// Whether a written row can meet `filter` for certain. What is left to the
/// database never is.
fn is_decidable(filter: &FilterExpr) -> bool {
    match filter {
        FilterExpr::And(all) => all.iter().all(is_decidable),
        FilterExpr::Or(any) => any.iter().any(is_decidable),
        FilterExpr::Not(filter) => is_decidable(filter),
        FilterExpr::Cmp { op, .. } => !matches!(
            op,
            CmpOp::Like | CmpOp::Ilike | CmpOp::Contains | CmpOp::ContainedIn | CmpOp::HasKey
        ),
        _ => true,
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
    /// The scans whose rows are not shown but decide what is: join tables, and
    /// where a relationship condition looks.
    pub(crate) unseen: BTreeSet<usize>,
    /// What ties a row of these to one that is shown, or that leads to one: the
    /// values of a place in `sources` are those that the other row has here.
    /// Whatever leads on comes later.
    pub(crate) leads: Vec<(usize, Source)>,
    /// The scans of which no row is ever [sure](self#what-is-sure): a row can
    /// stop to meet the condition, or to be tied to what it is below, and no row
    /// that the read holds says so.
    pub(crate) unsure: BTreeSet<usize>,
}

/// What a read knows of the rows its last result was made from. What it does
/// not know widens what wakes it, table by table.
#[derive(Debug)]
pub(crate) struct HeldRows {
    /// The [`Subject::Row`] of each.
    rows: Known,
    /// For each of [`RowRead::sources`], the [`Subject::Key`]s it holds. `None`
    /// when they are not all known.
    keys: Vec<Option<Known>>,
    /// The tables any change to which may alter the read.
    pub(crate) tables: BTreeSet<String>,
}

impl HeldRows {
    /// Whether a row with this `key` is tied to one that `source` holds.
    fn has(&self, source: usize, key: Option<Vec<BindValue>>, other: Truth) -> Truth {
        // A NULL ties nothing.
        let Some(key) = key else {
            return Truth::False;
        };
        let keys = self.keys[source].as_ref();
        keys.map_or(Truth::Unknown, |keys| {
            keys.has(&Subject::Key(&key).into(), other)
        })
    }
}

/// Topics of held rows, sorted: those of rows that are
/// [sure](self#what-is-sure), and the others.
#[derive(Debug)]
struct Known {
    sure: Vec<Topic>,
    other: Vec<Topic>,
}

impl Known {
    /// Of each topic, whether it is that of a sure row.
    fn new(topics: impl Iterator<Item = (Topic, bool)> + Clone) -> Self {
        let of = |wanted: bool| {
            let topics = topics.clone().filter(move |(_, sure)| *sure == wanted);
            topics.map(|(topic, _)| topic).collect::<BTreeSet<_>>()
        };
        let (sure, mut other) = (of(true), of(false));
        other.retain(|topic| !sure.contains(topic));
        Self {
            sure: sorted(sure),
            other: sorted(other),
        }
    }

    /// Whether `topic` is that of a held row. `other`: what to say if that is
    /// not sure.
    fn has(&self, topic: &Topic, other: Truth) -> Truth {
        if self.sure.binary_search(topic).is_ok() {
            Truth::True
        } else if self.other.binary_search(topic).is_ok() {
            other
        } else {
            Truth::False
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
        let mut tables = self.tables.clone();
        let mut unsure = self.unsure.clone();
        for untold in &result.untold {
            tables.extend(scan(*untold).map(|scan| scan.table().to_string()));
            unsure.insert(*untold);
        }
        let mut rows = Vec::with_capacity(result.rows.len());
        for row in &result.rows {
            let topic = scan(row.scan).and_then(|scan| {
                let mut key = row.values.iter();
                let topic = row_topic(&scan.schema, |_, column_type| {
                    scanned(column_type, key.next()?)
                });
                if topic.is_none() {
                    tables.insert(scan.table().to_string());
                    unsure.insert(scan.id);
                }
                topic
            });
            rows.push(topic);
        }
        let of_scan = |scan: usize| {
            let rows = result.rows.iter().enumerate();
            rows.filter(move |(_, row)| row.scan == scan)
        };
        // With the place of each key's row.
        let keys = self.sources.iter().map(|source| {
            let keys = of_scan(source.scan).map(|(at, row)| Some((at, source.key(&row.values)?)));
            let told = !result.untold.contains(&source.scan);
            told.then(|| keys.collect::<Option<Vec<_>>>()).flatten()
        });
        let keys: Vec<_> = keys.collect();

        // What is not sure of a scan is not of those whose rows are tied to it.
        let is_unsure = |unsure: &BTreeSet<usize>, link: &Link| {
            let source = self.sources[link.source].scan;
            keys[link.source].is_none() || unsure.contains(&source) || scan(source).is_none()
        };
        while let Some(scan) = self.scans.iter().find(|scan| {
            let mut links = scan.rests_on(self.unseen.contains(&scan.id));
            !unsure.contains(&scan.id) && links.any(|link| is_unsure(&unsure, link))
        }) {
            unsure.insert(scan.id);
        }
        let is_shown = |scan| !unsure.contains(&scan) && !self.unseen.contains(&scan);
        let mut sure: Vec<_> = result.rows.iter().map(|row| is_shown(row.scan)).collect();
        for (source, leads_to) in self.leads.iter().rev() {
            let to = of_scan(leads_to.scan).filter(|(at, _)| sure[*at]);
            let to: BTreeSet<_> = to
                .filter_map(|(_, row)| leads_to.key(&row.values)?)
                .collect();
            for (at, key) in keys[*source].iter().flatten() {
                sure[*at] |= key.is_some_and(|key| to.contains(&key));
            }
        }

        let rows = rows.iter().zip(&sure);
        let known = |keys: &Vec<(usize, Option<Topic>)>| {
            let keys = keys.iter();
            Known::new(keys.filter_map(|(at, key)| Some(((*key)?, sure[*at]))))
        };
        HeldRows {
            rows: Known::new(rows.filter_map(|(row, sure)| Some(((*row)?, *sure)))),
            keys: keys.iter().map(|keys| keys.as_ref().map(known)).collect(),
            tables,
        }
    }

    /// Whether a row of `scan` that the last result does not hold can be sure.
    fn may_admit(&self, scan: &Scan) -> bool {
        !self.unseen.contains(&scan.id) && !self.unsure.contains(&scan.id)
    }

    pub(crate) fn interest(&self, held: &HeldRows) -> Interest {
        let whole = |table: &str| Topic::from(Subject::Table(table));
        let mut wholesale: BTreeSet<_> = held.tables.iter().map(|table| whole(table)).collect();
        let mut sure: BTreeSet<_> = held.rows.sure.iter().copied().collect();
        let mut own: BTreeSet<_> = held.rows.other.iter().copied().collect();
        let in_doubt = |scan: &&Scan| !held.tables.contains(scan.table());
        for scan in self.scans.iter().filter(in_doubt) {
            let admits = self.may_admit(scan) && is_decidable(&scan.condition.policy);
            for found in &scan.found_by {
                let admitted = |key| found.lookup.admitted(&found.values, key);
                let asked = sure.len() + own.len();
                let of_sure = if admits { &mut sure } else { &mut own };
                wholesale.insert(found.lookup.everyone());
                match found.source.map(|source| &held.keys[source]) {
                    None if found.shared => {
                        wholesale.insert(admitted(None));
                    }
                    None => {
                        of_sure.insert(admitted(None));
                    }
                    Some(Some(keys))
                        if asked + keys.sure.len() + keys.other.len() <= MAX_TOPICS =>
                    {
                        of_sure.extend(keys.sure.iter().map(|key| admitted(Some(*key))));
                        own.extend(keys.other.iter().map(|key| admitted(Some(*key))));
                    }
                    Some(_) => {
                        wholesale.insert(whole(scan.table()));
                    }
                }
            }
        }
        Interest {
            sure: sorted(sure),
            own: sorted(own),
            wholesale: sorted(wholesale),
            stale: false,
        }
    }

    /// Whether `change` can alter the read whose last result holds `held`.
    pub(crate) fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        change.is_empty()
            || !held.tables.is_disjoint(&change.tables)
            || self.scans.iter().any(|scan| scan.touched_by(held, change))
    }

    /// Whether `change` alters the read by a row that is
    /// [sure](self#what-is-sure) and wakes no crowd. Of any other row the reader
    /// must not learn that it was written, or it concerns too many to execute at
    /// once.
    pub(crate) fn shows(
        &self,
        held: &HeldRows,
        interest: &Interest,
        change: &ReadModelChange,
    ) -> bool {
        let mut shows = false;
        for (table, rows) in &change.rows {
            let scans = || self.scans.iter().filter(|scan| scan.table() == table);
            let whole = interest.is_wholesale(&Subject::Table(table).into());
            for change in rows {
                let row = change.row.as_ref();
                let was =
                    scans().any(|scan| scan.holds(held, change, Truth::Unknown) == Truth::True);
                let admits = |scan: &Scan, row| self.may_admit(scan) && scan.admits(held, row);
                let is = row.is_some_and(|row| scans().any(|scan| admits(scan, row)));
                let waits = |row| scans().any(|scan| scan.wakes_a_crowd(interest, row));
                let waits = whole || row.is_some_and(waits);
                // Several commits can be one change. This one may have taken the
                // row from the reader, and the others be to what it led to.
                if was && !is && waits {
                    return false;
                }
                shows |= (was || is) && !waits;
            }
        }
        shows && !interest.stale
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
    /// Who asks for a topic for its own rows, of which some are sure, and who
    /// with many others.
    sure: Index,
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
    /// Wakes it for a change to a sure row while it is behind.
    sooner: Option<W>,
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
            sure: Index::default(),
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
        (self.behind.is_empty() && self.crowd.is_empty()).then_some(self.published)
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
                sooner: None,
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
        self.sure.replace(read, &closed.interest.sure, &[]);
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
        let (offer, after) = self.change(self.position(read)?)?;
        self.move_to(read, after);
        Some(offer)
    }

    /// As [`next`](Self::next), from `looked` on, for a read that is about to
    /// execute or does. It stays behind, because what comes of that is held
    /// against all that is published after it begins.
    ///
    /// Changes that are no longer kept it passes over: one to a sure row would
    /// have [woken](Self::listen) it.
    pub(crate) fn ahead(&self, read: ReadId, looked: &mut u64) -> Option<Arc<Offer>> {
        let kept = self.published - self.changes.len() as u64;
        let (offer, after) = self.change(self.position(read)?.max(*looked).max(kept))?;
        *looked = after;
        Some(offer)
    }

    /// The change at `position`, and the position after it. `None`: it is yet to
    /// come.
    fn change(&self, position: u64) -> Option<(Arc<Offer>, u64)> {
        let missing = usize::try_from(self.published - position).unwrap_or(usize::MAX);
        if missing == 0 {
            return None;
        }
        Some(match self.changes.len().checked_sub(missing) {
            Some(index) => (Arc::clone(&self.changes[index]), position + 1),
            None => (Arc::default(), self.published),
        })
    }

    /// `read` has seen every change (see [`next`](Self::next)) and need not
    /// execute: it waits for a change that offers a topic of `interest`.
    /// Returns the wake handles of the reads whose turn it is now.
    pub(crate) fn wait(&mut self, read: ReadId, interest: &Interest, wake: W) -> Vec<W> {
        self.ask(read, interest);
        let Some(waiting) = self.reads.get_mut(&read) else {
            return Vec::new();
        };
        let was = std::mem::replace(&mut waiting.state, State::Waiting(wake));
        let turn = match waiting.turn {
            Turn::Now => std::mem::take(&mut waiting.turn),
            // One whose turn has yet to come woke for a later change only.
            _ => Turn::Over,
        };
        if let State::Behind(position) = was {
            self.leave(position);
        }
        self.over(read, turn)
    }

    /// `read`, which is about to execute or does, has looked
    /// [ahead](Self::ahead) at every change: `wake` it for the next that offers
    /// a topic of `interest` for a sure row. No other change, however many come,
    /// has it do anything before it has executed.
    pub(crate) fn listen(&mut self, read: ReadId, interest: &Interest, wake: W) {
        self.ask(read, interest);
        if let Some(read) = self.reads.get_mut(&read) {
            read.sooner = Some(wake);
        }
    }

    /// Index `read` under the topics of `interest`.
    fn ask(&mut self, read: ReadId, interest: &Interest) {
        let Some(asks) = self.reads.get_mut(&read) else {
            return;
        };
        let last = &mut asks.interest;
        for (index, last, now) in [
            (&mut self.sure, &mut last.sure, &interest.sure),
            (&mut self.own, &mut last.own, &interest.own),
            (
                &mut self.wholesale,
                &mut last.wholesale,
                &interest.wholesale,
            ),
        ] {
            if last != now {
                index.replace(read, last, now);
                last.clone_from(now);
            }
        }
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
        let offer = self.offer(change);
        let position = self.published;
        let mut woken = Vec::new();
        let sure = self.sure.reads(&offer.topics);
        for read in &sure {
            let read = self.reads.get_mut(read);
            woken.extend(read.and_then(|read| read.sooner.take()));
        }
        for read in sure.into_iter().chain(self.own.reads(&offer.topics)) {
            if self.reads.get(&read).is_some_and(Read::waits) {
                woken.extend(self.move_to(read, position));
            }
        }
        let crowd = match offer.change.is_empty() {
            true => self.reads.keys().copied().collect(),
            false => self.wholesale.reads(&offer.topics),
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
            self.changes.push_back(Arc::new(offer));
        }
        woken
    }

    fn offer(&mut self, change: ReadModelChange) -> Offer {
        let mut topics = BTreeSet::from([Subject::AnyChange.into()]);
        let mut wrote = BTreeSet::new();
        for table in &change.tables {
            topics.insert(Subject::Table(table).into());
            let Some(lookups) = self.lookups.get_mut(table) else {
                continue;
            };
            lookups.retain(is_read);
            for lookup in lookups {
                lookup.offers(&change, &mut topics, &mut wrote);
            }
        }
        Offer {
            change,
            topics,
            wrote,
        }
    }
}

/// Whether a read still needs `lookup`, beside the engine that knows it.
fn is_read(lookup: &Arc<Lookup>) -> bool {
    Arc::strong_count(lookup) > 1
}

#[cfg(test)]
mod tests;
