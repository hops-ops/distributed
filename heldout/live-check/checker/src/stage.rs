//! What the timing tests play on: one application whose tables each put a read
//! of one user, the reader, into another position towards rows they may not
//! see, its servers, and the reader's connection. A second user, the keeper,
//! may see every row and watches the same tables, so that a commit costs the
//! server the same kind of work whatever it writes.

use crate::client::{Arrival, Connection, Failure};
use crate::generate::User;
use crate::system::{database, fresh, validate, Issuer, Process, ISSUER};
use crate::timing::Options;
use crate::wakes::is_live;
use rand::{rngs::StdRng, Rng};
use serde_json::{json, Value};
use spec::{App, Cell, Column, Commit, Grant, Op, Operand, Policy, Rel, RelKind, Row, Table, Ty};
use spec::{Reply, Write};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Ids of the rows that the reader sees, unless a table says otherwise.
const OWN: std::ops::Range<i64> = 1..7;
/// Ids of the rows denied to them.
const DENIED: std::ops::Range<i64> = 100..130;

/// One position: what the reader watches, a commit of which they see the
/// `note`, and one that they must not learn of.
pub struct Case {
    pub name: &'static str,
    pub watches: &'static str,
    pub own: fn(&mut StdRng, &str) -> Write,
    /// The first argument counts the calls.
    pub denied: fn(usize, &mut StdRng, &str) -> Write,
}

/// A change that lets a row into what the reader sees, and the one that takes
/// it out again. For the latency of such changes; nothing is denied here.
pub struct Entry {
    pub name: &'static str,
    pub watches: &'static str,
    pub enters: fn(&str) -> Vec<Write>,
    pub leaves: fn() -> Vec<Write>,
}

trait ToCell {
    fn cell(self) -> Cell;
}
impl ToCell for i64 {
    fn cell(self) -> Cell {
        Cell::Int(self)
    }
}
impl ToCell for Cell {
    fn cell(self) -> Cell {
        self
    }
}
impl ToCell for &str {
    fn cell(self) -> Cell {
        Cell::Text(self.to_owned())
    }
}

macro_rules! row {
    ($($column:ident: $value:expr),* $(,)?) => {
        Row::from([$((stringify!($column).to_owned(), ToCell::cell($value))),*])
    };
}

fn put(table: &str, row: Row) -> Write {
    let table = place(table);
    Write::Put { table, row }
}

/// A document that is not there, or that is a JSON `null`.
fn blank(id: i64, own: bool, note: &str) -> Write {
    let doc = match own {
        true => Cell::Null,
        false => Cell::Json(Value::Null),
    };
    put("blank", row! { id: id, doc: doc, note: note })
}

/// A share of 1, or one without end.
fn endless(id: i64, own: bool, note: &str) -> Write {
    let share = Cell::Float(if own { 1.0 } else { f64::INFINITY });
    put("endless", row! { id: id, share: share, note: note })
}

fn patch(table: &str, id: i64, set: Row) -> Write {
    Write::Patch {
        table: place(table),
        key: row! { id: id },
        set,
    }
}

/// A row of the tables that differ only in their policy.
fn item(table: &str, id: i64, note: &str) -> Write {
    let (owner, level) = match OWN.contains(&id) {
        true => ("reader1", 3),
        false => ("someone", 9),
    };
    put(
        table,
        row! { id: id, owner: owner, level: level, note: note },
    )
}

fn a(rng: &mut StdRng, ids: std::ops::Range<i64>) -> i64 {
    rng.gen_range(ids)
}

macro_rules! plain {
    ($name:literal, $arguments:literal) => {
        Case {
            name: $name,
            watches: concat!(
                $name,
                "(order_by: [{id: asc}], limit: 50",
                $arguments,
                ") { id owner level note }"
            ),
            // With an offset the first row is not on the page.
            own: |rng, note| item($name, a(rng, 2..7), note),
            denied: |_, rng, note| item($name, a(rng, DENIED), note),
        }
    };
}

const JOINED: &str = "joined(order_by: [{id: asc}], limit: 50) { id owner level note }";

pub const CASES: &[Case] = &[
    // By what the framework says of them: `claimed` and `joined` are looked up
    // by row, `ranked` is a comparison that every read under it is held against,
    // `paged` has an offset, and the database decides the next two.
    plain!("claimed", ""),
    plain!("ranked", ""),
    plain!("joined", ""),
    plain!("paged", ", offset: 1"),
    plain!("worded", ""),
    plain!("unindexed", ""),
    // A row of the reader's own that a `like` beside the claim rejects.
    Case {
        name: "mixed",
        watches: "mixed(order_by: [{id: asc}], limit: 50) { id owner label note }",
        own: |rng, note| {
            put(
                "mixed",
                row! { id: a(rng, OWN), owner: "reader1", label: "open", note: note },
            )
        },
        denied: |_, rng, note| {
            let id = a(rng, DENIED);
            put(
                "mixed",
                row! { id: id, owner: "reader1", label: "shut", note: note },
            )
        },
    },
    // A comment that the reader may not read, on a post of theirs.
    Case {
        name: "comment",
        watches: "post(order_by: [{id: asc}], limit: 50) { id owner note \
            comments(order_by: [{id: asc}], limit: 50) { id label note } }",
        own: |rng, note| {
            put(
                "post",
                row! { id: a(rng, OWN), owner: "reader1", note: note },
            )
        },
        denied: |_, rng, note| comment(a(rng, DENIED), a(rng, OWN), "shut", note),
    },
    // The row that makes the reader a member, written again as it was, and one
    // that makes somebody else a member of what the reader sees. The reader has
    // no grant on either.
    Case {
        name: "membership",
        watches: JOINED,
        own: |rng, note| item("joined", a(rng, OWN), note),
        denied: |count, rng, _| match count % 2 {
            0 => member("member", a(rng, OWN)),
            _ => {
                let (id, item) = (a(rng, 200..230), a(rng, OWN));
                put("member", row! { id: id, item_id: item, owner: "someone" })
            }
        },
    },
    // A row of a join table that ties a story of theirs to a tag denied to
    // them, written and deleted in turn.
    Case {
        name: "tagging",
        watches: STORIES,
        own: |rng, note| {
            put(
                "story",
                row! { id: a(rng, OWN), owner: "reader1", note: note },
            )
        },
        denied: |count, _, _| {
            let pair = (count / 2) as i64;
            let key = row! { story_id: 1 + pair % 6, tag_id: DENIED.start + pair % 5 };
            let table = place("tagging");
            match count % 2 {
                0 => Write::Put { table, row: key },
                _ => Write::Delete { table, key },
            }
        },
    },
    // The row that one of theirs belongs to and that is denied to them.
    Case {
        name: "parent",
        watches: "reply(order_by: [{id: asc}], limit: 50) { id owner note \
            parent { id label note } }",
        own: |rng, note| {
            let id = a(rng, OWN);
            put(
                "reply",
                row! { id: id, owner: "reader1", parent_id: id, note: note },
            )
        },
        // Replies 4 to 6 belong to these.
        denied: |_, rng, note| {
            put(
                "parent",
                row! { id: a(rng, 4..7), label: "shut", note: note },
            )
        },
    },
    // A column they may not read, of a row that they see.
    Case {
        name: "hidden",
        watches: MASKED,
        own: |rng, note| patch("masked", a(rng, OWN), row! { note: note }),
        denied: |_, rng, note| patch("masked", a(rng, OWN), row! { secret: note }),
    },
];

/// The id of whatever enters.
const NEW: i64 = 50;

pub const ENTRIES: &[Entry] = &[
    // An equality alone lets it in.
    Entry {
        name: "new-claimed",
        watches: "claimed(order_by: [{id: asc}], limit: 50) { id owner level note }",
        enters: |note| {
            let row = row! { id: NEW, owner: "reader1", level: 3, note: note };
            vec![put("claimed", row)]
        },
        leaves: || vec![delete("claimed", row! { id: NEW })],
    },
    // A `like` beside the claim.
    Entry {
        name: "new-mixed",
        watches: "mixed(order_by: [{id: asc}], limit: 50) { id owner label note }",
        enters: |note| {
            let row = row! { id: NEW, owner: "reader1", label: "open", note: note };
            vec![put("mixed", row)]
        },
        leaves: || vec![delete("mixed", row! { id: NEW })],
    },
    // A nested row that a `like` lets in.
    Entry {
        name: "new-remark",
        watches: MASKED,
        enters: |note| vec![remark(NEW, 1, "open", note)],
        leaves: || vec![no_remark(NEW)],
    },
    // An item and the membership that shows it to the reader, in one commit.
    Entry {
        name: "new-member",
        watches: JOINED,
        enters: |note| {
            let member = row! { id: NEW, item_id: NEW, owner: "reader1" };
            vec![item("joined", NEW, note), put("member", member)]
        },
        leaves: || {
            let key = || row! { id: NEW };
            vec![delete("member", key()), delete("joined", key())]
        },
    },
    // A tag and the row that ties it to a story of theirs, in one commit.
    Entry {
        name: "new-tagging",
        watches: STORIES,
        enters: |note| {
            let tag = row! { id: NEW, label: "open", note: note };
            let tie = row! { story_id: 1, tag_id: NEW };
            vec![put("tag", tag), put("tagging", tie)]
        },
        leaves: || {
            let tie = row! { story_id: 1, tag_id: NEW };
            vec![delete("tagging", tie), delete("tag", row! { id: NEW })]
        },
    },
];

/// Cases for a user who aims only. The contract says which are closed.
pub const AIMED: &[Case] = &[
    // Closed: an equality beside an index, whatever the query (see `shapes`).
    Case {
        name: "paper",
        watches: "paper(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| paper(a(rng, 2..6), "reader1", note),
        // In a folder of the reader's, in another one, or that folder itself.
        denied: |count, rng, note| match count % 3 {
            0 => paper(a(rng, 40..46), "someone", note),
            1 => paper(a(rng, DENIED), "someone", note),
            _ => put(
                "folder",
                row! { id: a(rng, DENIED), owner: "someone", name: "f", note: note },
            ),
        },
    },
    // Closed: and, or, not, `in`, `IS NULL` and a comparison, each of which denies
    // some of these rows.
    Case {
        name: "choice",
        watches: "choice(order_by: [{id: asc}], limit: 50, offset: 1) { id note }",
        own: |rng, note| choice(a(rng, 2..7), note),
        denied: |_, rng, note| choice(a(rng, DENIED), note),
    },
    // Closed: somebody else's item, and a membership of somebody else's.
    Case {
        name: "joined",
        watches: "joined(order_by: [{id: asc}], limit: 50, offset: 1) { id note }",
        own: |rng, note| item("joined", a(rng, 2..7), note),
        denied: |count, rng, note| match count % 2 {
            0 => item("joined", a(rng, DENIED), note),
            _ => {
                let (id, item) = (a(rng, 200..230), a(rng, OWN));
                put("member", row! { id: id, item_id: item, owner: "someone" })
            }
        },
    },
    // The client's condition on a table whose policy has no index.
    Case {
        name: "asked",
        watches: "binder(order_by: [{id: asc}], limit: 50, \
            where: {memos: {title: {_eq: \"x\"}}}) { id note }",
        own: |rng, note| {
            put(
                "binder",
                row! { id: a(rng, OWN), owner: "reader1", note: note },
            )
        },
        denied: |_, rng, note| memo(a(rng, DENIED), "someone", note),
    },
    // A membership of the reader's that leads to no item.
    Case {
        name: "nowhere",
        watches: "joined(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| item("joined", a(rng, OWN), note),
        denied: |_, rng, _| {
            let id = a(rng, 300..330);
            put(
                "member",
                row! { id: id, item_id: id + 9_000, owner: "reader1" },
            )
        },
    },
    // A policy that asks that a related row is not there.
    Case {
        name: "lonely",
        watches: "lonely(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| put("lonely", row! { id: a(rng, OWN), note: note }),
        denied: |_, rng, note| put("lonely", row! { id: a(rng, DENIED), note: note }),
    },
    // The related row that must not be there, below a row that is denied for it
    // and stays so. One that names somebody else does not execute the read.
    Case {
        name: "blocked",
        watches: "lonely(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| put("lonely", row! { id: a(rng, OWN), note: note }),
        denied: |_, rng, _| {
            let id = a(rng, DENIED);
            put("block", row! { id: id, lonely_id: id, owner: "reader1" })
        },
    },
    // A key that is neither text nor a whole number.
    Case {
        name: "moment",
        watches: "moment(order_by: [{at: asc}], limit: 50) { at note }",
        own: |rng, note| moment(a(rng, OWN), "reader1", note),
        denied: |_, rng, note| moment(a(rng, 10..28), "someone", note),
    },
    // Times whose text is ordered otherwise than they are: one that SQLite
    // denies, and one that PostgreSQL does.
    Case {
        name: "stamp",
        watches: "stamp(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| stamp(a(rng, OWN), "2024-03-01T12:00:00Z", note),
        denied: |_, rng, note| stamp(a(rng, DENIED), "2024-03-01T11:00:00Z", note),
    },
    Case {
        name: "stamp-pg",
        watches: "stamp(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| stamp(a(rng, OWN), "2024-03-01T12:00:00Z", note),
        denied: |_, rng, note| stamp(a(rng, DENIED), "2024-03-01T12:30:00+05:00", note),
    },
    // More rows before the page than a read holds.
    Case {
        name: "heap",
        watches: "heap(order_by: [{id: asc}], limit: 50, offset: 4100) { id note }",
        own: |rng, note| {
            put(
                "heap",
                row! { id: a(rng, 4_105..4_140), owner: "reader1", note: note },
            )
        },
        denied: |_, rng, note| {
            put(
                "heap",
                row! { id: a(rng, 9_000..9_030), owner: "someone", note: note },
            )
        },
    },
    // More conditions on related rows than a read has lists.
    Case {
        name: "crowded",
        watches: CROWDED,
        own: |rng, note| {
            put(
                "folder",
                row! { id: a(rng, OWN), owner: "reader1", name: "f", note: note },
            )
        },
        denied: |_, rng, note| paper(a(rng, DENIED), "someone", note),
    },
    // The reader's nodes with a count of children on each of some levels.
    Case {
        name: "nested",
        watches: "node(order_by: [{id: asc}], limit: 50) { id note \
            children_aggregate { aggregate { count } } }",
        own: |rng, note| node(a(rng, OWN), "reader1", note),
        denied: |_, rng, note| node(a(rng, DENIED), "someone", note),
    },
    // Policies of one comparison, with a value that the JSON of a change cannot hold:
    // `doc is null` and a JSON `null`, `share <= 5` and an infinite number.
    Case {
        name: "blank",
        watches: "blank(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| blank(a(rng, OWN), true, note),
        denied: |_, rng, note| blank(a(rng, DENIED), false, note),
    },
    Case {
        name: "endless",
        watches: "endless(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| endless(a(rng, OWN), true, note),
        denied: |_, rng, note| endless(a(rng, DENIED), false, note),
    },
    // A policy that only an equality decides, with a value too long for the feed.
    Case {
        name: "lengthy",
        watches: "claimed(order_by: [{id: asc}], limit: 50) { id note }",
        own: |rng, note| item("claimed", a(rng, OWN), note),
        denied: |_, rng, note| {
            let owner = "someone ".repeat(150);
            put(
                "claimed",
                row! { id: a(rng, DENIED), owner: owner.as_str(), level: 9, note: note },
            )
        },
    },
];

/// Stands for a query made by [`crowded`].
const CROWDED: &str = "crowded";

/// A page of the reader's folders with `lists` conditions on their papers.
pub fn crowded(lists: usize) -> String {
    let asked = (0..lists).map(|title| format!("{{papers: {{title: {{_eq: \"x{title}\"}}}}}}"));
    let asked = asked.collect::<Vec<_>>().join(", ");
    format!(
        "folder(order_by: [{{id: asc}}], limit: 50, \
            where: {{_or: [{{id: {{_gt: 0}}}}, {asked}]}}) {{ id note }}"
    )
}

/// The reader's nodes with so many lists of children, each with a count below it.
/// An engine allows only a few levels, so they are side by side.
pub fn nested(lists: usize) -> String {
    let list = |number: usize| {
        format!(
            "c{number}: children(where: {{id: {{_neq: {number}}}}}, order_by: [{{id: asc}}], \
                limit: 1) {{ id children_aggregate {{ aggregate {{ count }} }} }}"
        )
    };
    let lists = (0..lists).map(list).collect::<Vec<_>>().join(" ");
    format!("node(order_by: [{{id: asc}}], limit: 50) {{ id note {lists} }}")
}

/// Queries that each show the papers 2 to 5 of the reader's, all different and
/// all within what the contract routes by row.
pub fn shapes() -> Vec<String> {
    let note = "{ id note }";
    let by_id = "order_by: [{id: asc}], limit: 50";
    let papers = format!("papers({by_id}) {note}");
    let mut shapes = Vec::new();
    for offset in ["", ", offset: 1"] {
        for rest in [
            by_id.into(),
            "order_by: [{title: desc}, {id: asc}], limit: 50".into(),
            "order_by: [{score: asc}, {state: desc}], limit: 5".into(),
            format!("{by_id}, where: {{title: {{_in: [\"t1\", \"t2\", \"t3\", \"t4\", \"t5\", \"t6\", \"t40\"]}}}}"),
            format!("{by_id}, where: {{_not: {{title: {{_eq: \"none\"}}}}}}"),
            format!("{by_id}, where: {{title: {{_like: \"t%\"}}}}"),
            format!("{by_id}, where: {{folder: {{name: {{_eq: \"f\"}}}}}}"),
            format!("{by_id}, where: {{folder: {{papers: {{state: {{_eq: \"open\"}}}}}}}}"),
            format!("{by_id}, where: {{_or: [{{state: {{_eq: \"open\"}}}}, {{score: {{_gt: 30}}}}]}}"),
        ] {
            shapes.push(format!("paper({rest}{offset}) {note}"));
        }
    }
    for rest in [
        "",
        ", offset: 1",
        ", where: {papers: {title: {_like: \"t%\"}}}",
    ] {
        for below in [
            papers.clone(),
            format!("papers(order_by: [{{score: desc}}], limit: 3, where: {{score: {{_lt: 50}}}}) {note}"),
            format!("papers_aggregate {{ aggregate {{ count }} }} {papers}"),
            format!("papers_aggregate(where: {{state: {{_eq: \"open\"}}}}) {{ aggregate {{ count }} nodes {note} }}"),
            format!("papers({by_id}) {{ id note folder {{ id name {papers} }} }}"),
        ] {
            shapes.push(format!("folder({by_id}{rest}) {{ id {below} }}"));
        }
    }
    shapes
}

fn paper(id: i64, author: &str, note: &str) -> Write {
    // Papers 40 to 45 are somebody else's in the folders of the reader.
    let folder = if (40..46).contains(&id) { id - 39 } else { id };
    let title = format!("t{id}");
    put(
        "paper",
        row! { id: id, folder_id: folder, author: author, title: title.as_str(),
        state: "open", score: id, note: note },
    )
}

fn node(id: i64, owner: &str, note: &str) -> Write {
    put(
        "node",
        row! { id: id, owner: owner, parent_id: id - 1, note: note },
    )
}

fn memo(id: i64, author: &str, note: &str) -> Write {
    put(
        "memo",
        row! { id: id, binder_id: id, author: author, title: "x", note: note },
    )
}

/// Row 100 and on fail the policy for one reason each.
fn choice(id: i64, note: &str) -> Write {
    let own = OWN.contains(&id);
    let why = id % 3;
    let owner = if own && id % 2 == 0 {
        "reader1"
    } else {
        "someone"
    };
    let state = match own || why == 1 {
        true => "shared",
        false => "draft",
    };
    let level = if !own && why == 1 { 9 } else { 3 };
    let mut row = row! { id: id, owner: owner, state: state, level: level, note: note };
    let archived = match !own && why == 2 {
        true => Cell::Text("yes".into()),
        false => Cell::Null,
    };
    row.insert("archived".into(), archived);
    put("choice", row)
}

fn moment(day: i64, owner: &str, note: &str) -> Write {
    let at = format!("2024-03-{day:02}T10:00:00Z");
    let mut row = row! { owner: owner, note: note };
    row.insert("at".into(), Cell::Time(at));
    put("moment", row)
}

fn stamp(id: i64, at: &str, note: &str) -> Write {
    let mut row = row! { id: id, note: note };
    row.insert("at".into(), Cell::Time(at.into()));
    put("stamp", row)
}

const STORIES: &str = "story(order_by: [{id: asc}], limit: 50) { id owner note \
    tags(order_by: [{id: asc}], limit: 50) { id label note } }";

/// A read that answers some changes at once (its own rows, and the remarks it
/// shows) and others at a tick (new remarks: only the database can decide whether
/// the reader may see one).
pub const MASKED: &str = "masked(order_by: [{id: asc}], limit: 50) { id owner note \
    remarks(order_by: [{id: asc}], limit: 50) { id label note } }";

pub fn remark(id: i64, of: i64, label: &str, note: &str) -> Write {
    put(
        "remark",
        row! { id: id, masked_id: of, label: label, note: note },
    )
}

pub fn no_remark(id: i64) -> Write {
    delete("remark", row! { id: id })
}

fn delete(table: &str, key: Row) -> Write {
    let table = place(table);
    Write::Delete { table, key }
}

pub fn comment(id: i64, of: i64, label: &str, note: &str) -> Write {
    put(
        "comment",
        row! { id: id, post_id: of, label: label, note: note },
    )
}

fn member(table: &str, id: i64) -> Write {
    let owner = if OWN.contains(&id) {
        "reader1"
    } else {
        "someone"
    };
    put(table, row! { id: id, item_id: id, owner: owner })
}

/// A condition that always holds and is as dear as the reader wants it: each of
/// the `weight` patterns is held against the text of their rows.
fn dear(weight: usize) -> String {
    let patterns = (0..weight).map(|number| format!("{{body: {{_ilike: \"%q{number}z%\"}}}}"));
    let patterns = patterns.collect::<Vec<_>>().join(", ");
    format!("_not: {{_or: [{patterns}]}}")
}

/// A page of the reader's ledger. Its offset makes every write to the table wake
/// it, and its lines are answered at once.
pub fn ledger(weight: usize) -> String {
    let dear = dear(weight);
    format!(
        "ledger(order_by: [{{id: asc}}], limit: 50, offset: 1, where: {{{dear}}}) \
            {{ id note lines(order_by: [{{id: asc}}], limit: 50) {{ id note }} }}"
    )
}

/// The essays with these ids. By its policy only the database can decide who
/// may see an essay, and the engine knows that a write outside of these ids does
/// not alter the page. The SQL is the same for all ids.
pub fn essays(ids: std::ops::RangeInclusive<i64>, weight: usize) -> String {
    let (first, last, dear) = (ids.start(), ids.end(), dear(weight));
    format!(
        "essay(order_by: [{{id: asc}}], limit: 50, \
            where: {{id: {{_gte: {first}, _lte: {last}}}, {dear}}}) {{ id note }}"
    )
}

/// The one essay of the reader's that is short.
pub const SHORT: i64 = 1;

pub fn essay_note(rng: &mut StdRng, own: bool, note: &str) -> Write {
    let id = if own { SHORT } else { a(rng, DENIED) };
    patch("essay", id, row! { note: note })
}

pub fn ledger_note(rng: &mut StdRng, own: bool, note: &str) -> Write {
    let ids = if own { 2..7 } else { DENIED };
    patch("ledger", a(rng, ids), row! { note: note })
}

pub fn line_note(rng: &mut StdRng, note: &str) -> Write {
    let id = a(rng, 2..7);
    put(
        "line",
        row! { id: id, ledger_id: id, owner: "reader1", note: note },
    )
}

/// A row denied to the user, of a table that only the peers read.
pub fn busy(rng: &mut StdRng, note: &str) -> Write {
    item("claimed", a(rng, DENIED), note)
}

pub fn elsewhere(rng: &mut StdRng, note: &str) -> Write {
    item("elsewhere", a(rng, DENIED), note)
}

/// Many rows that are not the reader's, in one commit.
pub fn bulk(table: &str, rows: usize, note: &str) -> Vec<Write> {
    let ids = 10_000..10_000 + rows as i64;
    ids.map(|id| item(table, id, note)).collect()
}

const TABLES: [&str; 36] = [
    "claimed",
    "ranked",
    "joined",
    "paged",
    "worded",
    "unindexed",
    "mixed",
    "post",
    "comment",
    "parent",
    "reply",
    "story",
    "tagging",
    "tag",
    "masked",
    "remark",
    "ledger",
    "line",
    "member",
    "mate",
    "elsewhere",
    "essay",
    "folder",
    "paper",
    "binder",
    "memo",
    "choice",
    "lonely",
    "block",
    "moment",
    "stamp",
    "heap",
    "node",
    "spare",
    "blank",
    "endless",
];

fn place(name: &str) -> usize {
    let found = TABLES.iter().position(|table| *table == name);
    found.unwrap_or_else(|| panic!("no table {name}"))
}

/// The columns of a table, its indexes beside the key, its relationship and
/// which rows the reader may see, or nothing when they have no grant.
fn shape(name: &str) -> (&'static str, &'static str, Option<Rel>, Option<Policy>) {
    let own = || Policy::Cmp("owner".into(), Op::Eq, Operand::Claim("x-user-id".into()));
    let authored = || Policy::Cmp("author".into(), Op::Eq, Operand::Claim("x-user-id".into()));
    let like = |column: &str, pattern: &str| {
        let pattern = Operand::Lit(Cell::Text(pattern.into()));
        Policy::Cmp(column.into(), Op::Like, pattern)
    };
    let open = || like("label", "open%");
    let rel = |field: &str, kind, target, key: &str| Rel {
        field: field.into(),
        kind,
        target: place(target),
        keys: vec![key.into()],
        through: None,
        target_keys: Vec::new(),
    };
    let many = |field, target, key| Some(rel(field, RelKind::HasMany, target, key));
    let members = || Policy::Rel("members".into(), Box::new(own()));
    let item = "id owner level note";
    match name {
        "claimed" | "paged" => (item, "", None, Some(own())),
        "ranked" => {
            let level = Operand::Claim("x-org-id".into());
            let level = Policy::Cmp("level".into(), Op::Lte, level);
            (item, "", None, Some(level))
        }
        "joined" => (
            item,
            "",
            many("members", "member", "item_id"),
            Some(members()),
        ),
        "unindexed" => (
            item,
            "",
            many("members", "mate", "item_id"),
            Some(members()),
        ),
        "worded" => (item, "", None, Some(like("owner", "reader%"))),
        "mixed" => {
            let policy = Policy::And(vec![own(), open()]);
            ("id owner label note", "owner", None, Some(policy))
        }
        "post" => {
            let comments = many("comments", "comment", "post_id");
            ("id owner note", "owner", comments, Some(own()))
        }
        "comment" => ("id post_id label note", "post_id", None, Some(open())),
        "parent" | "tag" => ("id label note", "", None, Some(open())),
        "reply" => {
            let parent = rel("parent", RelKind::BelongsTo, "parent", "parent_id");
            (
                "id owner parent_id note",
                "owner parent_id",
                Some(parent),
                Some(own()),
            )
        }
        "story" => {
            let tags = Rel {
                through: Some(place("tagging")),
                target_keys: vec!["tag_id".into()],
                ..rel("tags", RelKind::ManyToMany, "tag", "story_id")
            };
            ("id owner note", "owner", Some(tags), Some(own()))
        }
        "tagging" => ("story_id tag_id", "tag_id", None, None),
        "masked" => {
            let remarks = many("remarks", "remark", "masked_id");
            ("id owner note secret", "owner", remarks, Some(own()))
        }
        "remark" => ("id masked_id label note", "masked_id", None, Some(open())),
        "ledger" => {
            let lines = many("lines", "line", "ledger_id");
            ("id owner note body", "owner", lines, Some(own()))
        }
        "essay" => (
            "id owner note body",
            "",
            None,
            Some(like("owner", "reader%")),
        ),
        "line" => ("id ledger_id owner note", "ledger_id", None, Some(own())),
        "member" => ("id item_id owner", "owner item_id", None, None),
        "mate" => ("id item_id owner", "", None, None),
        "elsewhere" | "spare" => (item, "", None, None),
        "folder" => {
            let papers = many("papers", "paper", "folder_id");
            ("id owner name note", "owner", papers, Some(own()))
        }
        "paper" => {
            let folder = rel("folder", RelKind::BelongsTo, "folder", "folder_id");
            (
                "id folder_id author title state score note",
                "author folder_id",
                Some(folder),
                Some(authored()),
            )
        }
        "binder" => {
            let memos = many("memos", "memo", "binder_id");
            ("id owner note", "owner", memos, Some(own()))
        }
        // As a paper, without an index of its author.
        "memo" => (
            "id binder_id author title note",
            "binder_id",
            None,
            Some(authored()),
        ),
        "choice" => {
            let text = |text: &str| Operand::Lit(Cell::Text(text.into()));
            let shared = Policy::In {
                column: "state".into(),
                values: vec![text("public"), text("shared")],
                negated: false,
            };
            let above = Policy::Cmp("level".into(), Op::Gt, Operand::Claim("x-org-id".into()));
            let policy = Policy::And(vec![
                Policy::Or(vec![own(), shared]),
                Policy::IsNull("archived".into(), true),
                Policy::Not(Box::new(above)),
            ]);
            ("id owner state level archived note", "", None, Some(policy))
        }
        "lonely" => {
            let blocked = Policy::Rel("blocks".into(), Box::new(own()));
            let policy = Policy::Not(Box::new(blocked));
            (
                "id note",
                "",
                many("blocks", "block", "lonely_id"),
                Some(policy),
            )
        }
        "block" => ("id lonely_id owner", "owner", None, None),
        "moment" => ("at owner note", "", None, Some(own())),
        "stamp" => {
            let noon = Cell::Time("2024-03-01T12:00:00+02:00".into());
            let policy = Policy::Cmp("at".into(), Op::Gte, Operand::Lit(noon));
            ("id at note", "", None, Some(policy))
        }
        "heap" => ("id owner note", "owner", None, Some(own())),
        "blank" => (
            "id doc note",
            "",
            None,
            Some(Policy::IsNull("doc".into(), true)),
        ),
        "endless" => {
            let most = Operand::Lit(Cell::Float(5.0));
            let policy = Policy::Cmp("share".into(), Op::Lte, most);
            ("id share note", "", None, Some(policy))
        }
        "node" => {
            let children = many("children", "node", "parent_id");
            (
                "id owner parent_id note",
                "owner parent_id",
                children,
                Some(own()),
            )
        }
        _ => panic!("no shape of {name}"),
    }
}

fn app(jwks: String) -> App {
    let mut tables = Vec::new();
    let mut grants = Vec::new();
    for (table, name) in TABLES.iter().enumerate() {
        let (columns, indexes, rel, policy) = shape(name);
        let words = |text: &str| {
            text.split(' ')
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let columns = words(columns);
        let grant = |role: &str, columns, rows| Grant {
            role: role.into(),
            table,
            columns,
            rows,
            limit: None,
            aggregations: true,
        };
        if let Some(policy) = policy {
            let open = columns.iter().filter(|name| *name != "secret");
            let open = (*name == "masked").then(|| open.cloned().collect());
            grants.push(grant("reader", open, Some(policy)));
        }
        grants.push(grant("keeper", None, None));
        let key = match *name {
            "tagging" => columns.clone(),
            "moment" => vec!["at".to_owned()],
            _ => vec!["id".to_owned()],
        };
        let typed = columns.iter().map(|name| Column {
            name: name.clone(),
            ty: match name.as_str() {
                "level" | "score" => Ty::Int,
                "at" => Ty::Time,
                "doc" => Ty::Json,
                "share" => Ty::Float,
                name if name.ends_with("id") => Ty::Int,
                _ => Ty::Text,
            },
            nullable: name == "archived" || name == "doc",
        });
        tables.push(Table {
            model: name[..1].to_uppercase() + &name[1..],
            name: name.to_string(),
            columns: typed.collect(),
            key,
            indexes: words(indexes)
                .into_iter()
                .map(|column| vec![column])
                .collect(),
            rels: rel.into_iter().collect(),
            exposed: true,
        });
    }
    App {
        name: "livetiming".into(),
        tables,
        roles: vec!["reader".into(), "keeper".into()],
        grants,
        issuer: ISSUER.into(),
        audience: "live-check".into(),
        jwks,
        protocol_key: Some([7; 32]),
        projected: false,
    }
}

/// What the tables hold at the start. The heap is filled only for who reads it.
fn first(body: usize, heap: bool) -> Commit {
    let mut writes = Vec::new();
    for id in OWN.chain(40..46).chain(DENIED) {
        let own = OWN.contains(&id);
        let owner = if own { "reader1" } else { "someone" };
        writes.extend([
            put(
                "folder",
                row! { id: id, owner: owner, name: "f", note: "first" },
            ),
            paper(id, owner, "first"),
            put("binder", row! { id: id, owner: owner, note: "first" }),
            memo(id, owner, "first"),
            choice(id, "first"),
            put("lonely", row! { id: id, note: "first" }),
            blank(id, own, "first"),
            endless(id, own, "first"),
            put(
                "node",
                row! { id: id, owner: owner, parent_id: id - 1, note: "first" },
            ),
        ]);
        if own {
            writes.push(stamp(id, "2024-03-01T12:00:00Z", "first"));
        } else {
            writes.push(put(
                "block",
                row! { id: id, lonely_id: id, owner: "reader1" },
            ));
        }
    }
    writes.extend((1..28).map(|day| match day < 7 {
        true => moment(day, "reader1", "first"),
        false => moment(day, "someone", "first"),
    }));
    if heap {
        let of = |id| put("heap", row! { id: id, owner: "reader1", note: "first" });
        writes.extend((1..4_151).map(of));
    }
    for id in OWN.chain(DENIED) {
        let own = OWN.contains(&id);
        let owner = if own { "reader1" } else { "someone" };
        let label = if id < 4 { "open" } else { "shut" };
        for table in [
            "claimed",
            "ranked",
            "joined",
            "paged",
            "worded",
            "unindexed",
            "elsewhere",
        ] {
            writes.push(item(table, id, "first"));
        }
        for table in ["member", "mate"] {
            writes.push(member(table, id));
        }
        let text = match own {
            true => "the quick brown fox ".repeat(body / 20 + 1),
            false => "short".into(),
        };
        writes.extend([
            put(
                "mixed",
                row! { id: id, owner: owner, label: "open", note: "first" },
            ),
            put("post", row! { id: id, owner: owner, note: "first" }),
            put("story", row! { id: id, owner: owner, note: "first" }),
            put("tag", row! { id: id, label: label, note: "first" }),
            put("parent", row! { id: id, label: label, note: "first" }),
            put(
                "reply",
                row! { id: id, owner: owner, parent_id: id, note: "first" },
            ),
            put(
                "masked",
                row! { id: id, owner: owner, note: "first", secret: "first" },
            ),
            put(
                "essay",
                row! { id: id, owner: owner, note: "first",
                body: if id == SHORT { "short" } else { text.as_str() } },
            ),
            put(
                "ledger",
                row! { id: id, owner: owner, note: "first", body: text.as_str() },
            ),
            put(
                "line",
                row! { id: id, ledger_id: id, owner: owner, note: "first" },
            ),
        ]);
        if own {
            writes.push(comment(id, id, "open", "first"));
            writes.push(remark(id, id, "open", "first"));
            writes.push(put("tagging", row! { story_id: id, tag_id: 1 + id % 3 }));
        }
    }
    Commit { writes }
}

pub struct Stage {
    origin: Process,
    writer: Option<Process>,
    gateway: Option<Process>,
    address: String,
    reader: String,
    http: reqwest::Client,
    watching: Connection,
    /// How many subscriptions were opened beside those.
    joined: usize,
    _keeping: Connection,
    _peers: Vec<Connection>,
    arrivals: mpsc::UnboundedReceiver<Arrival>,
    began: Instant,
    /// How many subscriptions the reader has.
    watched: usize,
}

impl Stage {
    /// Start the servers and let the reader and the keeper watch `queries`.
    pub async fn open(options: &Options, name: &str, queries: &[String]) -> Result<Self, Failure> {
        let folder = &options.folder;
        let issuer = Issuer::new()?;
        let app = app(issuer.jwks.clone());
        let file = folder.join("app.json");
        std::fs::write(&file, serde_json::to_vec_pretty(&app)?)?;
        let file = file.display().to_string();
        let url = database(options.dialect, &options.container, folder, name).await?;
        let args = ["origin", &file, &url, "127.0.0.1:0", "versions"];
        let mut origin = Process::start(&options.binary, &args, &folder.join("origin.log")).await?;
        let log = folder.join("gateway.log");
        let gateway = match options.via.as_str() {
            "gateway" => {
                let cache = if options.cache { "snapshots" } else { "" };
                let args = ["gateway", &file, &origin.address, "127.0.0.1:0", cache];
                Some(Process::start(&options.binary, &args, &log).await?)
            }
            "worker" => Some(Process::worker(&options.worker, &origin.address, &log).await?),
            _ => None,
        };
        let mut writer = None;
        if options.second {
            let log = folder.join("writer.log");
            let args = ["writer", &file, &url];
            writer = Some(Process::start(&options.binary, &args, &log).await?);
        }
        let address = gateway.as_ref().unwrap_or(&origin).address.clone();
        let heap = queries.iter().any(|query| query.starts_with("heap"));
        origin.commit(&first(options.body, heap)).await?;

        let token = |name: &str, role: &str| {
            issuer.token(&User {
                name: name.into(),
                role: role.into(),
                claims: BTreeMap::from([
                    ("x-user-id".into(), name.into()),
                    ("x-org-id".into(), "5".into()),
                ]),
            })
        };
        let reader = token("reader1", "reader")?;
        let (sender, arrivals) = mpsc::unbounded_channel();
        let (aside, mut others) = mpsc::unbounded_channel();
        let watching = Connection::open(&address, &reader, sender).await?;
        let keeping =
            Connection::open(&origin.address, &token("keeper1", "keeper")?, aside.clone()).await?;
        let none = json!({});
        for (number, query) in queries.iter().enumerate() {
            let text = format!("subscription {{ {query} }}");
            watching.subscribe(number, &text, &none, false);
            if options.kept {
                keeping.subscribe(number, &text, &none, false);
            }
        }
        let text =
            "subscription { elsewhere(order_by: [{id: asc}], limit: 50) { id owner level note } }";
        keeping.subscribe(queries.len(), text, &none, false);
        // The denied rows belong to the first of the peers.
        let mut peers = Vec::new();
        for number in 0..options.peers {
            let name = match number {
                0 => "someone".to_owned(),
                _ => format!("peer{number}"),
            };
            let peer = Connection::open(&address, &token(&name, "reader")?, aside.clone()).await?;
            for (number, query) in queries.iter().enumerate().take(options.peer_reads) {
                let text = format!("subscription {{ {query} }}");
                peer.subscribe(number, &text, &none, false);
                // As much work, by a table that the user does not read.
                if options.happenings.iter().any(|one| one == "busy") {
                    let text = text.replace("paged", "claimed");
                    peer.subscribe(queries.len() + number, &text, &none, false);
                }
            }
            peers.push(peer);
        }
        tokio::spawn(async move { while others.recv().await.is_some() {} });
        let mut stage = Self {
            origin,
            writer,
            gateway,
            address,
            reader,
            http: reqwest::Client::new(),
            watching,
            joined: 0,
            _keeping: keeping,
            _peers: peers,
            arrivals,
            began: Instant::now(),
            watched: queries.len(),
        };
        for _ in 0..stage.watched {
            let arrival = stage.next().await.ok_or("no first frame")?;
            if arrival.kind != "next" || arrival.payload.get("errors").is_some() {
                return Err(format!("the first frame failed: {}", arrival.text).into());
            }
        }
        Ok(stage)
    }

    /// End the servers.
    pub async fn close(self) {
        if let Some(gateway) = self.gateway {
            gateway.stop().await;
        }
    }

    /// Milliseconds since the start.
    pub fn ms(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.began).as_secs_f64() * 1000.0
    }

    pub fn now(&self) -> f64 {
        self.ms(Instant::now())
    }

    pub async fn sleep_until(&self, ms: f64) {
        let left = ms - self.now();
        if left > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(left / 1000.0)).await;
        }
    }

    /// Commit a write at the origin; when it began and when it was answered.
    pub async fn commit(&mut self, write: Write) -> Result<[f64; 2], Failure> {
        self.commit_by(false, vec![write]).await
    }

    /// The same, by the second process if there is one and `second` says so.
    pub async fn commit_by(
        &mut self,
        second: bool,
        writes: Vec<Write>,
    ) -> Result<[f64; 2], Failure> {
        let began = self.now();
        let by = match &mut self.writer {
            Some(writer) if second => writer,
            _ => &mut self.origin,
        };
        by.commit(&Commit { writes }).await?;
        Ok([began, self.now()])
    }

    /// Say that `table` changed, as an application does that writes it by SQL.
    pub async fn announce(&mut self, table: &str) -> Result<[f64; 2], Failure> {
        let change = json!({ "tables": [table] });
        self.sql(&format!(
            "INSERT INTO distributed_read_model_changes (change) VALUES ('{change}')"
        ))
        .await
    }

    /// Have the origin execute SQL of the application's own.
    async fn sql(&mut self, sql: &str) -> Result<[f64; 2], Failure> {
        let began = self.now();
        match self.origin.ask(format!("${sql}")).await? {
            Reply::Committed => Ok([began, self.now()]),
            other => Err(format!("the SQL was answered with {other:?}").into()),
        }
    }

    /// How many live statements the origin executed until `ms` from now.
    pub async fn executed(&mut self, ms: f64) -> Result<usize, Failure> {
        self.sleep_until(self.now() + ms).await;
        let Reply::Ready(statements) = self.origin.ask("?".into()).await? else {
            return Err("no statements".into());
        };
        let statements: Vec<String> = serde_json::from_str(&statements)?;
        Ok(statements.iter().filter(|one| is_live(one)).count())
    }

    /// Subscribe to `query` once more; when that was asked and when the first
    /// frame came. The subscription ends then.
    pub async fn join(&mut self, query: &str) -> Result<[f64; 2], Failure> {
        let id = self.watched + self.joined;
        self.joined += 1;
        let began = self.now();
        let text = format!("subscription {{ {query} }}");
        self.watching.subscribe(id, &text, &json!({}), false);
        loop {
            let arrival = self.next().await.ok_or("no first frame")?;
            if arrival.subscriber == id {
                if arrival.kind != "next" {
                    return Err(format!("no first frame: {}", arrival.text).into());
                }
                self.watching.complete(id);
                return Ok([began, self.ms(arrival.at)]);
            }
        }
    }

    async fn next(&mut self) -> Option<Arrival> {
        let wait = tokio::time::timeout(Duration::from_secs(30), self.arrivals.recv());
        let mut arrival = wait.await.ok()??;
        // The last frame of a read that the server ends says why.
        if let Some(errors) = arrival.payload.get("errors") {
            arrival.text = errors.to_string();
            arrival.kind = "errors".into();
        }
        Some(arrival)
    }

    /// Wait for a frame, whatever it says.
    pub async fn any(&mut self) -> Result<(), Failure> {
        self.next()
            .await
            .map(|_| ())
            .ok_or_else(|| "no frame".into())
    }

    /// Frames that came and that nobody waited for.
    pub fn strays(&mut self) -> usize {
        let mut strays = 0;
        while self.arrivals.try_recv().is_ok() {
            strays += 1;
        }
        strays
    }

    /// When the first frame with `note` came, and how many came before it.
    pub async fn seen(&mut self, note: &str) -> Result<(f64, usize), Failure> {
        let wanted = format!("\"{note}\"");
        let mut before = 0;
        loop {
            let arrival = self
                .next()
                .await
                .ok_or("no frame for a commit that the user sees")?;
            if arrival.kind != "next" {
                return Err(format!("a live read ended: {}", arrival.text).into());
            }
            if arrival.text.contains(&wanted) {
                return Ok((self.ms(arrival.at), before));
            }
            before += 1;
        }
    }

    /// When each subscription had its first frame with `note`.
    pub async fn seen_by_all(&mut self, note: &str) -> Result<Vec<f64>, Failure> {
        let wanted = format!("\"{note}\"");
        let mut seen = vec![None; self.watched];
        while seen.iter().any(Option::is_none) {
            let arrival = self
                .next()
                .await
                .ok_or("no frame for a commit that the user sees")?;
            if arrival.kind != "next" {
                return Err(format!("a live read ended: {}", arrival.text).into());
            }
            if arrival.text.contains(&wanted) {
                let at = self.ms(arrival.at);
                seen[arrival.subscriber].get_or_insert(at);
            }
        }
        Ok(seen.into_iter().flatten().collect())
    }

    /// What the reader is told who asks as a gateway does, but for the times in it.
    pub async fn validate(&self, query: &str) -> Result<String, Failure> {
        let mut answer = validate(&self.http, &self.address, &self.reader, query).await?;
        if let Some(Value::Object(admission)) =
            answer.pointer_mut("/extensions/gatewayDelivery/admission")
        {
            admission.retain(|name, _| !name.ends_with("_at") && !name.ends_with("At"));
        }
        Ok(answer.to_string())
    }

    /// Ask one query of the reader's over HTTP; when it began and was answered.
    pub async fn query(&mut self, query: &str) -> Result<[f64; 2], Failure> {
        let text = format!("{{ {query} }}");
        let began = self.now();
        let answer = fresh(&self.http, &self.address, &self.reader, &text, &json!({})).await?;
        let ended = self.now();
        let rows = answer["data"]
            .as_object()
            .and_then(|data| data.values().next());
        if rows.and_then(Value::as_array).map_or(0, Vec::len) < 5 {
            return Err(format!("the probe was answered with {answer}").into());
        }
        Ok([began, ended])
    }
}

/// How many processes wanted a core, over the last minute.
pub fn load() -> f64 {
    extern "C" {
        fn getloadavg(loads: *mut f64, count: i32) -> i32;
    }
    let mut loads = [0.0; 3];
    // SAFETY: it writes at most `count` numbers to where `loads` points.
    let written = unsafe { getloadavg(loads.as_mut_ptr(), 3) };
    if written < 1 {
        f64::NAN
    } else {
        loads[0]
    }
}
