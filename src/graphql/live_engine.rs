//! Which live reads a committed change can alter, decided from the change
//! itself and from what the database says to it. No I/O and no clock: whoever
//! runs the engine asks the database.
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
//! # What the database is asked
//!
//! A row may not have the values of a lookup: its policy asks for a related row
//! ([`Way::joined`]), or compares in a way that only the database does. Then the
//! [`Question`] of the lookup is asked of the row ([`LiveEngine::to_ask`]), and
//! what it finds is published as an [`Offer`] of its own
//! ([`LiveEngine::answer`]): the rows that somebody may see by the commit, for
//! whoever has the values that were found. A row of a related table is asked about
//! in the same way, by its place in the question. So who comes to see a row by one
//! that it is related to needs to hold neither.
//!
//! The commit itself is published before. That wakes whoever holds a row that it
//! wrote, and so whoever stops to see one. An answer wakes those who come to see
//! one. A read that began to execute after the commit was published has seen it,
//! and passes the answer over. When there is none, it says what a change does that
//! does not tell: anybody of the lookup may see the row ([`Ask::unanswered`]).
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
//! A new row is sure if its own columns, sure rows or the database say that the
//! reader sees it. Nothing is, once the read waits with a change that wrote a sure
//! row, and may have taken it from the reader ([`Interest::wait_with`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Weak};

use serde_json::Value as JsonValue;

use super::compile::{parse_claim, BindValue, Question, Scanned};
use super::filter::{ClaimRef, CmpOp, FilterExpr, LitValue, Operand, Truth};
use crate::read_model::{ReadModelChange, RowChange};
use crate::table::{ColumnType, RowKey, RowValue, RowValues, TableSchema};

/// Changes kept for reads that are not waiting. One that falls further behind
/// is told that anything may have changed.
const MAX_CHANGES: usize = 1_024;

/// Reads of a crowd that are awake at a time. The others wake as these are
/// done: enough of them to keep every execution busy, few enough that a
/// refresh does not wait behind their tasks.
const AWAKE: usize = 4_096;

/// Statements that ask the database whom a change concerns at a time. Changes
/// that come meanwhile share the next.
const MAX_ASKING: usize = 4;

/// Rows that the database is asked about at a time for one [`Lookup`].
const MAX_ASKED_ROWS: usize = 1_024;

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
    /// The [`Subject::Row`] of each row that it offers by a lookup, with the
    /// topic: whether whoever asks for that may read the row, for all that the row
    /// policy says.
    admits: BTreeMap<(Topic, Topic), bool>,
    /// Those of the rows it wrote.
    wrote: BTreeSet<Topic>,
    /// It [says](LiveEngine::answer) whom an earlier change concerns. A read that
    /// began to execute at this position or later has seen that one.
    seen_from: Option<u64>,
}

impl Offer {
    /// Whether what it is of can be any change to one of `tables`, or to anything.
    pub(crate) fn names<'t>(&self, tables: impl IntoIterator<Item = &'t String>) -> bool {
        let mut tables = tables.into_iter();
        let change = &self.change;
        change.is_empty() || self.is_of_writes() && tables.any(|of| change.tables.contains(of))
    }

    /// Whether its rows are those that a commit wrote, and not those that some
    /// reads come to see by one.
    fn is_of_writes(&self) -> bool {
        self.seen_from.is_none()
    }

    /// Offer the row `id` to the reads that ask for `topic`. `decided`: that they
    /// may read it.
    fn admit(&mut self, id: Option<Topic>, topic: Topic, decided: bool) {
        self.topics.insert(topic);
        if let Some(id) = id {
            *self.admits.entry((id, topic)).or_insert(decided) &= decided;
        }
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
    /// Others, of which the read holds only the rows that go with those it has.
    /// Each is true for the rows its link ties to a held one, and of any other
    /// row nothing is known.
    pub(crate) near: Vec<(FilterExpr, Link)>,
    /// Its rows only tell why the read has others. One that comes to gives it
    /// none: those it is asked about ([`Way::joined`]).
    pub(crate) only_tells: bool,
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
    /// As [`Way::near`].
    near: bool,
}

/// One way for a row to meet a condition. What is left out of it only widens
/// it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Way {
    /// Columns that equal a claim, with the session's value.
    claimed: Vec<(Column, BindValue)>,
    /// A column that equals a value of the client's own. One is enough: a
    /// table then has no more lookups than columns, whatever clients combine.
    asked: Option<(String, BindValue)>,
    /// A link that must be met.
    link: Option<Link>,
    /// Related rows that must be there.
    pub(crate) joined: Vec<Joined>,
    /// What else must hold of the row in a place, as far as the policy says it.
    pub(crate) rest: Vec<(usize, FilterExpr)>,
    /// Whether the policy asks for more.
    partial: bool,
    /// Its link leads to a [near](Scan::near) row. It is no way for a row of which
    /// those that the read holds do not say that its reader may see it: they would
    /// learn that it was written. Another way leads to that one.
    near: bool,
    /// What tells who is found this way, if the row does not.
    pub(crate) question: Option<Question>,
}

/// A column and the place of its row in a [`Way`]: the scan's own is the first,
/// and the one that the nth of [`Way::joined`] leads to comes n places later.
pub(crate) type Column = (usize, String);

/// Rows that a relationship leads to from those in a place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Joined {
    pub(crate) from: usize,
    pub(crate) field: String,
}

impl Way {
    /// Whether nothing in it tells one read from another, nor what is related.
    fn is_open(&self) -> bool {
        self.claimed.is_empty()
            && self.asked.is_none()
            && self.link.is_none()
            && self.joined.is_empty()
    }

    /// The columns whose values tell who is found this way.
    pub(crate) fn columns(&self) -> Vec<Column> {
        let claimed = self.claimed.iter().map(|(column, _)| column.clone());
        let asked = self.asked.iter().map(|(column, _)| (0, column.clone()));
        claimed.chain(asked).collect()
    }

    /// The columns that tie a row found this way to another.
    pub(crate) fn link(&self) -> &[String] {
        self.link.as_ref().map_or(&[], |link| &link.columns)
    }

    /// This way for the rows that `joined` leads to from the scan's own.
    fn behind(self, joined: Joined) -> Self {
        let behind = |place: usize| place + 1;
        let claimed = self.claimed.into_iter();
        let further = self.joined.into_iter().map(|next| Joined {
            from: behind(next.from),
            ..next
        });
        Self {
            claimed: claimed
                .map(|((place, column), value)| ((behind(place), column), value))
                .collect(),
            joined: std::iter::once(joined).chain(further).collect(),
            rest: self
                .rest
                .into_iter()
                .map(|(place, filter)| (behind(place), filter))
                .collect(),
            ..self
        }
    }

    /// Both ways at once. One link is enough.
    fn and(&self, other: &Self) -> Self {
        // The rows that the other joins come after ours.
        let after = |place: &usize| match place {
            0 => 0,
            place => place + self.joined.len(),
        };
        let claimed = other.claimed.iter();
        let claimed =
            claimed.map(|((place, column), value)| ((after(place), column.clone()), value.clone()));
        let joined = other.joined.iter().map(|joined| Joined {
            from: after(&joined.from),
            field: joined.field.clone(),
        });
        let rest = other.rest.iter();
        let rest = rest.map(|(place, filter)| (after(place), filter.clone()));
        Self {
            claimed: self.claimed.iter().cloned().chain(claimed).collect(),
            asked: self.asked.clone().or_else(|| other.asked.clone()),
            link: self.link.clone().or_else(|| other.link.clone()),
            joined: self.joined.iter().cloned().chain(joined).collect(),
            rest: self.rest.iter().cloned().chain(rest).collect(),
            partial: self.partial || other.partial,
            near: false,
            question: None,
        }
    }
}

/// Every pairing of two conjuncts' ways.
fn conjoin(mut left: Vec<Way>, right: Vec<Way>) -> Vec<Way> {
    if left.len() * right.len() > MAX_WAYS {
        for way in &mut left {
            way.partial = true;
        }
        return left;
    }
    let pairs = left.iter();
    let pairs = pairs.flat_map(|left| right.iter().map(|right| left.and(right)));
    pairs.collect()
}

/// Whether a policy comes to no more ways than are told apart.
pub(crate) fn is_split(policy: &FilterExpr) -> bool {
    fn ways(filter: &FilterExpr) -> usize {
        match filter {
            FilterExpr::Or(any) => any.iter().map(ways).fold(0, usize::saturating_add),
            FilterExpr::And(all) => all.iter().map(ways).fold(1, usize::saturating_mul),
            FilterExpr::In { values, .. } => values.len(),
            FilterExpr::Rel { predicate, .. } => ways(predicate),
            _ => 1,
        }
        .max(1)
    }
    ways(policy) <= MAX_WAYS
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
    /// looked up only where no held rows do so already. `model` knows the table of
    /// each model that the policy leads to.
    pub(crate) fn ways(&self, model: &Models) -> Vec<Way> {
        if self.only_tells {
            let never = FilterExpr::Or(Vec::new());
            return vec![Way {
                rest: vec![(0, never)],
                ..Way::default()
            }];
        }
        let within = Way {
            link: self.within.clone(),
            ..Way::default()
        };
        let split = |filter, of_client| self.split(&self.schema, filter, of_client, model);
        let ways = conjoin(vec![within], split(&self.condition.policy, false));
        let asked = split(&self.condition.client, true);
        let many = ways.len() * asked.len() > MAX_WAYS;
        let mut ways = match many || asked.len() > 1 && ways.iter().any(|way| way.link.is_some()) {
            true => ways,
            false => conjoin(ways, asked),
        };
        // Each column that a client compares would be one more question.
        for way in ways.iter_mut().filter(|way| !way.joined.is_empty()) {
            way.asked = None;
        }
        // Who has a row by a related one need not wait to be told that they see
        // another by it.
        let policy = relationships(&self.condition.policy);
        let near = self.near.iter().filter(|(of, _)| policy.contains(&of));
        ways.extend(near.map(|(_, link)| Way {
            link: Some(link.clone()),
            partial: true,
            near: true,
            ..Way::default()
        }));
        ways
    }

    /// Split a filter on rows of `schema` into ways to meet it, so that each
    /// `column = value` and each link in it can be looked up.
    fn split(
        &self,
        schema: &TableSchema,
        filter: &FilterExpr,
        of_client: bool,
        model: &Models,
    ) -> Vec<Way> {
        let split = |filter| self.split(schema, filter, of_client, model);
        // Else the tables of the related rows are watched.
        let is_joined = !of_client && is_split(&self.condition.policy);
        let ways = match filter {
            FilterExpr::Or(any) => any.iter().flat_map(split).collect(),
            FilterExpr::And(all) => all.iter().map(split).fold(vec![Way::default()], conjoin),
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
                    self.split(schema, &equal, of_client, model)
                })
                .collect(),
            FilterExpr::Cmp {
                column,
                op: CmpOp::Eq,
                rhs,
            } => self
                .equal(schema, column, rhs, of_client)
                .into_iter()
                .collect(),
            FilterExpr::Rel { field, predicate } => {
                if let Some(link) = self.related(filter) {
                    vec![Way {
                        link: Some(link.clone()),
                        // Another link may take its place.
                        partial: true,
                        ..Way::default()
                    }]
                } else if let (true, Some(target)) = (is_joined, target(schema, field, model)) {
                    let ways = self.split(&target, predicate, of_client, model).into_iter();
                    let joined = || Joined {
                        from: 0,
                        field: field.clone(),
                    };
                    ways.map(|way| way.behind(joined())).collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        if ways.iter().all(Way::is_open) || ways.len() > MAX_WAYS {
            return vec![Way {
                // What the client asks, only the read itself decides.
                rest: (!of_client)
                    .then(|| (0, filter.clone()))
                    .into_iter()
                    .collect(),
                ..Way::default()
            }];
        }
        ways
    }

    /// `column = value` as a lookup. A literal of the policy is none: it is
    /// the same for every read.
    fn equal(
        &self,
        schema: &TableSchema,
        column: &str,
        value: &Operand,
        of_client: bool,
    ) -> Option<Way> {
        let column_type = column_type(schema, column)?;
        let mut way = Way::default();
        match value {
            Operand::Claim(claim) if has_one_spelling(column_type) => {
                let value = self.claim(claim, column_type)?;
                way.claimed.push(((0, column.to_string()), value));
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
        let related = self.related.iter().chain(&self.near);
        let related = related.filter(move |(of, _)| decides(of));
        self.within.iter().chain(related.map(|(_, link)| link))
    }

    /// The link that decides a relationship of the condition.
    fn related(&self, relationship: &FilterExpr) -> Option<&Link> {
        linked(&self.related, relationship)
    }

    /// Whether `offer` has rows for the read by one of its lookups, without saying
    /// which.
    fn asks_for(&self, held: &HeldRows, offer: &Offer) -> bool {
        self.found_by.iter().any(|by| {
            let admitted = |key| by.lookup.admitted(&by.values, key);
            let topics = match by.source.and_then(|source| held.keys[source].as_ref()) {
                Some(keys) => {
                    let keys = keys.sure.iter().chain(&keys.other);
                    keys.map(|key| admitted(Some(*key))).collect()
                }
                None => vec![admitted(None)],
            };
            let mut topics = topics.into_iter().chain([by.lookup.everyone()]);
            topics.any(|topic| offer.topics.contains(&topic))
        })
    }

    /// Whether `offer` has the `row` of `change` for the read by one of its
    /// lookups. If so, whether it is decided by one that the reader may read it.
    fn offered(
        &self,
        held: &HeldRows,
        offer: &Offer,
        change: &RowChange,
        row: &RowValues,
    ) -> Option<bool> {
        let id = written_row(&self.schema, change)?;
        let leads = |by: &&FoundBy| !by.near || self.admits(held, row, false);
        let found_by = self.found_by.iter().filter(leads).flat_map(|by| {
            let key = match by.source {
                None => Some(None),
                Some(_) => values(&self.schema, &by.lookup.link, row)
                    .flatten()
                    .map(|key| Some(Subject::Key(&key).into())),
            };
            let admitted = key.map(|key| by.lookup.admitted(&by.values, key));
            [admitted, Some(by.lookup.everyone())]
        });
        let offered = found_by.flatten();
        let offered = offered.filter_map(|topic| offer.admits.get(&(id, topic)).copied());
        offered.reduce(|one, other| one || other)
    }

    /// Whether what is [sure](self#what-is-sure) says that the scan has `row`,
    /// which meets the policy if that is `known`.
    fn admits(&self, held: &HeldRows, row: &RowValues, known: bool) -> bool {
        let tied = |link: &Link| self.tied(held, link, row, Truth::Unknown);
        self.within
            .as_ref()
            .is_none_or(|link| tied(link) == Truth::True)
            && (known || self.meets(&self.condition.policy, row, &tied) == Some(true))
            && self.meets(&self.condition.client, row, &tied) != Some(false)
    }

    /// Whether `offer` wakes many reads at once by its `row`, or the answer that is
    /// to come does.
    fn wakes_a_crowd(&self, interest: &Interest, offer: &Offer, row: &RowValues) -> bool {
        self.found_by.iter().any(|by| {
            let topic = match by.lookup.offer(row) {
                Offered::Nobody => return false,
                Offered::To(topic) => topic,
                Offered::ToBeAsked => by.lookup.admitted(&by.values, None),
            };
            let offers = offer.is_of_writes() || offer.topics.contains(&topic);
            offers && interest.is_wholesale(&topic)
        })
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
        let related = |relationship: &FilterExpr| {
            let near = || match tied(linked(&self.near, relationship)?) {
                Truth::False => None,
                known => Some(known),
            };
            let whole = self.related(relationship).map(tied);
            whole.or_else(near).unwrap_or(Truth::Unknown)
        };
        filter.met_by(&self.schema, row, &claims, &related)
    }
}

/// The table of each model.
pub(crate) type Models<'m> = dyn Fn(&str) -> Option<Arc<TableSchema>> + 'm;

/// The table that a relationship leads to.
fn target(schema: &TableSchema, field: &str, model: &Models) -> Option<Arc<TableSchema>> {
    let mut relationships = schema.relationships.iter();
    model(
        &relationships
            .find(|of| of.field_name == field)?
            .target_model,
    )
}

/// The link of a relationship.
fn linked<'l>(related: &'l [(FilterExpr, Link)], relationship: &FilterExpr) -> Option<&'l Link> {
    let mut related = related.iter();
    Some(&related.find(|(related, _)| related == relationship)?.1)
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
    columns: Vec<Column>,
    /// Columns that equal those of one row the read holds.
    link: Vec<String>,
    /// Related rows that must be there, whoever reads.
    joined: Vec<Joined>,
    /// What a row must meet as well, whoever reads.
    rest: Vec<(usize, FilterExpr)>,
    /// Whether who is found by it may read the row, for all that the row policy
    /// says.
    decides: bool,
    /// What the database is asked of a row that does not tell.
    question: Option<Question>,
}

/// To whom a written row is of interest by a [`Lookup`].
enum Offered {
    Nobody,
    To(Topic),
    /// The database has to say.
    ToBeAsked,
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

    /// Add to `offer` what its change offers the reads that are found by this
    /// lookup. Returns the rows that the database is to be asked about.
    fn offers(&self, offer: &mut Offer) -> Vec<RowChange> {
        let Some(rows) = offer.change.rows.get(&self.schema.table_name) else {
            offer.topics.insert(self.everyone());
            return Vec::new();
        };
        let mut asks = Vec::new();
        for change in rows.clone() {
            let id = written_row(&self.schema, &change);
            offer.wrote.extend(id);
            offer.topics.insert(id.unwrap_or_else(|| self.everyone()));
            match change.row.as_ref().map(|row| self.offer(row)) {
                None | Some(Offered::Nobody) => {}
                Some(Offered::To(topic)) => offer.admit(id, topic, self.decides),
                Some(Offered::ToBeAsked) => asks.push(change),
            }
        }
        if asks.len() > MAX_ASKED_ROWS {
            for change in asks.drain(..) {
                let topic = change.row.as_ref().and_then(|row| self.topic(row));
                if let Some(topic) = topic {
                    offer.admit(written_row(&self.schema, &change), topic, false);
                }
            }
        }
        asks
    }

    /// Whom a row's new version concerns.
    fn offer(&self, row: &RowValues) -> Offered {
        let own = self.rest.iter().filter(|(place, _)| *place == 0);
        let meets = |filter: &FilterExpr| {
            filter.met_by(&self.schema, row, &|_, _| None, &|_| Truth::Unknown)
        };
        let mut told = self.joined.is_empty() && self.values(row).is_some();
        for (_, filter) in own {
            match meets(filter) {
                Some(false) => return Offered::Nobody,
                Some(true) => {}
                // What a claim decides, the read does.
                None => told &= !is_the_same_for_all(filter),
            }
        }
        if !told && self.question.is_some() {
            return Offered::ToBeAsked;
        }
        self.topic(row).map_or(Offered::Nobody, Offered::To)
    }

    /// The topic of a row that may meet the rest. `None` when it has a NULL
    /// where the reads have a value.
    fn topic(&self, row: &RowValues) -> Option<Topic> {
        match (self.values(row), values(&self.schema, &self.link, row)) {
            (Some(own), Some(key)) if !self.is_open() => {
                let (own, key) = (own?, key?);
                let key = (!key.is_empty()).then(|| Subject::Key(&key).into());
                Some(self.admitted(&own, key))
            }
            _ => Some(self.everyone()),
        }
    }

    /// As [`values`], of its columns. Those of a related row are not told.
    fn values(&self, row: &RowValues) -> Option<Option<Vec<BindValue>>> {
        let own = self.columns.iter();
        let own = own.map(|(place, column)| (*place == 0).then(|| column.clone()));
        values(&self.schema, &own.collect::<Option<Vec<_>>>()?, row)
    }

    /// A row that the database has `found`, and whom it concerns. It is the one that
    /// was `written`, or else a related one. If these are too many, it does not say
    /// which.
    fn found(
        &self,
        found: &[BindValue],
        written: Option<&RowChange>,
    ) -> Option<(Option<RowChange>, Vec<Topic>)> {
        let of_key = found
            .len()
            .checked_sub(self.columns.len() + self.link.len())?;
        let (of_key, others) = found.split_at(of_key);
        let (own, link) = others.split_at(self.columns.len());
        let related = || {
            let key = self.schema.primary_key.columns.iter();
            (!of_key.is_empty()).then(|| RowChange {
                key: RowKey::new(key.zip(of_key.iter().map(spelled))),
                row: Some(RowValues::default()),
            })
        };
        let mut change = written.cloned().or_else(related);
        if let Some(row) = change.as_mut().and_then(|change| change.row.as_mut()) {
            let columns = self.columns.iter().zip(own);
            let columns = columns.filter(|((place, _), _)| *place == 0);
            let columns = columns.map(|((_, column), value)| (column, value));
            for (column, value) in columns.chain(self.link.iter().zip(link)) {
                row.insert(column, spelled(value));
            }
        }
        let mut topics = vec![self.admitted(own, None)];
        if !link.is_empty() {
            // The other is for whoever does not know which rows it holds there.
            topics.push(self.admitted(own, Some(Subject::Key(link).into())));
        }
        Some((change, topics))
    }
}

/// Whether a filter says the same whoever reads.
pub(crate) fn is_the_same_for_all(filter: &FilterExpr) -> bool {
    let mut claims = 0;
    filter.visit_claims(|_| claims += 1);
    claims == 0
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
/// selects integers and booleans as text.
fn scanned(column_type: &ColumnType, value: &JsonValue) -> Option<BindValue> {
    match (column_type, value) {
        (_, JsonValue::Null) => Some(BindValue::Null),
        (ColumnType::Text, JsonValue::String(text)) => Some(BindValue::Text(text.clone())),
        (ColumnType::Integer | ColumnType::UnsignedInteger, JsonValue::String(text)) => {
            text.parse().ok().map(BindValue::I64)
        }
        (ColumnType::Boolean, JsonValue::String(text)) => text.parse().ok().map(BindValue::Bool),
        _ => None,
    }
}

/// What [`stored`] spells so.
fn spelled(value: &BindValue) -> RowValue {
    match value {
        BindValue::Text(text) => RowValue::String(text.clone()),
        BindValue::I64(value) => RowValue::I64(*value),
        BindValue::Bool(value) => RowValue::Bool(*value),
        _ => RowValue::Null,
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
        for scan in &self.scans {
            let whole_table = held.tables.contains(scan.table());
            // Any change to the table wakes it, but not one to a related row.
            let in_doubt = |by: &&FoundBy| !whole_table || !by.lookup.joined.is_empty();
            for found in scan.found_by.iter().filter(in_doubt) {
                let admitted = |key| found.lookup.admitted(&found.values, key);
                let asked = sure.len() + own.len();
                let decided = found.lookup.decides || is_decidable(&scan.condition.policy);
                let of_sure = match self.may_admit(scan) && decided {
                    true => &mut sure,
                    false => &mut own,
                };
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
                    // Another way leads there.
                    Some(_) if found.near => {}
                    Some(_) => {
                        wholesale.insert(whole(scan.table()));
                        wholesale.insert(admitted(None));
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

    /// Whether `offer` can alter the read whose last result holds `held`.
    pub(crate) fn touched_by(&self, held: &HeldRows, offer: &Offer) -> bool {
        let touches = |scan: &Scan, change: &RowChange| {
            let holds = || scan.holds(held, change, Truth::True) != Truth::False;
            let enters = |row| {
                let offered = || self.offered(scan, held, offer, change, row);
                scan.may_admit(held, row) && offered().is_some()
            };
            offer.is_of_writes() && holds() || change.row.as_ref().is_some_and(enters)
        };
        offer.names(&held.tables)
            || self.scans.iter().any(|scan| {
                if !offer.change.tables.contains(scan.table()) {
                    return false;
                }
                match offer.change.rows.get(scan.table()) {
                    Some(rows) => rows.iter().any(|change| touches(scan, change)),
                    None => offer.is_of_writes() || scan.asks_for(held, offer),
                }
            })
    }

    /// [`Scan::offered`], unless an earlier write is why `offer` has the row, and the
    /// reader sees it already. Then they only have one more reason to.
    fn offered(
        &self,
        scan: &Scan,
        held: &HeldRows,
        offer: &Offer,
        change: &RowChange,
        row: &RowValues,
    ) -> Option<bool> {
        let of_table = |other: &&Scan| other.table() == scan.table();
        let has_one_policy = || {
            let mut scans = self.scans.iter().filter(of_table);
            scans.all(|other| other.condition.policy == scan.condition.policy)
        };
        let is_seen = !offer.is_of_writes()
            && scan.holds(held, change, Truth::True) == Truth::True
            && has_one_policy();
        (!is_seen)
            .then(|| scan.offered(held, offer, change, row))
            .flatten()
    }

    /// Whether `offer` alters the read by a row that is
    /// [sure](self#what-is-sure) and wakes no crowd. Of any other row the reader
    /// must not learn that it was written, or it concerns too many to execute at
    /// once.
    pub(crate) fn shows(&self, held: &HeldRows, interest: &Interest, offer: &Offer) -> bool {
        let mut shows = false;
        for (table, rows) in &offer.change.rows {
            let scans = || self.scans.iter().filter(|scan| scan.table() == table);
            let whole = interest.is_wholesale(&Subject::Table(table).into());
            for change in rows {
                let row = change.row.as_ref();
                let holds = |scan: &Scan| scan.holds(held, change, Truth::Unknown);
                let was = offer.is_of_writes() && scans().any(|scan| holds(scan) == Truth::True);
                let admits = |scan: &Scan, row| {
                    let known = self.offered(scan, held, offer, change, row) == Some(true);
                    self.may_admit(scan) && scan.admits(held, row, known)
                };
                let is = row.is_some_and(|row| scans().any(|scan| admits(scan, row)));
                let waits = |row| scans().any(|scan| scan.wakes_a_crowd(interest, offer, row));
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
    /// Those that ask of related rows, by the table of these and its place in the
    /// [`Question`].
    reached: HashMap<String, Vec<(Weak<Lookup>, usize)>>,
    /// What is to be asked next, and how many statements are on their way.
    questions: Vec<Ask>,
    asking: usize,
    /// How many of the published changes are [answers](Self::answer).
    #[cfg(test)]
    answers: u64,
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

/// Written rows of which only the database can tell whom they concern.
#[derive(Debug)]
pub(crate) struct Ask {
    lookup: Arc<Lookup>,
    /// The place of their table in the [`Question`].
    place: usize,
    /// Each with the position from which on an execution has seen it. `None`:
    /// they are too many.
    rows: Option<Vec<(u64, RowChange)>>,
    /// The last of these positions.
    seen_from: u64,
}

impl Ask {
    fn new(lookup: Arc<Lookup>, place: usize, rows: Vec<RowChange>, seen_from: u64) -> Self {
        let rows = rows.into_iter().map(|row| (seen_from, row)).collect();
        Self {
            lookup,
            place,
            rows: Some(rows).filter(|rows: &Vec<_>| rows.len() <= MAX_ASKED_ROWS),
            seen_from,
        }
    }

    fn is_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.lookup, &other.lookup) && self.place == other.place
    }

    /// Ask of the rows of `later` as well.
    fn and(&mut self, later: Self) {
        self.seen_from = later.seen_from;
        let both = self.rows.take().zip(later.rows);
        let both = both.map(|(rows, later)| [rows, later].concat());
        self.rows = both.filter(|rows| rows.len() <= MAX_ASKED_ROWS);
    }

    /// The question, the place of the rows in it and their keys. `None` when it
    /// cannot be asked.
    pub(crate) fn of(&self) -> Option<(&Question, usize, Vec<Vec<BindValue>>)> {
        let question = self.lookup.question.as_ref()?;
        let key = &question.tables.get(self.place)?.key;
        let keys = self.rows.as_ref()?.iter().map(|(_, row)| {
            let key = key.iter();
            let key = key.map(|(column, column_type)| stored(column_type, row.key.get(column)?));
            key.collect::<Option<Vec<_>>>()
        });
        Some((question, self.place, keys.collect::<Option<_>>()?))
    }

    /// Whom the rows concern by what the database has `found`.
    fn answered(&self, found: &JsonValue) -> Option<Vec<Concerns>> {
        let types = &self.lookup.question.as_ref()?.types;
        let found = found.as_array()?.iter().map(|found| {
            let (at, found) = found.as_array()?.split_first()?;
            let at = usize::try_from(at.as_u64()?).ok()?;
            let (seen_from, written) = self.rows.as_ref()?.get(at)?;
            // Without the key of the row, if these are too many.
            let found = types.iter().rev().zip(found.iter().rev()).rev();
            let found = found.map(|(column_type, value)| scanned(column_type, value));
            let found = found.collect::<Option<Vec<_>>>()?;
            let written = Some(written).filter(|_| self.place == 0);
            let (row, topics) = self.lookup.found(&found, written)?;
            Some(Concerns {
                seen_from: *seen_from,
                row,
                topics,
                decided: self.lookup.decides,
            })
        });
        found.collect()
    }

    /// Whom they may concern.
    fn unanswered(&self) -> Vec<Concerns> {
        match self.rows.as_ref().filter(|_| self.place == 0) {
            Some(rows) => {
                let rows = rows.iter().map(|(seen_from, change)| Concerns {
                    seen_from: *seen_from,
                    topics: Vec::from_iter(
                        change.row.as_ref().and_then(|row| self.lookup.topic(row)),
                    ),
                    row: Some(change.clone()),
                    decided: false,
                });
                rows.collect()
            }
            None => vec![Concerns {
                seen_from: self.seen_from,
                row: None,
                topics: vec![self.lookup.everyone()],
                decided: false,
            }],
        }
    }
}

/// A row that reads come to see by a change.
struct Concerns {
    /// The position from which on an execution has seen it.
    seen_from: u64,
    /// `None`: any of its table.
    row: Option<RowChange>,
    /// Whoever asks for one of these.
    topics: Vec<Topic>,
    /// Whether it is decided that they may read it.
    decided: bool,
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
    /// Its last execution has seen every change before this position.
    began: u64,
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
            reached: HashMap::new(),
            questions: Vec::new(),
            asking: 0,
            #[cfg(test)]
            answers: 0,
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
        let near = way.near;
        let (columns, link) = (way.columns(), way.link().to_vec());
        let claimed = way.claimed.into_iter().map(|(_, value)| value);
        let values = claimed.chain(way.asked.map(|(_, value)| value)).collect();
        let source = way.link.map(|link| link.source);
        let mut rest = way.rest.iter();
        let decides = !way.partial
            && way.question.is_some()
            && rest.all(|(_, filter)| is_the_same_for_all(filter));
        let id = self.next_id();
        let lookups = self.lookups.entry(schema.table_name.clone()).or_default();
        let known = lookups.iter().find(|known| {
            known.schema.model_name == schema.model_name
                && known.columns == columns
                && known.link == link
                && known.joined == way.joined
                && known.rest == way.rest
                && known.decides == decides
        });
        let lookup = known.cloned().unwrap_or_else(|| {
            let lookup = Arc::new(Lookup {
                id,
                schema: Arc::clone(schema),
                columns,
                link,
                joined: way.joined,
                decides,
                rest: way.rest,
                question: way.question,
            });
            lookups.push(Arc::clone(&lookup));
            let tables = lookup.question.iter().flat_map(|question| &question.tables);
            for (place, asked) in tables.enumerate().skip(1) {
                let reached = self.reached.entry(asked.table.clone()).or_default();
                reached.retain(|(lookup, _)| lookup.strong_count() > 0);
                reached.push((Arc::downgrade(&lookup), place));
            }
            lookup
        });
        FoundBy {
            lookup,
            values,
            source,
            shared,
            near,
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

    /// How many changes were published, once every read has seen them all and what
    /// the database said to them.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> Option<u64> {
        let settled = self.behind.is_empty() && self.crowd.is_empty() && !self.is_asking();
        settled.then_some(self.published - self.answers)
    }

    /// Whether the database has yet to say whom a change concerns.
    #[cfg(test)]
    pub(crate) fn is_asking(&self) -> bool {
        self.asking() != (0, 0)
    }

    /// Statements on their way, and the questions of the next one.
    #[cfg(test)]
    pub(crate) fn asking(&self) -> (usize, usize) {
        (self.asking, self.questions.len())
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
                began: self.published,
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
        executes.began = self.published;
        let turn = std::mem::take(&mut executes.turn);
        self.over(read, turn)
    }

    /// The next change `read` has yet to see, whatever it touches. `None`
    /// when there is none: the read may wait.
    pub(crate) fn next(&mut self, read: ReadId) -> Option<Arc<Offer>> {
        loop {
            let (offer, after) = self.change(self.position(read)?)?;
            self.move_to(read, after);
            if !self.has_seen(read, &offer) {
                return Some(offer);
            }
        }
    }

    /// Whether the last execution of `read` has seen the change that `offer` says
    /// it concerns.
    fn has_seen(&self, read: ReadId, offer: &Offer) -> bool {
        let began = self.reads.get(&read).map(|read| read.began);
        offer.seen_from.is_some_and(|from| began >= Some(from))
    }

    /// As [`next`](Self::next), from `looked` on, for a read that is about to
    /// execute or does. It stays behind, because what comes of that is held
    /// against all that is published after it begins.
    ///
    /// Changes that are no longer kept it passes over: one to a sure row would
    /// have [woken](Self::listen) it.
    pub(crate) fn ahead(&self, read: ReadId, looked: &mut u64) -> Option<Arc<Offer>> {
        let kept = self.published - self.changes.len() as u64;
        loop {
            let (offer, after) = self.change(self.position(read)?.max(*looked).max(kept))?;
            *looked = after;
            if !self.has_seen(read, &offer) {
                return Some(offer);
            }
        }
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
    /// alter and whose turn it is. Those of whom only the database can tell come
    /// with its [answer](Self::answer).
    pub(crate) fn publish(&mut self, change: ReadModelChange) -> Vec<W> {
        let (offer, asks) = self.offer(change);
        for ask in asks {
            match self.questions.iter_mut().find(|asked| asked.is_as(&ask)) {
                Some(asked) => asked.and(ask),
                None => self.questions.push(ask),
            }
        }
        self.wake(offer)
    }

    /// What to ask the database now, if it is not asked enough already. Whoever
    /// takes it gives the [answer](Self::answer) and then [says so](Self::ask_on).
    pub(crate) fn to_ask(&mut self) -> Option<Vec<Ask>> {
        if self.questions.is_empty() || self.asking == MAX_ASKING {
            return None;
        }
        self.asking += 1;
        Some(std::mem::take(&mut self.questions))
    }

    /// An answer was given: what to ask now.
    pub(crate) fn ask_on(&mut self) -> Option<Vec<Ask>> {
        self.asking -= 1;
        self.to_ask()
    }

    /// Say whom the rows that were `asked` about concern: by one of `answers` for
    /// each question, or if it has none, whoever they may. Each commit is answered
    /// by itself, so that nobody is told of the others. Returns the wake handles
    /// that [`publish`](Self::publish) does.
    pub(crate) fn answer(&mut self, asked: &[Ask], answers: &[JsonValue]) -> Vec<W> {
        let mut offers = BTreeMap::<_, Offer>::new();
        for (at, ask) in asked.iter().enumerate() {
            let answered = answers.get(at).and_then(|found| ask.answered(found));
            for concerns in answered.unwrap_or_else(|| ask.unanswered()) {
                let (row, schema) = (concerns.row, &ask.lookup.schema);
                // A change that names some rows of a table names all of them.
                let offer = offers.entry((concerns.seen_from, row.is_none()));
                let offer = offer.or_insert_with(|| Offer {
                    seen_from: Some(concerns.seen_from),
                    ..Offer::default()
                });
                let id = row.as_ref().and_then(|row| written_row(schema, row));
                for topic in concerns.topics {
                    offer.admit(id, topic, concerns.decided);
                }
                let table = &schema.table_name;
                offer.change.tables.insert(table.clone());
                if let Some(row) = row {
                    let rows = offer.change.rows.entry(table.clone());
                    rows.or_default().push(row);
                }
            }
        }
        let offers = offers.into_values();
        offers.flat_map(|offer| self.wake(offer)).collect()
    }

    /// Wake those who wait for what `offer` has.
    fn wake(&mut self, offer: Offer) -> Vec<W> {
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
        #[cfg(test)]
        {
            self.answers += u64::from(!offer.is_of_writes());
        }
        if !self.behind.is_empty() {
            if self.changes.len() == MAX_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back(Arc::new(offer));
        }
        woken
    }

    /// What `change` offers, and what it takes the database to tell.
    fn offer(&mut self, change: ReadModelChange) -> (Offer, Vec<Ask>) {
        let tables = change.tables.clone();
        // What executes after it is published has seen it.
        let seen_from = self.published + 1;
        let mut asks = Vec::new();
        let mut offer = Offer {
            change,
            topics: BTreeSet::from([Subject::AnyChange.into()]),
            ..Offer::default()
        };
        for table in &tables {
            offer.topics.insert(Subject::Table(table).into());
            if let Some(lookups) = self.lookups.get_mut(table) {
                lookups.retain(|lookup| is_read(Arc::strong_count(lookup)));
                for lookup in lookups {
                    let rows = lookup.offers(&mut offer);
                    if !rows.is_empty() {
                        asks.push(Ask::new(Arc::clone(lookup), 0, rows, seen_from));
                    }
                }
            }
            for (lookup, place) in self.reached.get(table).into_iter().flatten() {
                let lookup = lookup.upgrade();
                // Beside the engine's own, which is this one and another.
                let lookup = lookup.filter(|lookup| is_read(Arc::strong_count(lookup) - 1));
                let Some(lookup) = lookup else { continue };
                // Whoever is found by it has rows of this table, or reads all of
                // it. So any change wakes them that does not say which it wrote.
                let rows = offer.change.rows.get(table).into_iter().flatten();
                // Nobody comes to see anything by a row that goes. Of another, the
                // database knows what it says.
                let rows = rows.filter(|change| change.row.is_some());
                let rows = rows.map(|change| RowChange {
                    key: change.key.clone(),
                    row: None,
                });
                let rows: Vec<_> = rows.collect();
                if !rows.is_empty() {
                    asks.push(Ask::new(lookup, *place, rows, seen_from));
                }
            }
        }
        (offer, asks)
    }
}

/// Whether a read still needs a lookup that is held so many times, by the engine
/// that knows it once.
fn is_read(held: usize) -> bool {
    held > 1
}

#[cfg(test)]
mod tests;
