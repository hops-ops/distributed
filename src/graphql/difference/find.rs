//! The origin's side: what changed between two results.

use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasher;

use async_graphql::Response;
use async_graphql_value::{indexmap::IndexMap, ConstValue as Value, Name};

use super::{by_path, Change, Item, Rows};
use crate::graphql::compile::SelectionNode;
use crate::graphql::protocol::{
    DistributedDifference, DistributedEnvelopeV1, DistributedLiveMode, DistributedQuerySnapshot,
};
use crate::graphql::subscribe::{hash_json, KEYS};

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
pub(super) struct Nested(Vec<(Name, Nested)>);

impl Nested {
    pub(super) fn of(selection: &SelectionNode) -> Self {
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
/// is as unlikely as in the hash gate of `graphql::subscribe`: the hashes are
/// keyed, so nobody can look for such values.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Outline {
    /// Values and rows' revisions, sorted.
    pub(super) values: Box<[u64]>,
    /// The objects and lists that a change can go into, sorted: an object
    /// with its place in its list, a list with its length.
    pub(super) places: Box<[(u64, usize)]>,
}

/// What makes `value` of the result that `last` outlines, or `None` when it is
/// as it was or there is no last one; and the outline of `value`. A
/// [`Change::Whole`] means that the two have nothing in common, not even what
/// kind of evidence they carry: send a complete frame.
pub(super) fn difference(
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

impl Rows<'_> {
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
        fields: &IndexMap<Name, Value>,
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
