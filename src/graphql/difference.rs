//! What changed between two frames of one subscription.
//!
//! A subscriber that asks for differences gets, after a complete frame, only
//! what changed: the origin finds it (`find`), and [`follow`] is a reader that
//! puts the next complete frame together again, as a gateway does, which has no
//! engine. `docs/live-query-delivery.md` is the contract and
//! `js/src/difference.ts` the browser's reader.
//!
//! # What a difference may carry
//!
//! Both frames are complete responses that GraphQL resolved for this one
//! subscriber, as if it had not asked. Every value and every row's evidence in
//! a difference is copied out of the next one, so it holds nothing that the
//! complete frame would not. A row that left is just not taken along: the
//! difference does not say whether it was deleted, changed or hidden.
//!
//! Code that builds a [`Change`] from changed rows, without a second result,
//! has no such guarantee. For each entry it must itself check the row policy
//! of the row's table *and* that every row above it is still shown, the
//! `where`, order and page of each list the row can enter, move in or leave
//! (a row that leaves a full page lets another in), and the columns granted to
//! the role. It must spell each value as the database does in a result, and
//! send nothing when all of a commit is outside what the reader sees.

use std::collections::BTreeMap;

use async_graphql_value::{indexmap::IndexMap, ConstValue as Value, Name};
use serde::{Deserialize, Serialize};

use super::client_manifest::DISTRIBUTED_CLIENT_PROTOCOL_VERSION;
use super::protocol::{
    DistributedDifferenceV1, DistributedLiveMetadata, DistributedQuerySnapshot,
    DistributedRecordRevision,
};

#[cfg(feature = "graphql")]
mod find;
#[cfg(feature = "graphql")]
pub(crate) use find::Followed;

/// How a value of the last result becomes the one of the next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Change {
    /// Another value in its place, with the evidence of each row in it. A
    /// record's `path` starts at the value.
    Whole {
        value: Value,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        records: Vec<DistributedRecordRevision>,
    },
    /// The same object: its members that changed and, if it is a row with
    /// another revision, its new incarnation and revision.
    Fields {
        fields: BTreeMap<Name, Change>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<(String, String)>,
    },
    /// The same list: every item it has now, in order. An item of the last
    /// result that is not among them left the list.
    Items { items: Vec<Item> },
}

/// Items of the next list, by their places in the last one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Item {
    /// `[place, count]`: items as they were.
    Same(usize, usize),
    /// `[place, change]`: one item, changed.
    Changed(usize, Change),
    /// An item the list did not have: a [`Change::Whole`].
    New(Change),
}

/// The records with a path, in its order: those at and below one place of the
/// result are then next to each other.
fn by_path(records: &[DistributedRecordRevision]) -> Vec<&DistributedRecordRevision> {
    let mut records: Vec<_> = records.iter().filter(|row| row.path.is_some()).collect();
    records.sort_by_key(|row| &row.path);
    records
}

fn steps(record: &DistributedRecordRevision) -> &[String] {
    record.path.as_deref().unwrap_or_default()
}

/// The evidence of the rows at and below one place of a result, which the
/// first `depth` steps of their paths lead to.
#[derive(Clone, Copy)]
struct Rows<'a> {
    records: &'a [&'a DistributedRecordRevision],
    depth: usize,
}

impl<'a> Rows<'a> {
    /// The row at the place itself.
    fn own(self) -> Option<&'a DistributedRecordRevision> {
        let first = self.records.first().copied();
        first.filter(|record| steps(record).len() == self.depth)
    }

    fn below(self, step: &str) -> Self {
        let until = |last: bool| {
            self.records.partition_point(|record| {
                let next = steps(record).get(self.depth).map(String::as_str);
                next < Some(step) || (last && next == Some(step))
            })
        };
        Self {
            records: &self.records[until(false)..until(true)],
            depth: self.depth + 1,
        }
    }

    /// The records with paths that start at `path` instead of here.
    fn moved_to(self, path: &'a [String]) -> impl Iterator<Item = DistributedRecordRevision> + 'a {
        self.records.iter().map(move |record| {
            let path = path.iter().chain(&steps(record)[self.depth..]);
            DistributedRecordRevision {
                path: Some(path.cloned().collect()),
                ..(*record).clone()
            }
        })
    }
}

/// The value that `change` makes of `value`, at `path` in the next result. The
/// evidence of the rows in it goes to `records`. `None` when the change is not
/// one of this value.
fn apply(
    change: Option<&Change>,
    value: &Value,
    rows: Rows<'_>,
    path: &mut Vec<String>,
    records: &mut Vec<DistributedRecordRevision>,
) -> Option<Value> {
    match (change, value) {
        (None, _) => {
            records.extend(rows.moved_to(path));
            Some(value.clone())
        }
        (
            Some(Change::Whole {
                value,
                records: new,
            }),
            _,
        ) => {
            let new: Vec<_> = new.iter().collect();
            let rows = Rows {
                records: &new,
                depth: 0,
            };
            records.extend(rows.moved_to(path));
            Some(value.clone())
        }
        (Some(Change::Fields { fields, revision }), Value::Object(old)) => {
            if fields.keys().any(|key| !old.contains_key(key)) {
                return None;
            }
            let row = rows.own();
            if row.is_none() && revision.is_some() {
                return None;
            }
            if let Some(row) = row {
                let revision = revision.clone();
                let (incarnation, revision) =
                    revision.unwrap_or_else(|| (row.incarnation.clone(), row.revision.clone()));
                records.push(DistributedRecordRevision {
                    path: Some(path.clone()),
                    incarnation,
                    revision,
                    ..row.clone()
                });
            }
            let mut next = IndexMap::with_capacity(old.len());
            for (key, value) in old {
                path.push(key.to_string());
                let value = apply(fields.get(key), value, rows.below(key), path, records);
                path.pop();
                next.insert(key.clone(), value?);
            }
            Some(Value::Object(next))
        }
        (Some(Change::Items { items }), Value::List(old)) => {
            // An item that is taken is there no more.
            let mut left: Vec<_> = old.iter().map(Some).collect();
            let mut next = Vec::new();
            let mut add = |at: Option<usize>, change: Option<&Change>| {
                let (value, rows) = match at {
                    Some(at) => (left.get_mut(at)?.take()?, rows.below(&at.to_string())),
                    None => (
                        &Value::Null,
                        Rows {
                            records: &[],
                            depth: 0,
                        },
                    ),
                };
                path.push(next.len().to_string());
                let value = apply(change, value, rows, path, records);
                path.pop();
                next.push(value?);
                Some(())
            };
            for item in items {
                match item {
                    Item::Same(_, 0) => return None,
                    Item::Same(from, count) => {
                        (0..*count).try_for_each(|n| add(Some(from.checked_add(n)?), None))?;
                    }
                    Item::Changed(from, change) => add(Some(*from), Some(change))?,
                    Item::New(change) => add(None, Some(change))?,
                }
            }
            Some(Value::List(next))
        }
        _ => None,
    }
}

/// Follow a live query that was asked for differences, one response at a time:
/// `frame` itself when it is complete, or `last`, the complete frame before
/// it, with what `frame` says changed. `None` when `frame` is not the one
/// after `last`, because one was lost, repeated or overtaken, or its change is
/// none of `last`, or it says anything besides what changed, or `last` has
/// errors, of which it cannot say what became: the reader has to subscribe
/// again, and the first frame of a subscription is complete.
pub fn follow(
    last: Option<&serde_json::Value>,
    frame: serde_json::Value,
) -> Option<serde_json::Value> {
    let before = last.map(|last| &last["extensions"]["distributed"]);
    let number = before.and_then(|before| before["live"]["frame"].as_u64());
    let expected = number.unwrap_or(0) + 1;

    let protocol = &frame["extensions"]["distributed"];
    if protocol.get("difference").is_none() {
        let number = protocol["live"]["frame"].as_u64();
        return number
            .is_none_or(|number| number == expected)
            .then_some(frame);
    }
    let DistributedDifferenceV1 {
        protocol_version,
        difference,
    } = serde_json::from_value(protocol.clone()).ok()?;
    // Whoever checks the frame that this makes, a gateway its scope, sees the
    // envelope of `last`. So what the difference has of one must be nothing.
    let bare = frame["data"].is_null() && frame.get("errors").is_none();
    let follows = difference.frame == expected;
    let failed = last?.get("errors").is_some();
    if !bare || protocol_version != DISTRIBUTED_CLIENT_PROTOCOL_VERSION || !follows || failed {
        return None;
    }
    let mut envelope = before?.as_object()?.clone();
    let snapshot = envelope.get_mut("snapshot")?;
    let mut next: DistributedQuerySnapshot = serde_json::from_value(snapshot.take()).ok()?;

    // A subscription has one root field.
    let (root, value) = last?["data"].as_object()?.iter().next()?;
    let value = Value::from_json(value.clone()).ok()?;
    let mut records = difference.records;
    let rows = Rows {
        records: &by_path(&next.records),
        depth: 1,
    };
    let mut path = vec![root.clone()];
    let change = difference.change.as_ref();
    let value = apply(change, &value, rows, &mut path, &mut records)?;

    next.records = records;
    next.indexes = difference.indexes;
    next.observations = difference.observations;
    *snapshot = serde_json::to_value(&next).ok()?;

    let live = envelope.get_mut("live")?;
    let mut next_live: DistributedLiveMetadata = serde_json::from_value(live.take()).ok()?;
    // Nothing follows a frame that was not counted.
    next_live.frame.replace(difference.frame)?;
    next_live.reset = !next.indexes_comparable;
    let indexes = next.indexes.into_iter();
    next_live.cursors = indexes.filter_map(|index| index.resume).collect();
    *live = serde_json::to_value(next_live).ok()?;
    Some(serde_json::json!({
        "data": { root: value },
        "extensions": { "distributed": envelope },
    }))
}

#[cfg(test)]
mod corpus;
#[cfg(all(test, feature = "graphql"))]
mod tests;
