//! The engine alone: no runtime, no database. Reads are opened with a result
//! already in hand and woken by name.

use std::collections::BTreeMap;

use super::*;
use crate::graphql::compile::QueryRecordEvidence;
use crate::graphql::{claim, col, rel};
use crate::table::{PrimaryKey, RowKey, TableColumn, TableKind};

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
fn page(ids: &[&str]) -> ExtractedQueryEvidence {
    ExtractedQueryEvidence {
        records: ids
            .iter()
            .map(|id| QueryRecordEvidence {
                model: "Note".into(),
                key_columns: BTreeMap::from([("id".to_string(), JsonValue::from(*id))]),
                response_path: Vec::new(),
            })
            .collect(),
        complete: true,
    }
}

type Named = LiveEngine<&'static str>;

/// One waiting read per user, each under `policy` with its `x-user-id`.
struct Reader {
    id: ReadId,
    read: RowRead,
}

fn reader(engine: &mut Named, policy: Option<&FilterExpr>, claims: &[(&str, &str)]) -> Reader {
    let shape = engine.shape(&notes(), policy);
    let claims = shape
        .claims()
        .iter()
        .map(|name| {
            let (_, value) = claims.iter().find(|(claim, _)| claim == name).unwrap();
            value.to_string()
        })
        .collect();
    Reader {
        id: engine.open(),
        read: RowRead::new(shape, claims),
    }
}

impl Reader {
    fn wait(&self, engine: &mut Named, name: &'static str, ids: &[&str]) {
        assert!(engine.next(self.id).is_none(), "`{name}` is behind");
        let held = self.read.hold(&page(ids)).unwrap();
        engine.wait(self.id, &self.read.interest(&held), name);
    }

    /// The changes this read has yet to see that can alter it.
    fn missed(&self, engine: &mut Named, ids: &[&str]) -> usize {
        let held = self.read.hold(&page(ids)).unwrap();
        std::iter::from_fn(|| engine.next(self.id))
            .filter(|offer| self.read.touched_by(&held, &offer.change))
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
    let held = alice.read.hold(&page(&["a1"])).unwrap();
    assert!(!alice.read.touched_by(&held, &orphan));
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
        let held = alice.read.hold(&page(&["a1"])).unwrap();
        assert!(alice.read.touched_by(&held, &undecidable));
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
fn a_change_singles_reads_out_unless_it_wakes_the_whole_shape() {
    let mut engine = Named::default();
    let policy = col("public").eq(true).or(by_owner());
    let alice = reader(&mut engine, Some(&policy), &[("x-user-id", "alice")]);
    let held = alice.read.hold(&page(&["a1"])).unwrap();
    let interest = alice.read.interest(&held);
    let public = row("p", &[("public", RowValue::Bool(true))]);
    for (change, singled_out) in [
        (change([owned("a1", "alice")]), true),
        (change([deleted("a1")]), true),
        (change([public.clone()]), false),
        (change([owned("a1", "alice"), public]), false),
        (ReadModelChange::new(["notes"]), false),
        (ReadModelChange::default(), false),
    ] {
        engine.publish(change);
        let offer = engine.next(alice.id).unwrap();
        assert_eq!(offer.singles_out(&interest), singled_out, "{offer:?}");
    }
}

#[test]
fn an_incomplete_or_unspellable_result_is_not_routed_by_row() {
    let mut engine = Named::default();
    let (alice, _) = alice_and_bob(&mut engine);
    let incomplete = ExtractedQueryEvidence {
        complete: false,
        ..page(&[])
    };
    assert!(alice.read.hold(&incomplete).is_none());
    let mut foreign = page(&["a1"]);
    foreign.records[0].key_columns = BTreeMap::from([("id".into(), JsonValue::from(1))]);
    assert!(alice.read.hold(&foreign).is_none());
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

/// As many reads as take their turn at once and `more`, which wait for any
/// change of `notes`, and whose turn comes in the order of their numbers.
fn crowd(engine: &mut LiveEngine<usize>, more: usize) -> Vec<ReadId> {
    let wait = |number| {
        let read = engine.open();
        engine.wait(read, &Interest::tables(["notes"]), number);
        read
    };
    (0..SWEEP + more).map(wait).collect()
}

#[test]
fn reads_take_turns_when_anything_may_have_changed() {
    let mut engine = LiveEngine::default();
    let reads = crowd(&mut engine, 3);
    let woken = engine.publish(ReadModelChange::default());
    assert_eq!(woken, (0..SWEEP).collect::<Vec<_>>());
    // Whoever executes or leaves makes room for the next.
    assert_eq!(engine.skip(reads[0]), [SWEEP]);
    assert_eq!(engine.close(reads[1]), [SWEEP + 1]);
    assert_eq!(engine.settled(), None, "one has yet to learn of it");
    assert_eq!(engine.close(reads[SWEEP + 2]), [0; 0]);
    assert_eq!(engine.skip(reads[2]), [0; 0], "nobody is left");
    for read in &reads[3..SWEEP + 2] {
        assert!(engine.next(*read).unwrap().change.is_empty());
    }
}

#[test]
fn a_read_whose_turn_has_not_come_still_wakes_for_its_own_change() {
    let mut engine = LiveEngine::default();
    let reads = crowd(&mut engine, 3);
    let [executes, waits, slow] = [SWEEP, SWEEP + 1, SWEEP + 2].map(|number| reads[number]);
    engine.publish(ReadModelChange::default());
    assert_eq!(
        engine.publish(change([owned("a1", "alice")])),
        [SWEEP, SWEEP + 1, SWEEP + 2]
    );
    // Its result is from after both changes.
    assert_eq!(engine.skip(executes), [0; 0]);
    // The change turns out to be none of its business. Its turn still comes.
    assert!(!engine.next(waits).unwrap().change.is_empty());
    assert!(engine.next(waits).is_none());
    engine.wait(waits, &Interest::tables(["notes"]), SWEEP + 1);
    assert_eq!(engine.skip(reads[0]), [SWEEP + 1]);
    assert!(engine.next(waits).unwrap().change.is_empty());
    // This one is awake and has not looked yet: it learns of both.
    assert_eq!(engine.skip(reads[1]), [0; 0]);
    assert!(engine.next(slow).unwrap().change.is_empty());
    assert!(!engine.next(slow).unwrap().change.is_empty());
    assert!(engine.next(slow).is_none());
}

/// A receiver that keeps lagging: before all have had their turn, anything
/// may have changed again. Whoever waits longest must still get its turn.
#[test]
#[ignore = "review finding 1: under repeated lag the newest reads never execute"]
fn every_read_gets_its_turn_however_often_anything_may_have_changed() {
    const LAGS: usize = 50;
    let mut engine = LiveEngine::default();
    let reads = crowd(&mut engine, 2 * SWEEP);
    let mut executions = vec![0; reads.len()];
    let mut awake = std::collections::VecDeque::new();
    for _ in 0..LAGS {
        awake.extend(engine.publish(ReadModelChange::default()));
        // A third of all reads execute, first woken first, until the next lag.
        for _ in 0..SWEEP {
            let number = awake.pop_front().expect("a read has yet to execute");
            assert!(engine.next(reads[number]).unwrap().change.is_empty());
            awake.extend(engine.skip(reads[number]));
            executions[number] += 1;
            engine.wait(reads[number], &Interest::tables(["notes"]), number);
        }
    }
    let never = executions.iter().filter(|times| **times == 0).count();
    let most = executions.iter().max().unwrap();
    assert_eq!(
        never,
        0,
        "of {} reads never executed in {LAGS} lags, while others did {most} times",
        reads.len()
    );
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
    assert_eq!((engine.len(), engine.index.len()), (0, 0));
    assert_eq!(woken(&mut engine, ReadModelChange::default()), [""; 0]);
}

#[test]
fn readers_of_one_policy_share_one_shape() {
    let mut engine = Named::default();
    let (alice, bob) = alice_and_bob(&mut engine);
    assert!(Arc::ptr_eq(&alice.read.shape, &bob.read.shape));
    let other = engine.shape(&notes(), Some(&col("owner").eq("alice")));
    assert!(!Arc::ptr_eq(&alice.read.shape, &other));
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
        let shape = engine.shape(&notes(), Some(&policy));
        let reads = (0..8)
            .map(|index| {
                let (user, org) = (format!("u{}", index % 4 + 1), format!("{}", index % 3 + 1));
                let claims = shape
                    .claims()
                    .iter()
                    .map(|name| match name.as_str() {
                        "x-user-id" => user.clone(),
                        _ => org.clone(),
                    })
                    .collect();
                let read = RowRead::new(Arc::clone(&shape), claims);
                let id = format!("n{}", dice.below(6));
                let held = read.hold(&page(&[&id])).unwrap();
                let open = engine.open();
                engine.wait(open, &read.interest(&held), index);
                (read, held, id)
            })
            .collect::<Vec<_>>();
        let written = dice.row();
        let committed = change([written.clone()]);
        let woken = engine.publish(committed.clone());
        for (index, (read, held, id)) in reads.iter().enumerate() {
            let holds = written.key.get("id") == Some(&text(id));
            let admits = written.row.as_ref().is_some_and(|row| {
                let cells = row
                    .iter()
                    .map(|(column, value)| (column.to_string(), value.clone().into_json()))
                    .collect();
                let claims = |claim: &ClaimRef, column_type: &ColumnType| match read
                    .claim(claim, column_type)?
                {
                    BindValue::Text(value) => Some(LitValue::String(value)),
                    BindValue::I64(value) => Some(LitValue::I64(value)),
                    _ => None,
                };
                policy.evaluate(&notes(), &cells, &claims) == Truth::True
            });
            let wakes = woken.contains(&index);
            let accepts = read.touched_by(held, &committed);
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
