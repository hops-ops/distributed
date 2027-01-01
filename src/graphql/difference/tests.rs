use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use serde_json::{json, Value as Json};

use super::find::{difference, Nested};
use super::*;
use crate::graphql::compile::SelectionNode;
use crate::graphql::protocol::{
    DistributedDifference, DistributedIndexRevision, DistributedLiveCursor,
    DistributedProjectionObservation, ProtocolTokenCodec, ProtocolTokenPurpose,
};
use async_graphql::Response;

/// One row of a generated result, which every read below selects alike. Ids
/// and values come from small sets, so two results have much in common.
#[derive(Clone, Debug)]
struct Row {
    id: u8,
    revision: u8,
    title: Json,
    document: Json,
    author: Option<Box<Row>>,
    comments: Vec<Row>,
}

/// Values that a database, JSON or JavaScript spells in a way of its own.
fn cell() -> impl Strategy<Value = Json> {
    prop::sample::select(vec![
        json!(null),
        json!(true),
        json!(""),
        json!("text"),
        json!("null"),
        json!("2026-01-02 00:00:00+00"),
        json!("2026-01-02T00:00:00Z"),
        json!(1),
        json!(1.0),
        json!(1e16),
        json!(-0.0),
        json!(i64::MIN),
        json!(u64::MAX),
        json!(9_007_199_254_740_993_i64),
        json!([]),
        json!({}),
        json!([1, [2, { "items": [[0, 1]] }]]),
        json!({ "value": 1, "records": [], "fields": { "title": "text" } }),
    ])
}

fn row(depth: u32) -> BoxedStrategy<Row> {
    let (author, comments) = if depth == 0 {
        (Just(None).boxed(), Just(Vec::new()).boxed())
    } else {
        let author = option::of(row(depth - 1).prop_map(Box::new));
        (author.boxed(), vec(row(depth - 1), 0..4).boxed())
    };
    (0..5_u8, 1..3_u8, cell(), cell(), author, comments)
        .prop_map(|(id, revision, title, document, author, comments)| Row {
            id,
            revision,
            title,
            document,
            author,
            comments,
        })
        .boxed()
}

/// A result, and what its rows' evidence is.
#[derive(Clone, Debug)]
struct Shown {
    value: Value,
    snapshot: DistributedQuerySnapshot,
}

/// Renders rows as a live read does. `identified` is false for a nested model
/// that has no identity a client could keep it by: its rows have no evidence,
/// though the rows inside them do.
struct Render {
    identified: bool,
    records: Vec<DistributedRecordRevision>,
}

impl Render {
    fn row(&mut self, row: &Row, path: &[&str], identified: bool) -> Json {
        if identified {
            self.records.push(DistributedRecordRevision {
                path: Some(path.iter().map(|step| step.to_string()).collect()),
                model: "Row".into(),
                scope_token: token(row.id),
                incarnation: "1".into(),
                revision: row.revision.to_string(),
                tombstone: false,
            });
        }
        let author = row.author.as_ref();
        json!({
            "title": row.title,
            "document": row.document,
            "author": author.map(|author| self.row(author, &[path, &["author"]].concat(), true)),
            "comments": self.rows(&row.comments, &[path, &["comments"]].concat(), self.identified),
            "comments_aggregate": {
                "aggregate": { "count": row.comments.len() },
                "nodes": self.rows(
                    &row.comments,
                    &[path, &["comments_aggregate", "nodes"]].concat(),
                    true,
                ),
            },
        })
    }

    fn rows(&mut self, rows: &[Row], path: &[&str], identified: bool) -> Vec<Json> {
        let mut shown = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            shown.push(self.row(row, &[path, &[&at.to_string()]].concat(), identified));
        }
        shown
    }
}

fn token(id: u8) -> super::super::protocol::OpaqueProtocolToken {
    ProtocolTokenCodec::new([7; 32])
        .issue(ProtocolTokenPurpose::RecordRevision, &id)
        .unwrap()
}

/// The rows of a root list, or the one of a root read by its key.
fn shown(rows: &[Row], list: bool, identified: bool) -> Shown {
    let mut render = Render {
        identified,
        records: Vec::new(),
    };
    let value = match rows.first() {
        _ if list => json!(render.rows(rows, &["rows"], true)),
        Some(row) => render.row(row, &["rows"], true),
        None => json!(null),
    };
    Shown {
        value: Value::from_json(value).unwrap(),
        snapshot: DistributedQuerySnapshot {
            scope_token: token(0),
            records_complete: identified,
            indexes_comparable: false,
            records: render.records,
            indexes: Vec::new(),
            observations: Vec::new(),
        },
    }
}

/// The selection of `depth` levels of rows below the root: a document is a
/// column like any other.
fn selection(key: &str, depth: u32) -> SelectionNode {
    let member = |key: &str, children| SelectionNode {
        response_key: key.into(),
        field_name: key.into(),
        args: BTreeMap::new(),
        children,
    };
    let mut children = vec![member("title", vec![]), member("document", vec![])];
    if depth > 0 {
        let aggregate = member("aggregate", vec![member("count", vec![])]);
        let nodes = selection("nodes", depth - 1);
        children.extend([
            selection("author", depth - 1),
            selection("comments", depth - 1),
            member("comments_aggregate", vec![aggregate, nodes]),
        ]);
    }
    member(key, children)
}

fn compare(last: &Shown, next: &Shown) -> Option<Change> {
    let nested = Nested::of(&selection("rows", 3));
    let outlined = |shown: &Shown| difference(None, &shown.value, &nested, &shown.snapshot).1;
    let last = outlined(last);
    let (change, after) = difference(Some(&last), &next.value, &nested, &next.snapshot);
    assert_eq!(
        after,
        outlined(next),
        "the outline depends on what came before"
    );
    change
}

/// The value and evidence that a reader of the JSON text of `change` gets.
fn applied(last: &Shown, change: Option<Change>) -> Option<(Value, Vec<Json>)> {
    let wire = serde_json::to_string(&change).unwrap();
    let change: Option<Change> = serde_json::from_str(&wire).unwrap();
    let mut records = Vec::new();
    let rows = Rows {
        records: &by_path(&last.snapshot.records),
        depth: 1,
    };
    let path = &mut vec!["rows".to_owned()];
    let value = apply(change.as_ref(), &last.value, rows, path, &mut records)?;
    Some((value, sorted(&records)))
}

fn sorted(records: &[DistributedRecordRevision]) -> Vec<Json> {
    by_path(records).iter().map(|row| json!(row)).collect()
}

/// JSON text with sorted keys: `1` and `1.0` differ, member order does not.
fn canonical(value: &Value) -> String {
    let json: std::collections::BTreeMap<String, Json> =
        std::iter::once(("data".to_owned(), value.clone().into_json().unwrap())).collect();
    serde_json::to_string(&json).unwrap()
}

/// The rows of a commit's next result, which is often the last one with a few
/// rows moved, gone, repeated, changed or replaced by one of `others`.
#[derive(Clone, Debug)]
struct Step {
    kept: Vec<(prop::sample::Index, u8)>,
    others: Vec<Row>,
}

fn step(depth: u32) -> impl Strategy<Value = Step> {
    let kept = vec((any::<prop::sample::Index>(), 0..8_u8), 0..6);
    (kept, vec(row(depth), 0..6)).prop_map(|(kept, others)| Step { kept, others })
}

impl Step {
    fn after(&self, last: &[Row]) -> Vec<Row> {
        if last.is_empty() || self.kept.is_empty() {
            return self.others.clone();
        }
        let kept = self.kept.iter().enumerate().map(|(at, (index, edit))| {
            let mut row = index.get(last).clone();
            match (edit, self.others.get(at)) {
                (0, Some(other)) => row = other.clone(),
                (1, Some(other)) => row.title = other.title.clone(),
                (2, Some(other)) => row.author = other.author.clone(),
                (3, Some(other)) => row.comments = other.comments.clone(),
                (4, _) => row.comments.reverse(),
                (5, _) => row.revision += 1,
                _ => {}
            }
            row
        });
        kept.collect()
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn applying_a_difference_gives_the_next_result(
        last in vec(row(2), 0..6),
        step in step(2),
        list in prop::bool::weighted(0.8),
        identified in prop::bool::weighted(0.8),
    ) {
        let next = step.after(&last);
        let (last, next) = (shown(&last, list, identified), shown(&next, list, identified));
        let change = compare(&last, &next);
        let same = canonical(&last.value) == canonical(&next.value)
            && last.snapshot.records == next.snapshot.records;
        prop_assert_eq!(change.is_none(), same, "a difference is news, and only news is one");
        let (value, records) = applied(&last, change).expect("the change is one of this result");
        prop_assert_eq!(canonical(&value), canonical(&next.value));
        prop_assert_eq!(records, sorted(&next.snapshot.records));
    }
}

fn plain(id: u8, title: &str) -> Row {
    Row {
        id,
        revision: 1,
        title: json!(title),
        document: json!(null),
        author: None,
        comments: Vec::new(),
    }
}

/// The difference as it is sent. Titles stand for new rows.
fn sent(last: &[Row], next: &[Row]) -> Json {
    let change = compare(&shown(last, true, true), &shown(next, true, true));
    json!(change)
}

#[test]
fn a_row_that_stays_brings_only_what_changed() {
    let last = [plain(1, "a"), plain(2, "b"), plain(3, "c")];
    let mut next = last.clone();
    next[1].title = json!("new");
    next[1].revision = 2;
    assert_eq!(
        sent(&last, &next),
        json!({ "items": [
            [0, 1],
            [1, { "fields": { "title": { "value": "new" } }, "revision": ["1", "2"] }],
            [2, 1],
        ] })
    );
}

/// However much of it stays as it was: it is a value of a column.
#[test]
fn a_document_that_changes_is_sent_whole() {
    let mut last = plain(1, "a");
    for (before, after) in [
        (
            json!({ "a": 1, "b": [1, 2] }),
            json!({ "a": 1, "b": [1, 3] }),
        ),
        (json!([1, 2, 3]), json!([1, 2])),
        (json!({}), json!([])),
    ] {
        last.document = before;
        let mut next = last.clone();
        next.document = after;
        assert_eq!(
            sent(&[last.clone()], &[next.clone()]),
            json!({ "items": [[0, { "fields": { "document": { "value": next.document } } }]] })
        );
    }
}

/// Neither does it say more of the last result than one hash.
#[test]
fn an_outline_has_one_hash_for_a_document() {
    let mut row = plain(1, "a");
    let hashes = |row: &Row| {
        let shown = shown(&[row.clone()], true, true);
        let nested = Nested::of(&selection("rows", 1));
        let (_, outline) = difference(None, &shown.value, &nested, &shown.snapshot);
        outline.values.len() + outline.places.len()
    };
    let small = hashes(&row);
    row.document = json!({ "a": [{ "b": 1 }, { "c": [1, 2, 3] }], "d": { "e": {} } });
    assert_eq!(hashes(&row), small);
}

#[test]
fn a_row_that_moves_or_leaves_brings_nothing() {
    let [a, b, c, d] = [plain(1, "a"), plain(2, "b"), plain(3, "c"), plain(4, "d")];
    let last = [a.clone(), b.clone(), c.clone(), d.clone()];
    assert_eq!(
        sent(&last, &[d.clone(), a.clone(), b.clone(), c.clone()]),
        json!({ "items": [[3, 1], [0, 3]] })
    );
    assert_eq!(
        sent(&last, &[a.clone(), c.clone(), d.clone()]),
        json!({ "items": [[0, 1], [2, 2]] })
    );
    // The same row twice, as a join can list it, is two items.
    assert_eq!(
        sent(&[a.clone(), a.clone(), b.clone()], &[a.clone(), b.clone()]),
        json!({ "items": [[0, 1], [2, 1]] })
    );
}

#[test]
fn a_row_that_enters_brings_itself_and_its_evidence() {
    let mut new = plain(9, "new");
    new.author = Some(Box::new(plain(8, "author")));
    let difference = sent(&[plain(1, "a")], &[new.clone(), plain(1, "a")]);
    let whole = shown(&[new], true, true);
    let Value::List(rows) = &whole.value else {
        panic!("a list")
    };
    let records: Vec<Json> = (whole.snapshot.records.iter())
        .map(|record| {
            let mut record = json!(record);
            let path = record["path"].as_array_mut().unwrap();
            path.drain(..2);
            record
        })
        .collect();
    assert_eq!(
        difference,
        json!({ "items": [{ "value": rows[0], "records": records }, [0, 1]] })
    );
}

#[test]
fn a_change_of_evidence_alone_is_said() {
    let last = [plain(1, "a")];
    let mut next = last.clone();
    next[0].revision = 2;
    assert_eq!(
        sent(&last, &next),
        json!({ "items": [[0, { "fields": {}, "revision": ["1", "2"] }]] })
    );
}

/// Another kind of evidence is not a change of the values, and the difference
/// has no place to say so.
#[test]
fn results_with_other_evidence_have_nothing_in_common() {
    let last = shown(&[plain(1, "a")], true, true);
    let mut next = last.clone();
    next.snapshot.indexes_comparable = true;
    assert!(matches!(compare(&last, &next), Some(Change::Whole { .. })));
}

#[test]
fn a_change_of_another_result_is_refused() {
    let two = shown(&[plain(1, "a"), plain(2, "b")], true, true);
    let one = shown(&[plain(1, "a")], true, true);
    for change in [
        json!({ "items": [[0, 3]] }),
        json!({ "items": [[usize::MAX, 2]] }),
        json!({ "items": [[0, { "items": [] }]] }),
        json!({ "items": [[0, { "fields": { "hidden": { "value": 1 } } }]] }),
        json!({ "fields": {} }),
        // An item is taken once.
        json!({ "items": [[0, 1], [0, 1]] }),
        json!({ "items": [[1, 1], [0, 2]] }),
        json!({ "items": [[0, 2], [1, { "fields": {} }]] }),
        json!({ "items": [[0, 0]] }),
        // A new item is no change, and a list is no row.
        json!({ "items": [{ "fields": {} }] }),
        json!({ "items": [{ "items": [] }] }),
        json!({ "items": [[0, { "fields": { "comments": { "fields": {} } } }]] }),
        json!({ "items": [[0, { "fields": {
            "comments_aggregate": { "fields": {}, "revision": ["1", "2"] },
        } }]] }),
    ] {
        let change: Change = serde_json::from_value(change).unwrap();
        assert_eq!(applied(&two, Some(change)), None);
    }
    let change = compare(&two, &one);
    assert!(applied(&two, change).is_some());
}

fn complete(number: Option<u64>, title: &str) -> Json {
    frame(number, &shown(&[plain(1, title)], true, true))
}

fn frame(number: Option<u64>, Shown { value, snapshot }: &Shown) -> Json {
    let envelope = json!({
        "protocolVersion": 1,
        "schemaHash": "schema",
        "authorizationGeneration": "generation",
        "cacheScope": token(0),
        "snapshot": snapshot,
        "live": { "mode": "snapshot", "reset": true, "cursors": [], "frame": number },
    });
    json!({ "data": { "rows": value }, "extensions": { "distributed": envelope } })
}

fn retitled(number: u64, title: &str) -> Json {
    changed(
        number,
        json!({ "items": [[0, { "fields": { "title": { "value": title } } }]] }),
    )
}

fn changed(number: u64, change: Json) -> Json {
    let difference = json!({ "frame": number, "change": change });
    json!({
        "data": null,
        "extensions": { "distributed": { "protocolVersion": 1, "difference": difference } },
    })
}

#[test]
fn a_reader_follows_frames_in_order_only() {
    let title = |frame: &Json| frame["data"]["rows"][0]["title"].clone();
    let first = follow(None, complete(Some(1), "a")).unwrap();
    let second = follow(Some(&first), retitled(2, "b")).unwrap();
    assert_eq!(title(&second), "b");
    assert_eq!(second["extensions"]["distributed"]["live"]["frame"], 2);
    // A complete frame in between is as good as a difference.
    let third = follow(Some(&second), complete(Some(3), "c")).unwrap();
    assert_eq!(title(&follow(Some(&third), retitled(4, "d")).unwrap()), "d");

    // Lost, repeated, overtaken, and before any complete frame.
    assert_eq!(follow(Some(&second), retitled(4, "x")), None);
    assert_eq!(follow(Some(&second), retitled(2, "x")), None);
    assert_eq!(follow(Some(&second), complete(Some(1), "x")), None);
    assert_eq!(follow(Some(&second), complete(Some(4), "x")), None);
    assert_eq!(follow(None, retitled(1, "x")), None);
    assert_eq!(follow(None, complete(Some(2), "x")), None);

    // A server that does not number its frames sends complete ones only.
    let unnumbered = follow(Some(&second), complete(None, "e")).unwrap();
    assert_eq!(title(&unnumbered), "e");
    assert_eq!(follow(Some(&unnumbered), retitled(3, "x")), None);
    assert_eq!(follow(Some(&unnumbered), retitled(1, "x")), None);

    // What is no difference at all is no complete frame either.
    for change in [
        json!({ "items": [[-1, 1]] }),
        json!({ "items": [[0.5, 1]] }),
        json!({ "items": [[0, -1]] }),
        json!({ "items": 1 }),
    ] {
        assert_eq!(follow(Some(&first), changed(2, change)), None);
    }
}

/// Differences that say more than `retitled(2, "b")`, and whether each follows
/// `complete(Some(1), "a")` all the same.
fn saying_more() -> Vec<(String, Json, bool)> {
    let nowhere = DistributedRecordRevision {
        path: None,
        model: "Row".into(),
        scope_token: token(1),
        incarnation: "1".into(),
        revision: "2".into(),
        tombstone: true,
    };
    // With every member there is: a new one has to be added here, and the
    // browser has to know it.
    let whole = DistributedDifferenceV1 {
        protocol_version: DISTRIBUTED_CLIENT_PROTOCOL_VERSION,
        difference: DistributedDifference {
            frame: 2,
            change: Some(Change::Items { items: Vec::new() }),
            records: vec![nowhere],
            indexes: vec![DistributedIndexRevision {
                projection: "rows".into(),
                scope_token: token(2),
                position: "2".into(),
                resume: Some(DistributedLiveCursor {
                    projection: "rows".into(),
                    position: "2".into(),
                    token: token(2),
                }),
            }],
            observations: vec![DistributedProjectionObservation {
                causation_id: "cause".into(),
                projection: "rows".into(),
                model: "Row".into(),
                scope_token: token(3),
                record: None,
            }],
        },
    };
    let (envelope, difference) = (
        "/extensions/distributed",
        "/extensions/distributed/difference",
    );
    let cases = [
        ("", "errors", json!([]), false),
        ("", "errors", json!(null), false),
        ("", "data", json!({ "rows": [] }), false),
        ("", "data", json!(false), false),
        (envelope, "protocolVersion", json!(2), false),
        (envelope, "protocolVersion", json!(null), false),
        (envelope, "cacheScope", json!(token(0)), false),
        (envelope, "receipt", json!(null), false),
        (envelope, "difference", json!(null), false),
        (difference, "live", json!({}), false),
        (difference, "records", json!(null), false),
        (difference, "indexes", json!(null), false),
        (difference, "observations", json!(null), false),
        // Beside the envelope, where a complete frame may have it too.
        ("/extensions", "gatewayDelivery", json!({}), true),
        ("/extensions", "distributed", json!(whole), true),
    ];
    let cases = cases.into_iter().map(|(place, member, value, follows)| {
        let mut frame = retitled(2, "b");
        let says = format!("{place}/{member}: {value}");
        frame.pointer_mut(place).unwrap()[member] = value;
        (says, frame, follows)
    });
    cases.collect()
}

/// A gateway checks the frame that `follow` makes, whose envelope is that of
/// the last one, and sends the difference on as it is.
#[test]
fn a_difference_that_says_more_than_what_changed_is_refused() {
    let first = follow(None, complete(Some(1), "a")).unwrap();
    assert!(follow(Some(&first), retitled(2, "b")).is_some());
    for (says, frame, follows) in saying_more() {
        assert_eq!(follow(Some(&first), frame).is_some(), follows, "{says}");
    }
}

/// The frame of a subscription that asked, for a response with `errors`.
fn next(followed: &mut Followed, frame: Json, errors: &[&str]) -> (u64, bool) {
    let data = Value::from_json(frame["data"].clone()).unwrap();
    let mut response = Response::new(data);
    let errors = errors.iter();
    response.errors = errors
        .map(|error| async_graphql::ServerError::new(*error, None))
        .collect();
    let mut envelope = serde_json::from_value(frame["extensions"]["distributed"].clone()).unwrap();
    let difference = followed.next(&response, &mut envelope);
    let live = envelope.live.unwrap();
    let number = live.frame.unwrap();
    assert!(difference
        .as_ref()
        .is_none_or(|difference| difference.frame == number));
    (number, difference.is_some())
}

#[test]
fn an_answer_with_errors_is_sent_complete_and_so_is_the_next() {
    let mut followed = Followed::default();
    let mut send =
        |title: &str, errors: &[&str]| next(&mut followed, complete(None, title), errors);
    assert_eq!(send("a", &[]), (1, false));
    assert_eq!(send("b", &[]), (2, true));
    assert_eq!(send("c", &["a field has no value"]), (3, false));
    assert_eq!(send("d", &[]), (4, false));
    assert_eq!(send("e", &[]), (5, true));
}

/// Subscriptions for the browser's reader to follow: each frame as it is sent
/// and the complete one that it stands for, or `null` when it is refused, a
/// line each. Regenerate with
/// `UPDATE_GOLDEN=1 cargo test -p distributed --features graphql --lib difference`.
#[test]
fn the_corpus_for_the_browser_is_current() {
    const CORPUS: &str = "tests/fixtures/live-difference-corpus.json";
    const FRAMES: usize = 12;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut corpus: Vec<String> = Vec::new();
    for (name, list, identified) in [
        ("list", true, true),
        ("rows without an identity", true, false),
        ("one row", false, true),
    ] {
        let mut frames: Vec<Json> = Vec::new();
        let (mut rows, mut last) = (Vec::new(), None);
        while frames.len() < FRAMES {
            let step = step(1).new_tree(&mut runner).unwrap().current();
            let next = step.after(&rows);
            let number = frames.len() as u64 + 1;
            let result = shown(&next, list, identified);
            let shows = frame(Some(number), &result);
            let change = last.as_ref().map(|last| compare(last, &result));
            let sent = match change {
                // Nothing to send.
                Some(None) => continue,
                None | Some(Some(Change::Whole { .. })) => shows.clone(),
                Some(change) => changed(number, json!(change)),
            };
            let before = frames.last().map(|frame| &frame["shows"]);
            assert_eq!(follow(before, sent.clone()).as_ref(), Some(&shows));
            frames.push(json!({ "read": name, "sent": sent, "shows": shows }));
            (rows, last) = (next, Some(result));
        }
        corpus.extend(frames.iter().map(Json::to_string));
    }
    let first = complete(Some(1), "a");
    for (says, sent, _) in saying_more() {
        let shows = follow(Some(&first), sent.clone());
        for (sent, shows) in [(&first, Some(&first)), (&sent, shows.as_ref())] {
            corpus.push(json!({ "read": says, "sent": sent, "shows": shows }).to_string());
        }
    }
    let mut failed = complete(Some(1), "a");
    failed["errors"] = json!([{ "message": "a field has no value" }]);
    for (sent, shows) in [(&failed, Some(&failed)), (&retitled(2, "b"), None)] {
        let read = "after an answer with errors";
        corpus.push(json!({ "read": read, "sent": sent, "shows": shows }).to_string());
    }
    let actual = format!("[\n{}\n]\n", corpus.join(",\n"));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(CORPUS);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == actual,
        "{CORPUS} drifted: differences changed (UPDATE_GOLDEN=1 to accept, then run the js tests)"
    );
}
