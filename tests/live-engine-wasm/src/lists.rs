//! `order_by` and first pages over rows in memory: what the browser's
//! `query-plan/order.ts` and `index-maintenance/engine.ts` do for one table.

use std::cmp::Ordering;

use serde_json::Value;

use crate::graphql::filter::Truth;
use crate::table::{ColumnType, TableSchema};
use crate::{Plan, Row};

/// One `order_by` entry.
pub(crate) struct Key {
    pub(crate) column: String,
    pub(crate) descending: bool,
    /// `None` leaves it to the database, which only it can answer.
    pub(crate) nulls_first: Option<bool>,
}

pub(crate) enum Applied {
    Unchanged,
    Changed {
        left: Option<usize>,
        entered: Option<usize>,
    },
    Undecided,
}

/// The first page of a read, in order.
pub(crate) struct List {
    rows: Vec<Row>,
}

impl List {
    pub(crate) fn new(rows: Vec<Row>) -> Self {
        Self { rows }
    }

    pub(crate) fn apply(&mut self, plan: &Plan, row: Row) -> Applied {
        let admitted = match plan.admits(&row) {
            Truth::Unknown => return Applied::Undecided,
            truth => truth == Truth::True,
        };
        let key = &plan.schema.primary_key.columns;
        let same = |held: &Row| key.iter().all(|column| held.get(column) == row.get(column));
        let left = self.rows.iter().position(same);
        // A full page may have a row after it that nobody here has seen.
        let full = plan.limit.is_some_and(|limit| self.rows.len() >= limit);
        let entered = if admitted {
            let others = self
                .rows
                .iter()
                .enumerate()
                .filter(|(at, _)| Some(*at) != left);
            let mut place = 0;
            for (_, other) in others {
                match compare(plan, &row, other) {
                    None => return Applied::Undecided,
                    Some(Ordering::Less) => break,
                    Some(_) => place += 1,
                }
            }
            Some(place)
        } else {
            None
        };
        let last = self.rows.len() - usize::from(left.is_some());
        match (left, entered) {
            (None, None) => return Applied::Unchanged,
            (None, Some(place)) if full && place == last => return Applied::Unchanged,
            (Some(_), None) if full => return Applied::Undecided,
            (Some(_), Some(place)) if full && place == last => return Applied::Undecided,
            _ => {}
        }
        if let Some(left) = left {
            self.rows.remove(left);
        }
        if let Some(place) = entered {
            self.rows.insert(place, row);
        }
        if let Some(limit) = plan.limit {
            self.rows.truncate(limit);
        }
        Applied::Changed { left, entered }
    }
}

/// `left` against `right` under the plan's order and then their keys.
fn compare(plan: &Plan, left: &Row, right: &Row) -> Option<Ordering> {
    for key in &plan.order {
        let order = cells(&plan.schema, key, left, right)?;
        if order.is_ne() {
            return Some(order);
        }
    }
    for column in &plan.schema.primary_key.columns {
        let order = values(&plan.schema, column, left.get(column)?, right.get(column)?)?;
        if order.is_ne() {
            return Some(order);
        }
    }
    Some(Ordering::Equal)
}

fn cells(schema: &TableSchema, key: &Key, left: &Row, right: &Row) -> Option<Ordering> {
    let (left, right) = (left.get(&key.column)?, right.get(&key.column)?);
    match (left.is_null(), right.is_null()) {
        (true, true) => Some(Ordering::Equal),
        (false, false) => {
            let order = values(schema, &key.column, left, right)?;
            Some(if key.descending {
                order.reverse()
            } else {
                order
            })
        }
        (left_null, _) => Some(if left_null == key.nulls_first? {
            Ordering::Less
        } else {
            Ordering::Greater
        }),
    }
}

fn values(schema: &TableSchema, column: &str, left: &Value, right: &Value) -> Option<Ordering> {
    let column = schema.columns.iter().find(|c| c.column_name == column)?;
    match column.column_type {
        ColumnType::Text => Some(left.as_str()?.cmp(right.as_str()?)),
        ColumnType::Boolean => Some(left.as_bool()?.cmp(&right.as_bool()?)),
        ColumnType::Integer | ColumnType::UnsignedInteger => {
            Some(left.as_i64()?.cmp(&right.as_i64()?))
        }
        ColumnType::Float => left.as_f64()?.partial_cmp(&right.as_f64()?),
        _ => None,
    }
}
