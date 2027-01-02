//! The engine alone: no runtime, no database. Reads are opened with a result
//! already in hand and woken by name.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Debug;

use super::*;
use crate::graphql::compile::ScannedRow;
use crate::graphql::{claim, col, rel};
use crate::table::{PrimaryKey, RowKey, TableColumn, TableKind};

mod scans;

fn notes() -> TableSchema {
    let column = |name: &str, column_type| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    };
    TableSchema {
        model_name: "Note".into(),
        table_name: "notes".into(),
        columns: vec![
            TableColumn {
                primary_key: true,
                ..TableColumn::new("id", "id", ColumnType::Text)
            },
            column("owner", ColumnType::Text),
            column("org", ColumnType::Integer),
            column("public", ColumnType::Boolean),
            column("level", ColumnType::Integer),
            column("due", ColumnType::Timestamp),
        ],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
}

fn text(value: &str) -> RowValue {
    RowValue::String(value.into())
}

/// A row with every column; `cells` override the defaults.
fn row(id: &str, cells: &[(&str, RowValue)]) -> RowChange {
    let mut row = RowValues::new();
    for (column, value) in [
        ("id", text(id)),
        ("owner", text("nobody")),
        ("org", RowValue::I64(0)),
        ("public", RowValue::Bool(false)),
        ("level", RowValue::I64(0)),
        ("due", RowValue::Null),
    ] {
        row.insert(column, value);
    }
    for (column, value) in cells {
        row.insert(*column, value.clone());
    }
    RowChange {
        key: RowKey::new([("id", text(id))]),
        row: Some(row),
    }
}

fn owned(id: &str, owner: &str) -> RowChange {
    row(id, &[("owner", text(owner))])
}

fn deleted(id: &str) -> RowChange {
    RowChange {
        key: RowKey::new([("id", text(id))]),
        row: None,
    }
}

fn change(rows: impl IntoIterator<Item = RowChange>) -> ReadModelChange {
    ReadModelChange {
        rows: BTreeMap::from([("notes".to_string(), rows.into_iter().collect())]),
        ..ReadModelChange::new(["notes"])
    }
}

/// A page of notes holding `ids`.
fn page(ids: &[&str]) -> Scanned {
    let row = |id: &&str| ScannedRow {
        scan: 0,
        values: vec![JsonValue::from(*id)],
    };
    Scanned {
        rows: ids.iter().map(row).collect(),
        ..Scanned::default()
    }
}

type Named = LiveEngine<&'static str>;

/// One waiting read per user, each under `policy` with its `x-user-id`.
struct Reader {
    id: ReadId,
    read: RowRead,
}

fn reader<W>(
    engine: &mut LiveEngine<W>,
    policy: Option<&FilterExpr>,
    claims: &[(&str, &str)],
) -> Reader {
    let policy = policy.cloned().unwrap_or_else(all_rows);
    let scan = scan(0, notes(), policy, claims);
    Reader {
        id: engine.open(),
        read: one_scan(engine, scan),
    }
}

/// Scan `id` of a read that brings `claims`: the rows of `schema` that meet
/// `policy`.
fn scan(
    id: usize,
    schema: impl Into<Arc<TableSchema>>,
    policy: FilterExpr,
    claims: &[(&str, &str)],
) -> Scan {
    let claim = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
    Scan {
        id,
        schema: schema.into(),
        condition: Condition {
            policy,
            ..Condition::default()
        },
        claims: claims.iter().map(claim).collect(),
        within: None,
        related: Vec::new(),
        near: Vec::new(),
        only_tells: false,
        found_by: Vec::new(),
    }
}

/// What `change` offers, of which the database has nothing to tell.
fn offered<W>(engine: &mut LiveEngine<W>, change: &ReadModelChange) -> Offer {
    let (offer, asks) = engine.offer(change.clone());
    assert!(asks.is_empty(), "{asks:?}");
    offer
}

/// `read`, watched by `engine` for good: a lookup lasts as long as a read of
/// it, and most tests keep only what the read waits for.
fn watched<W>(engine: &mut LiveEngine<W>, mut read: RowRead) -> RowRead {
    let ways = read.scans.iter().map(|scan| scan.ways(&|_| None)).collect();
    engine.watch(&mut read, ways);
    for found in read.scans.iter().flat_map(|scan| &scan.found_by) {
        std::mem::forget(Arc::clone(&found.lookup));
    }
    read
}

fn one_scan<W>(engine: &mut LiveEngine<W>, scan: Scan) -> RowRead {
    let read = RowRead {
        scans: vec![scan],
        ..RowRead::default()
    };
    watched(engine, read)
}

impl Reader {
    fn wait<W: Debug>(&self, engine: &mut LiveEngine<W>, name: W, ids: &[&str]) -> Vec<W> {
        assert!(engine.next(self.id).is_none(), "{name:?} is behind");
        let held = self.read.hold(&page(ids));
        engine.wait(self.id, &self.read.interest(&held), name)
    }

    fn listen<W>(&self, engine: &mut LiveEngine<W>, name: W, ids: &[&str]) {
        let held = self.read.hold(&page(ids));
        engine.listen(self.id, &self.read.interest(&held), name);
    }

    /// The changes this read has yet to see that can alter it.
    fn missed(&self, engine: &mut Named, ids: &[&str]) -> usize {
        let held = self.read.hold(&page(ids));
        std::iter::from_fn(|| engine.next(self.id))
            .filter(|offer| self.read.touched_by(&held, offer))
            .count()
    }
}

fn by_owner() -> FilterExpr {
    col("owner").eq(claim("x-user-id"))
}

/// Alice holds `a1` and Bob `b1`, under `owner = x-user-id`.
fn alice_and_bob(engine: &mut Named) -> (Reader, Reader) {
    let policy = by_owner();
    let alice = reader(engine, Some(&policy), &[("x-user-id", "alice")]);
    let bob = reader(engine, Some(&policy), &[("x-user-id", "bob")]);
    alice.wait(engine, "alice", &["a1"]);
    bob.wait(engine, "bob", &["b1"]);
    (alice, bob)
}

fn woken(engine: &mut Named, change: ReadModelChange) -> Vec<&'static str> {
    let mut woken = engine.publish(change);
    woken.sort_unstable();
    woken
}

#[test]
fn a_new_row_wakes_only_the_reads_whose_claims_admit_it() {
    let mut engine = Named::default();
    alice_and_bob(&mut engine);
    assert_eq!(woken(&mut engine, change([owned("n", "carol")])), [""; 0]);
    assert_eq!(woken(&mut engine, change([owned("n", "bob")])), ["bob"]);
    assert_eq!(woken(&mut engine, change([owned("n", "alice")])), ["alice"]);
}

#[test]
fn a_held_row_wakes_its_read_when_it_leaves_the_policy_or_is_deleted() {
    let mut engine = Named::default();
    let (alice, bob) = alice_and_bob(&mut engine);
    // The row moves to Bob: Alice loses it, Bob gains it.
    assert_eq!(
        woken(&mut engine, change([owned("a1", "bob")])),
        ["alice", "bob"]
    );
    for (reader, name, ids) in [(&alice, "alice", &[][..]), (&bob, "bob", &["a1", "b1"])] {
        engine.skip(reader.id);
        reader.wait(&mut engine, name, ids);
    }
    // Alice no longer holds it, so its deletion is Bob's alone.
    assert_eq!(woken(&mut engine, change([deleted("a1")])), ["bob"]);
    assert_eq!(woken(&mut engine, change([deleted("unseen")])), [""; 0]);
}

#[test]
fn a_key_change_is_a_deletion_and_an_insert() {
    let mut engine = Named::default();
    alice_and_bob(&mut engine);
    let renamed = change([deleted("a1"), owned("a2", "carol")]);
    assert_eq!(woken(&mut engine, renamed), ["alice"]);
}

#[test]
fn a_null_column_equals_no_claim() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    let orphan = change([row("n", &[("owner", RowValue::Null)])]);
    let held = alice.read.hold(&page(&["a1"]));
    assert!(!alice.read.touched_by(&held, &offered(&mut engine, &orphan)));
    assert_eq!(woken(&mut engine, orphan), [""; 0]);
}

#[test]
fn what_the_row_does_not_decide_wakes_every_read_of_its_table() {
    let undecidable = [
        // The rows are not known: another process, or a rebuild.
        ReadModelChange::new(["notes"]),
        // A column the policy reads is not known.
        change([RowChange {
            row: Some(RowValues::new()),
            ..owned("n", "carol")
        }]),
        // The writer's types are not the columns' types.
        change([row("n", &[("owner", RowValue::I64(7))])]),
        change([RowChange {
            key: RowKey::new([("id", RowValue::I64(7))]),
            row: None,
        }]),
        // Lag.
        ReadModelChange::default(),
    ];
    for undecidable in undecidable {
        let mut engine = Named::default();
        let (alice, _) = alice_and_bob(&mut engine);
        let held = alice.read.hold(&page(&["a1"]));
        assert!(alice
            .read
            .touched_by(&held, &offered(&mut engine, &undecidable)));
        assert_eq!(woken(&mut engine, undecidable), ["alice", "bob"]);
    }

    let mut engine = Named::default();
    alice_and_bob(&mut engine);
    let elsewhere = woken(&mut engine, ReadModelChange::new(["other"]));
    assert_eq!(elsewhere, [""; 0]);
}

/// A text column stores JSON as its text: `"x"` with the quotes, and `null`.
#[test]
fn json_written_to_a_text_column_is_not_the_value_it_spells() {
    for (policy, written) in [
        (col("owner").neq("x"), JsonValue::from("x")),
        (col("owner").is_null(false), JsonValue::Null),
    ] {
        let mut engine = Named::default();
        reader(&mut engine, Some(&policy), &[]).wait(&mut engine, "reader", &[]);
        let row = row("n", &[("owner", RowValue::Json(written))]);
        assert_eq!(woken(&mut engine, change([row])), ["reader"], "{policy:?}");
    }
}

/// Under "public or mine" a private row concerns a few reads, a public one all.
#[test]
fn a_change_shows_unless_it_wakes_every_read_of_a_policy() {
    let mut engine = Named::default();
    let policy = col("public").eq(true).or(by_owner());
    let alice = reader(&mut engine, Some(&policy), &[("x-user-id", "alice")]);
    let held = alice.read.hold(&page(&["a1"]));
    let interest = alice.read.interest(&held);
    let public = row("p", &[("public", RowValue::Bool(true))]);
    for (change, shows) in [
        (change([owned("a1", "alice")]), true),
        (change([deleted("a1")]), true),
        (change([public.clone()]), false),
        (change([owned("a1", "alice"), public]), true),
        (ReadModelChange::new(["notes"]), false),
        (ReadModelChange::default(), false),
    ] {
        let shown = alice
            .read
            .shows(&held, &interest, &offered(&mut engine, &change));
        assert_eq!(shown, shows, "{change:?}");
    }
}

#[test]
fn a_read_that_cannot_tell_its_rows_wakes_for_any_change_to_their_table() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    let unspellable = |values| Scanned {
        rows: vec![ScannedRow { scan: 0, values }],
        ..Scanned::default()
    };
    let untold = Scanned {
        untold: BTreeSet::from([0]),
        ..page(&["a1"])
    };
    for result in [
        unspellable(vec![JsonValue::from(1)]),
        unspellable(vec![]),
        untold,
    ] {
        let held = alice.read.hold(&result);
        assert_eq!(held.tables, BTreeSet::from(["notes".to_string()]));
        while engine.next(alice.id).is_some() {}
        engine.wait(alice.id, &alice.read.interest(&held), "alice");
        let elsewhere = change([owned("z", "carol")]);
        assert!(alice
            .read
            .touched_by(&held, &offered(&mut engine, &elsewhere)));
        assert_eq!(woken(&mut engine, elsewhere), ["alice"]);
    }
}

#[test]
fn claims_compare_as_the_columns_type() {
    let mut engine = Named::default();
    let policy = col("org")
        .eq(claim("x-org"))
        .and(col("public").eq(claim("x-public")));
    for (name, org, public) in [("one", "1", "true"), ("two", "2", "1"), ("off", "1", "0")] {
        let read = reader(
            &mut engine,
            Some(&policy),
            &[("x-org", org), ("x-public", public)],
        );
        read.wait(&mut engine, name, &[]);
    }
    let public = |org| change([row("n", &[("org", org), ("public", RowValue::Bool(true))])]);
    assert_eq!(woken(&mut engine, public(RowValue::I64(1))), ["one"]);
    assert_eq!(woken(&mut engine, public(RowValue::U64(2))), ["two"]);
}

#[test]
fn each_alternative_of_a_policy_is_looked_up() {
    let mut engine = Named::default();
    let policy = by_owner()
        .or(col("org").eq(claim("x-org")))
        .and(col("public").eq(true));
    for (name, user, org) in [("alice", "alice", "1"), ("bob", "bob", "2")] {
        let claims = [("x-user-id", user), ("x-org", org)];
        reader(&mut engine, Some(&policy), &claims).wait(&mut engine, name, &[]);
    }
    let note = |org, public| {
        change([row(
            "n",
            &[
                ("owner", text("alice")),
                ("org", RowValue::I64(org)),
                ("public", RowValue::Bool(public)),
            ],
        )])
    };
    assert_eq!(woken(&mut engine, note(2, false)), [""; 0]);
    assert_eq!(woken(&mut engine, note(2, true)), ["alice", "bob"]);
}

#[test]
fn a_comparison_the_index_cannot_look_up_is_left_to_the_read() {
    let mut engine = Named::default();
    let policy = col("level").lte(claim("x-level"));
    let low = reader(&mut engine, Some(&policy), &[("x-level", "1")]);
    let high = reader(&mut engine, Some(&policy), &[("x-level", "5")]);
    low.wait(&mut engine, "low", &[]);
    high.wait(&mut engine, "high", &[]);
    let level_three = change([row("n", &[("level", RowValue::I64(3))])]);
    assert_eq!(woken(&mut engine, level_three), ["high", "low"]);
    // Both wake; only one has work to do.
    assert_eq!(low.missed(&mut engine, &[]), 0);
    assert_eq!(high.missed(&mut engine, &[]), 1);
}

#[test]
fn an_unrestricted_read_wakes_for_every_row_but_not_for_one_it_never_held() {
    let mut engine = Named::default();
    let admin = reader(&mut engine, None, &[]);
    alice_and_bob(&mut engine);
    admin.wait(&mut engine, "admin", &["a1"]);
    assert_eq!(woken(&mut engine, change([deleted("z9")])), [""; 0]);
    assert_eq!(
        woken(&mut engine, change([owned("n", "carol")])),
        ["admin"],
        "another policy's reads stay asleep"
    );
}

#[test]
fn a_change_published_during_an_execution_is_judged_by_its_result() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    assert_eq!(
        woken(&mut engine, change([owned("a2", "alice")])),
        ["alice"]
    );
    // Alice executes on a snapshot with a1 and a2. Meanwhile a2 goes, which
    // her previous result did not hold, and Carol writes.
    engine.skip(alice.id);
    assert_eq!(woken(&mut engine, change([deleted("a2")])), [""; 0]);
    assert_eq!(woken(&mut engine, change([owned("n", "carol")])), [""; 0]);
    assert_eq!(alice.missed(&mut engine, &["a1", "a2"]), 1);
    // The next execution saw both: nothing is left to see.
    engine.skip(alice.id);
    alice.wait(&mut engine, "alice", &["a1"]);
    assert_eq!(woken(&mut engine, change([deleted("a2")])), [""; 0]);
    // So it is for an execution that no change asked for: its result holds
    // a3, which she did not wait for.
    engine.skip(alice.id);
    assert_eq!(woken(&mut engine, change([deleted("a3")])), [""; 0]);
    assert_eq!(alice.missed(&mut engine, &["a1", "a3"]), 1);
}

#[test]
fn a_read_that_falls_too_far_behind_is_told_anything_changed() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    engine.publish(change([owned("a2", "alice")]));
    engine.skip(alice.id);
    for _ in 0..=MAX_CHANGES {
        engine.publish(change([owned("n", "carol")]));
    }
    assert_eq!(engine.changes.len(), MAX_CHANGES);
    let first = engine.next(alice.id).unwrap();
    assert!(first.change.is_empty(), "stands for everything it missed");
    assert!(engine.next(alice.id).is_none());
}

/// As many readers as are awake at a time and `more`, each of whom sees the
/// notes that `policy` shows the user with its number, and has none.
fn crowd(engine: &mut LiveEngine<usize>, policy: &FilterExpr, more: usize) -> Vec<Reader> {
    let open = |number: usize| {
        let reader = reader(engine, Some(policy), &[("x-user-id", &number.to_string())]);
        assert_eq!(reader.wait(engine, number, &[]), [0; 0]);
        reader
    };
    (0..AWAKE + more).map(open).collect()
}

#[test]
fn a_crowd_takes_turns() {
    // Lag, and a rebuild, which does not say which rows it wrote.
    for change in [ReadModelChange::default(), ReadModelChange::new(["notes"])] {
        let mut engine = LiveEngine::default();
        let readers = crowd(&mut engine, &by_owner(), 4);
        let woken = engine.publish(change.clone());
        assert_eq!(woken, (0..AWAKE).collect::<Vec<_>>());
        // Whoever executes, leaves or has no use for it makes room for one.
        assert_eq!(engine.skip(readers[0].id), [AWAKE]);
        assert_eq!(engine.close(readers[1].id), [AWAKE + 1]);
        assert_eq!(engine.next(readers[2].id).unwrap().change, change);
        assert_eq!(readers[2].wait(&mut engine, 2, &[]), [AWAKE + 2]);
        // One that is about to execute still has its turn.
        engine.next(readers[3].id);
        readers[3].listen(&mut engine, 3, &[]);
        assert_eq!(engine.settled(), None, "one has yet to learn of it");
        assert_eq!(engine.close(readers[AWAKE + 3].id), [0; 0]);
        assert_eq!(engine.skip(readers[3].id), [0; 0], "nobody is left");
        for reader in &readers[4..AWAKE + 3] {
            assert_eq!(engine.next(reader.id).unwrap().change, change);
        }
    }
}

/// Anything may have changed again before everybody had their turn. A quarter
/// of them execute in between, so in every fourth round each does.
#[test]
fn whoever_has_waited_longest_is_next() {
    const ROUNDS: usize = 12;
    let mut engine = LiveEngine::default();
    let readers = crowd(&mut engine, &by_owner(), AWAKE);
    let mut executions = vec![0; readers.len()];
    let mut awake = VecDeque::new();
    for _ in 0..ROUNDS {
        awake.extend(engine.publish(ReadModelChange::default()));
        for _ in 0..readers.len() / 4 {
            let number = awake.pop_front().unwrap();
            awake.extend(engine.skip(readers[number].id));
            executions[number] += 1;
            assert_eq!(readers[number].wait(&mut engine, number, &[]), [0; 0]);
        }
    }
    assert!(executions.iter().all(|times| *times == ROUNDS / 4));
}

#[test]
fn a_read_whose_turn_has_not_come_still_wakes_for_its_own_change() {
    let mut engine = LiveEngine::default();
    let readers = crowd(&mut engine, &by_owner(), 3);
    let [executes, waits, slow] = [AWAKE, AWAKE + 1, AWAKE + 2];
    engine.publish(ReadModelChange::default());
    let own = [executes, waits, slow].map(|number| owned("n", &number.to_string()));
    let mut woken = engine.publish(change(own));
    woken.sort_unstable();
    assert_eq!(woken, [executes, waits, slow]);
    // Its result is from after both changes.
    assert_eq!(engine.skip(readers[executes].id), [0; 0]);
    // The change turns out to be none of its business. Its turn still comes.
    assert!(!engine.next(readers[waits].id).unwrap().change.is_empty());
    assert_eq!(readers[waits].wait(&mut engine, waits, &[]), [0; 0]);
    assert_eq!(engine.skip(readers[0].id), [waits]);
    assert!(engine.next(readers[waits].id).unwrap().change.is_empty());
    // This one is awake and has not looked yet: it learns of both.
    assert_eq!(engine.skip(readers[1].id), [0; 0]);
    assert!(engine.next(readers[slow].id).unwrap().change.is_empty());
    assert!(!engine.next(readers[slow].id).unwrap().change.is_empty());
    assert!(engine.next(readers[slow].id).is_none());
}

/// However many they are, and however often they wait for their ticks: nobody
/// else waits for them to learn that a table changed.
#[test]
fn reads_that_wake_for_rows_of_their_own_take_no_turns() {
    // Of rows that they certainly see, and of rows that they may see.
    for policy in [by_owner(), by_owner().and(col("id").like("n%"))] {
        let mut engine = LiveEngine::default();
        let readers = crowd(&mut engine, &policy, 1);
        let other = engine.open();
        engine.wait(other, &Interest::tables(["scores"]), readers.len());
        let own = (0..readers.len()).map(|number| owned("n", &number.to_string()));
        assert_eq!(engine.publish(change(own)).len(), readers.len());
        for (number, reader) in readers.iter().enumerate() {
            reader.listen(&mut engine, number, &[]);
        }
        let woken = engine.publish(ReadModelChange::new(["scores"]));
        assert_eq!(woken, [readers.len()]);
    }
}

/// A crowd wakes while a read has yet to look at a change of its own, which
/// must not be passed over.
#[test]
fn a_read_that_does_not_wait_sees_every_change() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    engine.publish(change([owned("a2", "alice")]));
    engine.publish(ReadModelChange::new(["notes"]));
    engine.publish(change([owned("a3", "alice")]));
    assert_eq!(alice.missed(&mut engine, &["a1"]), 3);
}

#[test]
fn nothing_is_kept_for_reads_that_wait_or_left() {
    let mut engine = Named::default();
    let (alice, bob) = alice_and_bob(&mut engine);
    engine.publish(change([owned("n", "carol")]));
    assert!(engine.changes.is_empty(), "nobody is behind");
    engine.publish(change([owned("a2", "alice")]));
    assert_eq!(engine.changes.len(), 1);
    engine.close(alice.id);
    assert!(engine.changes.is_empty());
    engine.close(bob.id);
    assert_eq!(engine.len(), 0);
    let indexes = [&engine.sure, &engine.own, &engine.wholesale];
    assert_eq!(indexes.map(|index| index.0.len()), [0; 3]);
    assert_eq!(woken(&mut engine, ReadModelChange::default()), [""; 0]);
}

#[test]
fn readers_of_one_policy_share_its_lookups() {
    let mut engine = Named::default();
    let (alice, bob) = alice_and_bob(&mut engine);
    let lookup = |reader: &Reader| Arc::clone(&reader.read.scans[0].found_by[0].lookup);
    assert!(Arc::ptr_eq(&lookup(&alice), &lookup(&bob)));
    let by_org = col("org").eq(claim("x-org"));
    let other = reader(&mut engine, Some(&by_org), &[("x-org", "1")]);
    assert!(!Arc::ptr_eq(&lookup(&alice), &lookup(&other)));
}

/// Two policies of one form are two, and so are their reads.
#[test]
fn policies_that_differ_in_a_value_are_told_apart() {
    let mut engine = Named::default();
    for (name, public) in [("public", true), ("private", false)] {
        let policy = by_owner().and(col("public").eq(public));
        let read = reader(&mut engine, Some(&policy), &[("x-user-id", "ann")]);
        read.wait(&mut engine, name, &[]);
    }
    for (name, public) in [("public", true), ("private", false)] {
        let cells = [("owner", text("ann")), ("public", RowValue::Bool(public))];
        assert_eq!(woken(&mut engine, change([row("n", &cells)])), [name]);
    }
}

/// A read of the notes under `policy` that the client asks `client` of.
fn asks(engine: &mut Named, policy: FilterExpr, client: FilterExpr) -> Reader {
    let mut scan = scan(0, notes(), policy, &[("x-user-id", "ann")]);
    scan.condition.client = client;
    Reader {
        id: engine.open(),
        read: one_scan(engine, scan),
    }
}

/// Past the ways that are looked up, a condition is met by any of the rest.
#[test]
fn a_list_of_any_length_wakes_for_each_of_its_values() {
    let levels = |levels: i64| {
        let levels: Vec<_> = (0..levels)
            .map(|level| Operand::Lit(LitValue::I64(level)))
            .collect();
        col("level").is_in(levels)
    };
    for length in [MAX_WAYS as i64, MAX_WAYS as i64 + 1] {
        let mut engine = Named::default();
        for client in [
            levels(length),
            levels(length).and(levels(length)),
            FilterExpr::Or((0..length).map(|level| col("level").eq(level)).collect()),
        ] {
            let read = asks(&mut engine, all_rows(), client);
            for level in [0, length - 1] {
                while engine.next(read.id).is_some() {}
                read.wait(&mut engine, "read", &[]);
                let last = change([row("n", &[("level", RowValue::I64(level))])]);
                assert_eq!(woken(&mut engine, last), ["read"], "{level} of {length}");
            }
            engine.close(read.id);
        }
    }
}

/// Clients that ask in ever new forms, as many as they like, do not add to
/// what a written row is held against.
#[test]
fn clients_do_not_decide_how_many_lookups_a_table_has() {
    let mut engine = Named::default();
    let mut reads = Vec::new();
    for form in 0..2_000_i64 {
        // `form` in base three decides what is asked of each column.
        let columns = ["owner", "org", "public", "level", "due", "id"];
        let asked = columns.iter().enumerate().map(|(place, column)| {
            let column = col(column);
            match form / 3_i64.pow(place as u32) % 3 {
                0 => column.eq(form),
                1 => column.neq(form),
                _ => column.is_in([Operand::from("x"), Operand::from("y")]),
            }
        });
        let asked = FilterExpr::And(asked.collect());
        reads.push(asks(
            &mut engine,
            by_owner().or(col("public").eq(true)),
            asked,
        ));
    }
    let lookups = engine.lookups("notes");
    let columns = notes().columns.len();
    assert!(lookups <= 2 * (columns + 1), "{lookups} lookups");
    for read in reads {
        engine.close(read.id);
    }
}

#[test]
fn a_lookup_goes_with_the_last_read_of_it() {
    let mut engine = Named::default();
    let mut read = RowRead {
        scans: vec![scan(0, notes(), by_owner(), &[("x-user-id", "ann")])],
        ..RowRead::default()
    };
    let ways = read.scans.iter().map(|scan| scan.ways(&|_| None)).collect();
    engine.watch(&mut read, ways);
    engine.publish(change([deleted("n")]));
    assert_eq!(engine.lookups("notes"), 1);
    drop(read);
    engine.publish(change([deleted("n")]));
    assert_eq!(engine.lookups("notes"), 0);
}

/// Deterministic pseudo-random choices.
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn policy(&mut self, depth: u32) -> FilterExpr {
        match self.below(if depth == 0 { 7 } else { 10 }) {
            0 | 1 => by_owner(),
            2 => col("org").eq(claim("x-org")),
            3 => col("level").lte(claim("x-org")),
            4 => col("public").eq(true),
            5 => col("owner").is_in([Operand::from(claim("x-user-id")), Operand::from("u1")]),
            6 => match self.below(3) {
                0 => col("owner").is_null(true),
                1 => col("due").eq(claim("x-user-id")),
                _ => rel("author", by_owner()),
            },
            7 => self.policy(depth - 1).and(self.policy(depth - 1)),
            8 => self.policy(depth - 1).or(self.policy(depth - 1)),
            _ => self.policy(depth - 1).not(),
        }
    }

    fn row(&mut self) -> RowChange {
        let id = format!("n{}", self.below(6));
        if self.below(5) == 0 {
            return deleted(&id);
        }
        let owner = match self.below(5) {
            0 => RowValue::Null,
            user => text(&format!("u{user}")),
        };
        let org = match self.below(4) {
            0 => RowValue::Null,
            org => RowValue::I64(org as i64),
        };
        let mut change = row(
            &id,
            &[
                ("owner", owner),
                ("org", org),
                ("public", RowValue::Bool(self.below(2) == 0)),
                ("level", RowValue::I64(self.below(4) as i64)),
            ],
        );
        if self.below(6) == 0 {
            // A writer that does not know one of the columns.
            let unknown = ["owner", "org", "public"][self.below(3) as usize];
            change.row = Some(
                change
                    .row
                    .into_iter()
                    .flatten()
                    .filter(|(column, _)| column != unknown)
                    .fold(RowValues::new(), |mut row, (column, value)| {
                        row.insert(column, value);
                        row
                    }),
            );
        }
        change
    }
}

/// For random policies, claims and rows: a read that holds the row, or whose
/// claims admit it as [`FilterExpr::evaluate`] decides, is always woken and
/// always accepts the change; a read that is not woken would have refused it.
#[test]
fn routing_never_misses_a_read_the_filter_admits() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut admitted, mut asleep) = (0, 0);
    for _ in 0..3_000 {
        let policy = dice.policy(3);
        let mut engine = LiveEngine::<usize>::default();
        let reads = (0..8)
            .map(|index| {
                let (user, org) = (format!("u{}", index % 4 + 1), format!("{}", index % 3 + 1));
                let claims = [("x-user-id", user.as_str()), ("x-org", org.as_str())];
                let scan = scan(0, notes(), policy.clone(), &claims);
                let read = one_scan(&mut engine, scan);
                let id = format!("n{}", dice.below(6));
                let held = read.hold(&page(&[&id]));
                let open = engine.open();
                engine.wait(open, &read.interest(&held), index);
                (read, held, id)
            })
            .collect::<Vec<_>>();
        let written = dice.row();
        let committed = change([written.clone()]);
        let offer = offered(&mut engine, &committed);
        let woken = engine.publish(committed);
        for (index, (read, held, id)) in reads.iter().enumerate() {
            let holds = written.key.get("id") == Some(&text(id));
            let admits = written.row.as_ref().is_some_and(|row| {
                let cells = row
                    .iter()
                    .map(|(column, value)| (column.to_string(), value.clone().into_json()))
                    .collect();
                let claims = |claim: &ClaimRef, column_type: &ColumnType| match read.scans[0]
                    .claim(claim, column_type)?
                {
                    BindValue::Text(value) => Some(LitValue::String(value)),
                    BindValue::I64(value) => Some(LitValue::I64(value)),
                    _ => None,
                };
                policy.evaluate(&notes(), &cells, &claims) == Truth::True
            });
            let wakes = woken.contains(&index);
            let accepts = read.touched_by(held, &offer);
            if holds || admits {
                admitted += 1;
                assert!(wakes && accepts, "{policy:?}\n{written:?}\nread {index}");
            }
            if !wakes {
                asleep += 1;
                assert!(!accepts, "{policy:?}\n{written:?}\nread {index}");
            }
        }
    }
    assert!(admitted > 1_000 && asleep > 1_000, "{admitted} {asleep}");
}

#[test]
fn a_change_every_read_has_seen_is_let_go() {
    let mut engine = Named::default();
    let (alice, bob) = alice_and_bob(&mut engine);
    assert_eq!(
        woken(&mut engine, change([owned("a1", "alice")])),
        ["alice"]
    );
    // The two take turns: one of them is always behind, by one change or two.
    for _ in 0..200 {
        assert_eq!(woken(&mut engine, change([owned("b1", "bob")])), ["bob"]);
        while engine.next(alice.id).is_some() {}
        alice.wait(&mut engine, "alice", &["a1"]);
        assert_eq!(
            woken(&mut engine, change([owned("a1", "alice")])),
            ["alice"]
        );
        while engine.next(bob.id).is_some() {}
        bob.wait(&mut engine, "bob", &["b1"]);
    }
    let kept = engine.changes.len();
    assert!(
        kept <= 2,
        "{kept} changes are kept for a read that needs one"
    );
}
