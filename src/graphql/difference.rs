//! What changed between two frames of one subscription.
//!
//! A subscriber that asks for differences gets, after a complete frame, only
//! what changed: [`Followed`] finds it, and [`follow`] is a reader that puts
//! the next complete frame together again. `docs/live-query-delivery.md` is
//! the contract and `js/src/difference.ts` the browser's reader.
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

use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasher;

use async_graphql::{Name, Response, Value};
use serde::{Deserialize, Serialize};

use super::client_manifest::DISTRIBUTED_CLIENT_PROTOCOL_VERSION;
use super::compile::SelectionNode;
use super::protocol::{
    DistributedDifference, DistributedDifferenceV1, DistributedEnvelopeV1, DistributedLiveMode,
    DistributedQuerySnapshot, DistributedRecordRevision,
};
use super::subscribe::{hash_json, KEYS};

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

/// What a subscriber that asked for differences was sent, as far as its next
/// frame depends on it.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    /// How many frames.
    frames: u64,
    nested: Nested,
    last: Option<Outline>,
}

impl Followed {
    /// Every frame shows `selection`, a root field.
    pub(crate) fn show(&mut self, selection: &SelectionNode) {
        self.nested = Nested::of(selection);
    }

    /// Number the next frame, which is `response` with `envelope`, and say
    /// what changed since the last one. `None` when it is to be sent complete:
    /// the subscriber has nothing that it follows, or nothing in common with
    /// it.
    pub(crate) fn next(
        &mut self,
        response: &Response,
        envelope: &mut DistributedEnvelopeV1,
    ) -> Option<DistributedDifference> {
        let last = self.last.take();
        let (live, snapshot) = (envelope.live.as_mut()?, envelope.snapshot.as_mut()?);
        self.frames += 1;
        live.frame = Some(self.frames);
        let Value::Object(data) = &response.data else {
            return None;
        };
        // A difference has no place for errors, and values are missing where
        // they are. A subscription has one root field.
        let value = data
            .values()
            .next()
            .filter(|_| response.errors.is_empty())?;
        let (change, outline) = difference(last.as_ref(), value, &self.nested, snapshot);
        self.last = Some(outline);
        // A resumable frame that is a reset does not follow another one.
        let follows = last.is_some() && (!live.reset || live.mode == DistributedLiveMode::Snapshot);
        if !follows || matches!(change, Some(Change::Whole { .. })) {
            return None;
        }
        let nowhere = snapshot.records.iter().filter(|row| row.path.is_none());
        Some(DistributedDifference {
            frame: self.frames,
            change,
            records: nowhere.cloned().collect(),
            indexes: std::mem::take(&mut snapshot.indexes),
            observations: std::mem::take(&mut snapshot.observations),
        })
    }
}

/// The members of an object that are objects or lists of them, by response
/// key. Every other one, a JSON column as well as a number, is one value that
/// changes as a whole: GraphQL selects fields of the former and none of the
/// latter.
#[derive(Debug, Default)]
struct Nested(Vec<(Name, Nested)>);

impl Nested {
    fn of(selection: &SelectionNode) -> Self {
        let members = selection.children.iter();
        let nested = members.filter(|member| !member.children.is_empty());
        Self(
            nested
                .map(|member| (Name::new(&member.response_key), Self::of(member)))
                .collect(),
        )
    }

    fn below(&self, key: &Name) -> Option<&Self> {
        let mut members = self.0.iter();
        members
            .find(|(member, _)| member == key)
            .map(|(_, nested)| nested)
    }
}

/// What [`difference`] has to know of the last result: a 64-bit hash of each
/// value with its place. An origin keeps one for each subscriber that asked,
/// so it has to be small (`docs/live/memory.md`). Two values with one hash
/// would hide a change (`docs/live-query-delivery.md` says until when), which
/// is as unlikely as in the hash gate of `super::subscribe`: the hashes are
/// keyed, so nobody can look for such values.
#[derive(Debug, Default, PartialEq)]
struct Outline {
    /// Values and rows' revisions, sorted.
    values: Box<[u64]>,
    /// The objects and lists that a change can go into, sorted: an object
    /// with its place in its list, a list with its length.
    places: Box<[(u64, usize)]>,
}

/// What makes `value` of the result that `last` outlines, or `None` when it is
/// as it was or there is no last one; and the outline of `value`. A
/// [`Change::Whole`] means that the two have nothing in common, not even what
/// kind of evidence they carry: send a complete frame.
fn difference(
    last: Option<&Outline>,
    value: &Value,
    nested: &Nested,
    snapshot: &DistributedQuerySnapshot,
) -> (Option<Change>, Outline) {
    let records = by_path(&snapshot.records);
    let mut walk = Walk {
        last,
        values: Vec::new(),
        places: Vec::new(),
    };
    let place = KEYS.hash_one((
        snapshot.scope_token.as_str(),
        snapshot.records_complete,
        snapshot.indexes_comparable,
    ));
    // A path starts with the root field, whose value this is.
    let rows = Rows {
        records: &records,
        depth: 1,
    };
    let change = walk.visit(value, Some(nested), rows, place, last.is_some());
    walk.values.sort_unstable();
    walk.places.sort_unstable();
    let outline = Outline {
        values: walk.values.into(),
        places: walk.places.into(),
    };
    (change, outline)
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

    /// `value`, which is at this place, as a change that needs nothing else.
    fn whole(self, value: &Value) -> Change {
        Change::Whole {
            value: value.clone(),
            records: self.moved_to(&[]).collect(),
        }
    }
}

/// One pass over a result: it outlines it and compares it with the last one's
/// outline. `known` says that the last result had the object or list that a
/// value is in; without it there is nothing to compare, only to outline.
struct Walk<'a> {
    last: Option<&'a Outline>,
    values: Vec<u64>,
    places: Vec<(u64, usize)>,
}

impl Walk<'_> {
    /// `nested` is absent for what changes as a whole.
    fn visit(
        &mut self,
        value: &Value,
        nested: Option<&Nested>,
        rows: Rows<'_>,
        place: u64,
        known: bool,
    ) -> Option<Change> {
        match (value, nested) {
            (Value::Object(fields), Some(nested)) => {
                match self.object(fields, nested, rows, place, 0, known) {
                    Some((_, change)) => change,
                    None => known.then(|| rows.whole(value)),
                }
            }
            (Value::List(items), Some(nested)) if !items.is_empty() => {
                self.list(value, items, nested, rows, place, known)
            }
            _ => {
                let had = self.had(KEYS.hash_one((place, hash_json(value))));
                (known && !had).then(|| rows.whole(value))
            }
        }
    }

    /// Outline `value` and say whether the last result had it.
    fn had(&mut self, value: u64) -> bool {
        self.values.push(value);
        self.last
            .is_some_and(|last| last.values.binary_search(&value).is_ok())
    }

    /// What the last result had there: an [`Outline`]'s place.
    fn was(&mut self, place: u64, now: usize) -> Option<usize> {
        self.places.push((place, now));
        let places = &self.last?.places;
        let at = places.binary_search_by_key(&place, |(place, _)| *place);
        at.ok().map(|at| places[at].1)
    }

    /// Where in its list the object was, and what changed in it. `None` when
    /// the last result did not have it there: another row, or other members.
    fn object(
        &mut self,
        fields: &async_graphql::indexmap::IndexMap<Name, Value>,
        nested: &Nested,
        rows: Rows<'_>,
        place: u64,
        at: usize,
        known: bool,
    ) -> Option<(usize, Option<Change>)> {
        let own = rows.own();
        let row = own.map(|row| (row.scope_token.as_str(), row.tombstone));
        let members: Vec<&str> = fields.keys().map(Name::as_str).collect();
        let place = KEYS.hash_one((place, row, members));
        let was = self.was(place, at).filter(|_| known);
        let mut changed = BTreeMap::new();
        for (key, value) in fields {
            let place = KEYS.hash_one((place, key.as_str()));
            let (nested, rows) = (nested.below(key), rows.below(key));
            if let Some(change) = self.visit(value, nested, rows, place, was.is_some()) {
                changed.insert(key.clone(), change);
            }
        }
        let revision = own.and_then(|row| {
            let had = self.had(KEYS.hash_one((place, &row.incarnation, &row.revision)));
            (!had).then(|| (row.incarnation.clone(), row.revision.clone()))
        });
        let change = Change::Fields {
            fields: changed,
            revision,
        };
        let nothing =
            matches!(&change, Change::Fields { fields, revision: None } if fields.is_empty());
        was.map(|was| (was, (!nothing).then_some(change)))
    }

    /// An item is known by its evidence and so can have changed. One without
    /// is known by its content, and is the same or another. Either can be
    /// there twice, as a join can list a row, so it is also the first, second
    /// or `nth` like it.
    fn list(
        &mut self,
        value: &Value,
        items: &[Value],
        nested: &Nested,
        rows: Rows<'_>,
        place: u64,
        known: bool,
    ) -> Option<Change> {
        let had = self.was(place, items.len()).filter(|_| known);
        let mut seen: HashMap<u64, usize> = HashMap::new();
        let mut next: Vec<Item> = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let rows = rows.below(&at.to_string());
            let row = match item {
                Value::Object(fields) => rows.own().zip(Some(fields)),
                _ => None,
            };
            let identity = match row {
                Some((row, _)) => KEYS.hash_one(row.scope_token.as_str()),
                None => hash_json(&(item, rows.moved_to(&[]).collect::<Vec<_>>())),
            };
            let nth = seen.entry(identity).or_default();
            let place = KEYS.hash_one((place, identity, *nth));
            *nth += 1;
            let met = match row {
                Some((_, fields)) => self.object(fields, nested, rows, place, at, had.is_some()),
                None => self.was(place, at).map(|was| (was, None)),
            };
            if had.is_none() {
                continue;
            }
            match (met, next.last_mut()) {
                (Some((was, None)), Some(Item::Same(from, count))) if *from + *count == was => {
                    *count += 1;
                }
                (Some((was, None)), _) => next.push(Item::Same(was, 1)),
                (Some((was, Some(change))), _) => next.push(Item::Changed(was, change)),
                (None, _) => next.push(Item::New(rows.whole(item))),
            }
        }
        match had {
            None => known.then(|| rows.whole(value)),
            Some(length) if next == [Item::Same(0, length)] => None,
            Some(_) => Some(Change::Items { items: next }),
        }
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
            let mut next = async_graphql::indexmap::IndexMap::with_capacity(old.len());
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
/// none of `last`, or it says anything besides what changed: the reader has to
/// subscribe again, and the first frame of a subscription is complete.
pub fn follow(
    last: Option<&serde_json::Value>,
    frame: serde_json::Value,
) -> Option<serde_json::Value> {
    let envelope = |frame: &serde_json::Value| -> Option<DistributedEnvelopeV1> {
        serde_json::from_value(frame.get("extensions")?.get("distributed")?.clone()).ok()
    };
    let last = last.and_then(|last| Some((last, envelope(last)?)));
    let live = last
        .as_ref()
        .and_then(|(_, envelope)| envelope.live.as_ref());
    let expected = live.and_then(|live| live.frame).unwrap_or(0) + 1;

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
    if !bare || protocol_version != DISTRIBUTED_CLIENT_PROTOCOL_VERSION {
        return None;
    }
    let (last, mut envelope) = last.filter(|_| difference.frame == expected)?;
    let (snapshot, live) = (envelope.snapshot.as_mut()?, envelope.live.as_mut()?);

    // A subscription has one root field.
    let (root, value) = last["data"].as_object()?.iter().next()?;
    let value = Value::from_json(value.clone()).ok()?;
    let mut records = difference.records;
    let rows = Rows {
        records: &by_path(&snapshot.records),
        depth: 1,
    };
    let mut path = vec![root.clone()];
    let change = difference.change.as_ref();
    let value = apply(change, &value, rows, &mut path, &mut records)?;

    // Nothing follows a frame that was not counted.
    live.frame.replace(difference.frame)?;
    live.reset = !snapshot.indexes_comparable;
    live.cursors = difference
        .indexes
        .iter()
        .filter_map(|index| index.resume.clone())
        .collect();
    snapshot.records = records;
    snapshot.indexes = difference.indexes;
    snapshot.observations = difference.observations;
    Some(serde_json::json!({
        "data": { root: value },
        "extensions": { "distributed": envelope },
    }))
}

#[cfg(test)]
mod tests;
