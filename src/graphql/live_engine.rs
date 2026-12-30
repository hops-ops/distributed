//! Which live reads a committed change can alter, decided from the change
//! itself: no I/O, no clock, no database.
//!
//! A catalog read splits into a [`Shape`] (a table and one row policy, with
//! the policy's claims left open) and the claim values of its subscriber
//! ([`RowRead`]). A changed row can alter such a read in two ways only: the
//! read's last result holds the row, or the row's new version meets the
//! policy for the read's claims. A page starts at its first row and is
//! totally ordered, so any other row was not in it and still is not.
//!
//! Reads and changes meet on [`Topic`]s. A waiting read is indexed under the
//! topics it asks for; a change offers the topics below, and only the reads
//! found under them wake:
//!
//! | topic | a change offers it | a read asks for it |
//! |---|---|---|
//! | `AnyChange` | always | when it cannot say what it reads |
//! | `Table` | for each table it names | for each table it reads, unless it is routed by row |
//! | `Row` | for each row it writes | for each row its last result holds |
//! | `Admitted` | for the claim values its new row admits | for its own claim values |
//! | `Everyone` | when no claim value singles out the reads it may alter | always, if it is routed by row |
//!
//! So a commit costs a few index lookups per row and shape, however many
//! reads wait. What a woken read does with the change is its own decision
//! ([`RowRead::touched_by`]); being offered one too many is harmless.
//!
//! `Row` and `Admitted` single reads out, and these wake at once. The other
//! topics wake a crowd, as does a change that names no table: anything may
//! have changed. A crowd takes turns, whoever has waited longest first.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use serde_json::Value as JsonValue;

use super::compile::{parse_claim, BindValue, ExtractedQueryEvidence};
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

/// Alternatives one policy is split into at most.
const MAX_ALTERNATIVES: usize = 64;

/// What a [`Topic`] stands for.
#[derive(Hash)]
enum Subject<'a> {
    AnyChange,
    Table(&'a str),
    Row(&'a str, &'a [BindValue]),
    /// Shape, alternative, and the claim values that alternative compares.
    Admitted(u64, usize, &'a [BindValue]),
    /// Shape.
    Everyone(u64),
}

/// An index entry: the hash of a [`Subject`], so that a waiting read costs a
/// few words. Two subjects with one hash only wake a read for nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    /// If the read is routed by row: the topic of the changes that wake every
    /// read of its shape.
    everyone: Option<Topic>,
}

impl Interest {
    pub(crate) fn any_change() -> Self {
        Self {
            topics: vec![Subject::AnyChange.into()],
            everyone: None,
        }
    }

    pub(crate) fn tables(tables: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        Self {
            topics: tables
                .into_iter()
                .map(|table| Subject::Table(table.as_ref()).into())
                .collect(),
            everyone: None,
        }
    }
}

/// A published change and the topics under which it wakes a crowd.
#[derive(Debug, Default)]
pub(crate) struct Offer {
    pub(crate) change: ReadModelChange,
    crowds: BTreeSet<Topic>,
}

impl Offer {
    /// Whether the change wakes a read for its own rows, and not every read
    /// of its tables or its shape with it.
    pub(crate) fn singles_out(&self, interest: &Interest) -> bool {
        let everyone = interest.everyone.as_ref();
        !self.change.is_empty() && everyone.is_some_and(|topic| !self.crowds.contains(topic))
    }
}

/// One table as one row policy admits it: what every subscriber under that
/// policy shares.
#[derive(Debug)]
pub(crate) struct Shape {
    id: u64,
    schema: TableSchema,
    policy: FilterExpr,
    /// The claims the policy reads, in the order [`RowRead`] holds them.
    claims: Vec<String>,
    /// The policy as a disjunction: a row it admits meets one of these.
    alternatives: Vec<Alternative>,
}

#[derive(Clone, Debug, Default)]
struct Alternative {
    /// `column = claim` pairs, which the index looks up.
    equal: Vec<Equality>,
    /// Everything else that must hold.
    rest: Vec<FilterExpr>,
}

#[derive(Clone, Debug)]
struct Equality {
    column: String,
    column_type: ColumnType,
    claim: ClaimRef,
}

type Claims<'a> = &'a dyn Fn(&ClaimRef, &ColumnType) -> Option<LitValue>;

impl Shape {
    fn new(id: u64, schema: &TableSchema, policy: FilterExpr) -> Self {
        let mut claims = BTreeSet::new();
        policy.visit_claims(|claim| {
            claims.insert(claim.to_string());
        });
        Self {
            id,
            alternatives: alternatives(schema, &policy),
            claims: claims.into_iter().collect(),
            schema: schema.clone(),
            policy,
        }
    }

    /// The claims a subscriber must bring, in order.
    pub(crate) fn claims(&self) -> &[String] {
        &self.claims
    }

    /// The row's identity, or `None` when a key column has no one spelling.
    fn row_topic(&self, value: impl Fn(&str, &ColumnType) -> Option<BindValue>) -> Option<Topic> {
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

    /// The alternatives `row` may meet under `claims`, each with the values
    /// its equalities compare to a claim. `None` when that is not decidable
    /// from the row.
    fn meets(&self, row: &RowValues, claims: Claims<'_>) -> Option<Vec<(usize, Vec<BindValue>)>> {
        let mut cells = serde_json::Map::new();
        self.policy.visit_columns(|name| {
            let column = self.schema.columns.iter().find(|c| c.column_name == name);
            // A cell that is left out is unknown to the policy, not false.
            if let Some((column, value)) = column.zip(row.get(name)) {
                if let Some(cell) = cell(&column.column_type, value) {
                    cells.insert(column.field_name.clone(), cell);
                }
            }
        });
        let mut met = Vec::new();
        'alternatives: for (index, alternative) in self.alternatives.iter().enumerate() {
            let fails =
                |filter: &FilterExpr| filter.evaluate(&self.schema, &cells, claims) == Truth::False;
            if alternative.rest.iter().any(fails) {
                continue;
            }
            let mut values = Vec::with_capacity(alternative.equal.len());
            for equality in &alternative.equal {
                match stored(&equality.column_type, row.get(&equality.column)?)? {
                    // NULL equals no claim.
                    BindValue::Null => continue 'alternatives,
                    value => values.push(value),
                }
            }
            met.push((index, values));
        }
        Some(met)
    }

    /// The topics `change` offers the reads it may alter, or `None` when that
    /// may be every read of the shape: it does not name its rows, or a row is
    /// admitted whatever the claims, or that is not decidable.
    fn offers(&self, change: &ReadModelChange) -> Option<Vec<Topic>> {
        let mut topics = Vec::new();
        for change in change.rows.get(&self.schema.table_name)? {
            topics.push(self.written_row(change)?);
            let Some(row) = &change.row else { continue };
            for (index, values) in self.meets(row, &|_, _| None)? {
                if values.is_empty() {
                    return None;
                }
                topics.push(Subject::Admitted(self.id, index, &values).into());
            }
        }
        Some(topics)
    }
}

/// Split a filter into alternatives, so that each `column = claim` in it can
/// be looked up. Leaving a conjunct out of an alternative only widens it, so
/// whatever is not split stays whole in `rest`.
fn alternatives(schema: &TableSchema, filter: &FilterExpr) -> Vec<Alternative> {
    let split = match filter {
        FilterExpr::Or(any) => any
            .iter()
            .flat_map(|filter| alternatives(schema, filter))
            .collect(),
        FilterExpr::And(all) => all
            .iter()
            .map(|filter| alternatives(schema, filter))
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
                alternatives(schema, &equal)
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
                rest: Vec::new(),
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    let nothing_to_look_up = split.iter().all(|alternative| alternative.equal.is_empty());
    if nothing_to_look_up || split.len() > MAX_ALTERNATIVES {
        return vec![Alternative {
            equal: Vec::new(),
            rest: vec![filter.clone()],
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
                equal: [left.equal.as_slice(), &right.equal].concat(),
                rest: [left.rest.as_slice(), &right.rest].concat(),
            })
        })
        .collect()
}

fn column_type<'s>(schema: &'s TableSchema, name: &str) -> Option<&'s ColumnType> {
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

/// A key column of a query result's row evidence, spelled as [`stored`] does.
/// The compiler selects integer keys as decimal text.
fn evidence_value(column_type: &ColumnType, value: &JsonValue) -> Option<BindValue> {
    match (column_type, value) {
        (ColumnType::Text, JsonValue::String(text)) => Some(BindValue::Text(text.clone())),
        (ColumnType::Integer | ColumnType::UnsignedInteger, JsonValue::String(text)) => {
            text.parse().ok().map(BindValue::I64)
        }
        _ => None,
    }
}

/// One subscriber's read of a [`Shape`]: a page from its first row.
#[derive(Clone, Debug)]
pub(crate) struct RowRead {
    shape: Arc<Shape>,
    /// The values of [`Shape::claims`], as the session spells them.
    claims: Vec<String>,
}

/// The rows a read's last result holds, sorted.
#[derive(Debug)]
pub(crate) struct HeldRows(Vec<Topic>);

impl RowRead {
    pub(crate) fn new(shape: Arc<Shape>, claims: Vec<String>) -> Self {
        debug_assert_eq!(shape.claims.len(), claims.len());
        Self { shape, claims }
    }

    /// The rows of one execution's result, or `None` when they are not all
    /// known.
    pub(crate) fn hold(&self, evidence: &ExtractedQueryEvidence) -> Option<HeldRows> {
        if !evidence.complete {
            return None;
        }
        let mut rows = evidence
            .records
            .iter()
            .map(|record| {
                self.shape.row_topic(|column, column_type| {
                    evidence_value(column_type, record.key_columns.get(column)?)
                })
            })
            .collect::<Option<Vec<_>>>()?;
        rows.sort_unstable();
        Some(HeldRows(rows))
    }

    fn claim(&self, claim: &ClaimRef, column_type: &ColumnType) -> Option<BindValue> {
        let index = self.shape.claims.binary_search(&claim.header).ok()?;
        parse_claim(&self.claims[index], column_type).ok()
    }

    /// This read's claim values for one alternative of its shape.
    fn values(&self, alternative: &Alternative) -> Option<Vec<BindValue>> {
        alternative
            .equal
            .iter()
            .map(|equality| self.claim(&equality.claim, &equality.column_type))
            .collect()
    }

    pub(crate) fn interest(&self, held: &HeldRows) -> Interest {
        let admitted = self
            .shape
            .alternatives
            .iter()
            .enumerate()
            .filter(|(_, alternative)| !alternative.equal.is_empty())
            .map(|(index, alternative)| {
                let values = self.values(alternative)?;
                Some(Subject::Admitted(self.shape.id, index, &values).into())
            })
            .collect::<Option<Vec<Topic>>>();
        let Some(mut topics) = admitted else {
            // The compiler parsed every claim already; if one does not parse
            // here, the whole table is the safe answer.
            return Interest::tables([&self.shape.schema.table_name]);
        };
        let everyone = Subject::Everyone(self.shape.id).into();
        topics.push(everyone);
        topics.extend(&held.0);
        Interest {
            topics,
            everyone: Some(everyone),
        }
    }

    /// Whether `change` can alter the read whose last result holds `held`.
    pub(crate) fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        let table = &self.shape.schema.table_name;
        if change.is_empty() {
            return true;
        }
        change.tables.contains(table)
            && change.rows.get(table).is_none_or(|rows| {
                rows.iter().any(|change| {
                    self.shape
                        .written_row(change)
                        .is_none_or(|row| held.0.binary_search(&row).is_ok())
                        || change.row.as_ref().is_some_and(|row| self.may_admit(row))
                })
            })
    }

    fn may_admit(&self, row: &RowValues) -> bool {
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
            met.iter().any(|(index, values)| {
                self.values(&self.shape.alternatives[*index])
                    .is_none_or(|own| own == *values)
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
    /// Every shape read so far, by table. Policies are part of the engine's
    /// configuration, so there are only as many as roles and models allow.
    shapes: HashMap<String, Vec<Arc<Shape>>>,
    reads: HashMap<ReadId, Read<W>>,
    index: BTreeSet<(Topic, ReadId)>,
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

#[derive(Debug)]
struct Read<W> {
    /// What the index holds for this read. It stays indexed while it is
    /// behind, so a read whose interest did not change waits again for free.
    topics: Vec<Topic>,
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
            shapes: HashMap::new(),
            reads: HashMap::new(),
            index: BTreeSet::new(),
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
    /// The shape of `schema` under `policy`, shared by everyone who reads it.
    pub(crate) fn shape(
        &mut self,
        schema: &TableSchema,
        policy: Option<&FilterExpr>,
    ) -> Arc<Shape> {
        let unrestricted = FilterExpr::And(Vec::new());
        let policy = policy.unwrap_or(&unrestricted);
        let known = self.shapes.get(&schema.table_name).and_then(|shapes| {
            shapes.iter().find(|shape| {
                shape.schema.model_name == schema.model_name && shape.policy == *policy
            })
        });
        if let Some(shape) = known {
            return Arc::clone(shape);
        }
        let shape = Arc::new(Shape::new(self.next_id(), schema, policy.clone()));
        self.shapes
            .entry(schema.table_name.clone())
            .or_default()
            .push(Arc::clone(&shape));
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
        (self.behind.is_empty() && self.crowd.is_empty()).then_some(self.published)
    }

    /// Open a read. It sees every change published from here on.
    pub(crate) fn open(&mut self) -> ReadId {
        let read = ReadId(self.next_id());
        self.arrive(self.published);
        self.reads.insert(
            read,
            Read {
                topics: Vec::new(),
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
        for topic in closed.topics {
            self.index.remove(&(topic, read));
        }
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
        self.watch(read, interest, wake);
        let turn = match self.reads.get_mut(&read) {
            Some(waiting) if matches!(waiting.turn, Turn::Now) => std::mem::take(&mut waiting.turn),
            // One whose turn has yet to come woke for a later change only.
            _ => Turn::Over,
        };
        self.over(read, turn)
    }

    /// As [`wait`](Self::wait), but `read` is about to execute, so it still
    /// has its turn if it had: nobody else wakes.
    pub(crate) fn watch(&mut self, read: ReadId, interest: &Interest, wake: W) -> Vec<W> {
        let Some(waiting) = self.reads.get_mut(&read) else {
            return Vec::new();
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
        let (rows, crowds) = self.offers(&change);
        let position = self.published;
        let mut woken = Vec::new();
        for read in self.interested(&rows) {
            if self.reads.get(&read).is_some_and(Read::waits) {
                woken.extend(self.move_to(read, position));
            }
        }
        let crowd = match change.is_empty() {
            true => self.reads.keys().copied().collect(),
            false => self.interested(&crowds),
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
            self.changes.push_back(Arc::new(Offer { change, crowds }));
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

    /// The topics `change` offers: those of the reads it singles out, and
    /// those of a crowd.
    fn offers(&self, change: &ReadModelChange) -> (BTreeSet<Topic>, BTreeSet<Topic>) {
        let mut rows = BTreeSet::new();
        let mut crowds = BTreeSet::from([Subject::AnyChange.into()]);
        for table in &change.tables {
            crowds.insert(Subject::Table(table).into());
            for shape in self.shapes.get(table).into_iter().flatten() {
                match shape.offers(change) {
                    Some(offered) => rows.extend(offered),
                    None => {
                        crowds.insert(Subject::Everyone(shape.id).into());
                    }
                }
            }
        }
        (rows, crowds)
    }
}

#[cfg(test)]
mod tests;
