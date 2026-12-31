//! What one changed row does to a list somebody was sent, decided from the row
//! itself: no SQL, no I/O, no clock.
//!
//! The answer is the list SQL would now give, as an [`Edit`] of the last one,
//! or that only the database can tell. Asking once too often costs a
//! statement; a list that SQL would not give is a defect.
//!
//! A list is known by the *place* of each of its rows: the values it sorts
//! them by, which are the `order_by` columns and then the primary key. The
//! compiler ends every `ORDER BY` with the primary key, ascending, so no two
//! rows tie, and SQLite and Postgres order equal rows alike. Nothing else of a
//! held row decides anything: a row that did not change still meets the
//! filter, or [`LiveList::new`] refuses the filter. A keyset page needs nothing
//! of its own either, its cursor is part of the filter.
//!
//! # What only the database can tell
//!
//! - Whether a row meets the filter, when [`FilterExpr::met_by`] cannot say.
//! - The place of a row whose value is not known or does not order here: JSON,
//!   NaN (SQLite stores NULL for it) and the infinities (no JSON answer holds
//!   one as a number), and on Postgres a timestamp in a spelling that
//!   `time::instant` does not read.
//! - The row behind a full page. It was never sent, so a page that loses a row
//!   asks for that one row ([`Edit::next`]).
//! - The rows in front of an `offset`. They were never sent either. When one of
//!   them goes the page moves up, and a commit does not publish what a row was
//!   before. So a changed row that the page does not hold may have been one of
//!   them, unless the list is sorted by nothing but its primary key: then the
//!   row stood where it stands now.
//!
//! # What the caller owes
//!
//! - Every change to the table, one at a time and in the order of the commits.
//!   A [`RowChange`] has no version: of two changes of one row that arrive the
//!   wrong way round the older one stays, and nobody can tell. A repository
//!   publishes a commit once it is done, when the next one may be done too, so
//!   its channel alone does not promise that order.
//! - The answer to [`Edit::next`], through [`LiveList::answer`]. The page takes
//!   no change before.
//!
//! The database may be ahead of the changes, when it is asked for the list and
//! when it answers `next`. The list is then SQL's again once it has taken the
//! changes that the database was ahead of.

use std::cmp::Ordering;

use base64::Engine as _;

use super::filter::{CmpOp, FilterExpr, LitValue, Operand};
use crate::read_model::RowChange;
use crate::table::{ColumnType, RowValue, RowValues, TableSchema, TableSqlDialect};
use crate::time::instant;

/// A list as its query asks for it, apart from the filter.
#[derive(Clone, Debug)]
pub struct LiveList {
    /// `order_by`, then the primary key.
    sort: Vec<Sort>,
    /// How many columns of `sort` are the primary key.
    key: usize,
    limit: usize,
    offset: usize,
}

#[derive(Clone, Debug)]
struct Sort {
    column: String,
    /// What the database compares.
    column_type: ColumnType,
    nullable: bool,
    descending: bool,
    nulls_first: bool,
}

/// What a change makes of a list: the row at `from` goes, its new version comes
/// in at `to`, and a row that is then past the limit goes. The default leaves
/// the list as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub from: Option<usize>,
    /// Counted without the row at `from`; and the row's new place.
    pub to: Option<(usize, Vec<RowValue>)>,
    /// The page is one row short and only the database has it: the first row
    /// of the list, in its order, that meets this too. There may be none.
    /// Until [`LiveList::answer`] is given it, the page ends with an empty
    /// place, which is what `to` brings in.
    pub next: Option<FilterExpr>,
}

impl LiveList {
    /// `filter` is the row policy and the client's `where`. `order_by` is what
    /// the statement sorts by, each column with its direction as GraphQL spells
    /// it: `compile::order_columns`, and not the argument of the query, of
    /// which the compiler leaves out the columns that the role may not read.
    /// `limit` and `offset` are what the statement binds.
    ///
    /// `None` when every change to the list has to ask the database: a column
    /// has no order here, or a row may enter or leave without a change of its
    /// own.
    pub fn new(
        schema: &TableSchema,
        dialect: TableSqlDialect,
        filter: &FilterExpr,
        order_by: &[(&str, &str)],
        limit: usize,
        offset: usize,
    ) -> Option<Self> {
        let is_instant = |name: &str| {
            let mut columns = schema.columns.iter().filter(|c| c.column_name == name);
            dialect == TableSqlDialect::Postgres
                && columns.any(|c| c.column_type == ColumnType::Timestamp)
        };
        if !is_steady(filter, &is_instant) {
            return None;
        }
        let sort = |(name, direction): (&str, &str)| {
            let column = schema.columns.iter().find(|c| c.column_name == name)?;
            let descending = direction.starts_with("desc");
            Some(Sort {
                column: name.to_string(),
                column_type: match (dialect, &column.column_type) {
                    (_, ColumnType::Json | ColumnType::Unsupported(_)) => return None,
                    // SQLite keeps a timestamp as the text it was given.
                    (TableSqlDialect::Sqlite, ColumnType::Timestamp) => ColumnType::Text,
                    (_, column_type) => column_type.clone(),
                },
                nullable: column.nullable,
                descending,
                nulls_first: match direction.split_once("_nulls_") {
                    Some((_, side)) => side == "first",
                    // NULL is the least value to SQLite, the greatest to Postgres.
                    None => descending == (dialect == TableSqlDialect::Postgres),
                },
            })
        };
        let key = schema.primary_key.columns.iter();
        let key = key.map(|column| (column.as_str(), "asc"));
        let sort = order_by.iter().copied().chain(key).map(sort);
        Some(Self {
            sort: sort.collect::<Option<_>>()?,
            key: schema.primary_key.columns.len(),
            limit,
            offset,
        })
    }

    /// The place of a row by its columns' values. `None` when one is not known
    /// or has no order here.
    pub fn place<'v>(&self, value: impl Fn(&str) -> Option<&'v RowValue>) -> Option<Vec<RowValue>> {
        let sort = self.sort.iter();
        sort.map(|sort| sort.value(value(&sort.column)?)).collect()
    }

    /// What `change` does to the list whose rows were at the places `held`.
    ///
    /// `meets` says whether the row's new version meets the row policy and the
    /// client's `where`, or that this is not known ([`FilterExpr::met_by`]).
    /// `None` when only the database can tell the new list.
    pub fn change(
        &self,
        held: &[Vec<RowValue>],
        change: &RowChange,
        meets: Option<bool>,
    ) -> Option<Edit> {
        if held.last().is_some_and(Vec::is_empty) {
            // The page awaits its last row, and is no list of its own.
            return None;
        }
        let full = held.len() >= self.limit;
        let key = self.sort[self.sort.len() - self.key..].iter();
        let key = key.map(|sort| sort.value(change.key.get(&sort.column)?));
        let key = key.collect::<Option<Vec<_>>>()?;
        let from = held.iter().position(|place| place.ends_with(&key));
        // Whether the row may have stood in front of the page.
        let skipped = self.offset > 0 && from.is_none() && {
            match self.place(|column| change.key.get(column)) {
                Some(place) => self.rank(held, &place)? == 0,
                None => true,
            }
        };

        let to = match &change.row {
            Some(row) if meets != Some(false) => {
                let place = self.place(|column| row.get(column))?;
                let rank = self.rank(held, &place)?;
                if from.is_none() && !skipped && full && rank == held.len() {
                    // Behind the page, if it meets the filter at all.
                    return Some(Edit::default());
                }
                let itself = from.is_some_and(|from| from < rank);
                meets?.then_some((rank - usize::from(itself), place))
            }
            _ => None,
        };

        let Some(from) = from else {
            // A page of no rows has too few in front of it, and still has when
            // one of them goes.
            let unknown = skipped && !(held.is_empty() && to.is_none());
            return (!unknown).then(|| Edit {
                to,
                ..Edit::default()
            });
        };
        let last = held.len() - 1;
        let to = match to {
            Some((at, place)) => {
                let moved = self.compare(&place, &held[from])?;
                // In front of every other row of the page. Of those that the
                // offset skips too? They were in front of its old place.
                if self.offset > 0 && at == 0 && !(from == 0 && moved.is_ge()) {
                    return None;
                }
                // Behind every other row. Of those behind the page too? They
                // were behind its old place.
                let listed = !full || at < last || (from == last && moved.is_le());
                listed.then_some((at, place))
            }
            None => None,
        };
        let (to, next) = match to {
            // The database may be ahead: the row it finds may have stood in
            // front of the page, and nobody would see it leave.
            None if full && self.offset > 0 => return None,
            // Whatever was behind the page is behind its last row.
            None if full => (Some((last, Vec::new())), Some(self.after(&held[last])?)),
            to => (to, None),
        };
        Some(Edit {
            from: Some(from),
            to,
            next,
        })
    }

    /// What `found`, the row that [`Edit::next`] asked for, does to the page
    /// `held` that awaits it. `None` when only the database can tell the list:
    /// the row has no place, or the page holds it already. Then the database is
    /// ahead of a change that moves the row to the end, and there may be
    /// another to take its old place.
    pub fn answer(&self, held: &[Vec<RowValue>], found: Option<&RowValues>) -> Option<Edit> {
        let (awaited, held) = held.split_last()?;
        if !awaited.is_empty() {
            return None;
        }
        let to = match found {
            Some(row) => {
                let place = self.place(|column| row.get(column))?;
                let key = &place[place.len() - self.key..];
                if held.iter().any(|held| held.ends_with(key)) {
                    return None;
                }
                Some((held.len(), place))
            }
            None => None,
        };
        Some(Edit {
            from: Some(held.len()),
            to,
            next: None,
        })
    }

    /// How many of the `held` places are in front of `place`.
    fn rank(&self, held: &[Vec<RowValue>], place: &[RowValue]) -> Option<usize> {
        let (mut low, mut high) = (0, held.len());
        while low < high {
            let middle = (low + high) / 2;
            if self.compare(&held[middle], place)?.is_lt() {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(low)
    }

    /// How the statement orders two rows. `None` for places of another list.
    fn compare(&self, left: &[RowValue], right: &[RowValue]) -> Option<Ordering> {
        for (sort, values) in self.sort.iter().zip(left.iter().zip(right)) {
            let nulls = match sort.nulls_first {
                true => Ordering::Less,
                false => Ordering::Greater,
            };
            let order = match values {
                (RowValue::Null, RowValue::Null) => Ordering::Equal,
                (RowValue::Null, _) => nulls,
                (_, RowValue::Null) => nulls.reverse(),
                (left, right) => {
                    let order = match (left, right) {
                        (RowValue::Bool(left), RowValue::Bool(right)) => left.cmp(right),
                        (RowValue::I64(left), RowValue::I64(right)) => left.cmp(right),
                        (RowValue::U64(left), RowValue::U64(right)) => left.cmp(right),
                        (RowValue::F64(left), RowValue::F64(right)) => left.partial_cmp(right)?,
                        // Generated text columns compare by their bytes.
                        (RowValue::String(left), RowValue::String(right)) => left.cmp(right),
                        (RowValue::Bytes(left), RowValue::Bytes(right)) => left.cmp(right),
                        _ => return None,
                    };
                    match sort.descending {
                        true => order.reverse(),
                        false => order,
                    }
                }
            };
            if order.is_ne() {
                return Some(order);
            }
        }
        Some(Ordering::Equal)
    }

    /// The rows that the statement orders behind `place`.
    fn after(&self, place: &[RowValue]) -> Option<FilterExpr> {
        let mut tied = Vec::new();
        let mut any = Vec::new();
        for (sort, value) in self.sort.iter().zip(place) {
            let is_null = |is_null| FilterExpr::IsNull {
                column: sort.column.clone(),
                is_null,
            };
            let (behind, equal) = if *value == RowValue::Null {
                (sort.nulls_first.then(|| is_null(false)), is_null(true))
            } else {
                let value = sort.literal(value)?;
                let compare = |op| FilterExpr::Cmp {
                    column: sort.column.clone(),
                    op,
                    rhs: Operand::Lit(value.clone()),
                };
                let further = compare(match sort.descending {
                    true => CmpOp::Lt,
                    false => CmpOp::Gt,
                });
                let behind = match sort.nullable && !sort.nulls_first {
                    true => further.or(is_null(true)),
                    false => further,
                };
                (Some(behind), compare(CmpOp::Eq))
            };
            if let Some(behind) = behind {
                any.push(FilterExpr::And([tied.as_slice(), &[behind]].concat()));
            }
            tied.push(equal);
        }
        Some(FilterExpr::Or(any))
    }
}

/// Whether a row that does not change always or never meets `filter`. A
/// relationship may lead to a row that does change, and Postgres may read a
/// time off its clock (`now`), if `is_instant` says that the column is one.
fn is_steady(filter: &FilterExpr, is_instant: &dyn Fn(&str) -> bool) -> bool {
    let compares = |column: &str, operands: &[Operand]| {
        let fixed = |operand: &Operand| match operand {
            Operand::Lit(LitValue::String(text)) => instant(text).is_some(),
            Operand::Lit(_) => true,
            Operand::Claim(_) => false,
        };
        !is_instant(column) || operands.iter().all(fixed)
    };
    match filter {
        FilterExpr::And(filters) | FilterExpr::Or(filters) => {
            filters.iter().all(|filter| is_steady(filter, is_instant))
        }
        FilterExpr::Not(filter) => is_steady(filter, is_instant),
        FilterExpr::Rel { .. } => false,
        FilterExpr::Cmp { column, rhs, .. } => compares(column, std::slice::from_ref(rhs)),
        FilterExpr::In { column, values, .. } => compares(column, values),
        FilterExpr::IsNull { .. } => true,
    }
}

impl Sort {
    /// A stored value as [`compare`](LiveList::compare) reads it: a timestamp
    /// of Postgres is its instant, whoever spelled it. `None` when it has no
    /// order here.
    fn value(&self, value: &RowValue) -> Option<RowValue> {
        match (&self.column_type, value) {
            (ColumnType::Timestamp, RowValue::String(text)) => instant(text).map(RowValue::I64),
            (ColumnType::Text, RowValue::String(_))
            | (ColumnType::Boolean, RowValue::Bool(_))
            | (ColumnType::Integer, RowValue::I64(_))
            | (ColumnType::UnsignedInteger, RowValue::U64(_))
            | (ColumnType::Bytes, RowValue::Bytes(_))
            | (_, RowValue::Null) => Some(value.clone()),
            (ColumnType::Float, RowValue::F64(number)) => number.is_finite().then(|| value.clone()),
            _ => None,
        }
    }

    /// A [`value`](Self::value) for the database to compare the column to.
    fn literal(&self, value: &RowValue) -> Option<LitValue> {
        Some(match (&self.column_type, value) {
            (ColumnType::Timestamp, RowValue::I64(instant)) => {
                // Postgres takes a Julian day for a date, which saves a calendar.
                let (seconds, micros) = (instant / 1_000_000, instant % 1_000_000);
                let (minutes, second) = (seconds / 60, seconds % 60);
                let (day, hour, minute) = (minutes / 1_440, minutes / 60 % 24, minutes % 60);
                LitValue::String(format!(
                    "J{day} {hour:02}:{minute:02}:{second:02}.{micros:06}+00"
                ))
            }
            (_, RowValue::Bool(value)) => LitValue::Bool(*value),
            (_, RowValue::I64(value)) => LitValue::I64(*value),
            (_, RowValue::U64(value)) => LitValue::I64(i64::try_from(*value).ok()?),
            (_, RowValue::F64(value)) => LitValue::F64(*value),
            (_, RowValue::String(value)) => LitValue::String(value.clone()),
            (_, RowValue::Bytes(value)) => {
                LitValue::String(base64::engine::general_purpose::STANDARD.encode(value))
            }
            (_, RowValue::Null | RowValue::Json(_)) => return None,
        })
    }
}
