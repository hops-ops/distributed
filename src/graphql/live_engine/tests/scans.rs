//! Reads of several scans: notes with their comments and tags, which a user
//! may read by owning the note or by being a member of it.

use super::*;

fn table(name: &str, columns: &[&str]) -> TableSchema {
    let column = |name: &&str| TableColumn {
        nullable: true,
        ..TableColumn::new(*name, *name, ColumnType::Text)
    };
    TableSchema {
        model_name: name.into(),
        table_name: name.into(),
        columns: columns.iter().map(column).collect(),
        ..notes()
    }
}

fn comments() -> TableSchema {
    table("comments", &["id", "note", "author", "state"])
}

fn members() -> TableSchema {
    table("members", &["id", "note", "user"])
}

/// The join table between notes and tags.
fn tagged() -> TableSchema {
    table("tagged", &["id", "note", "tag"])
}

fn tags() -> TableSchema {
    table("tags", &["id", "state"])
}

/// A row of a table whose columns are all text; `-` is NULL.
fn written(table: &TableSchema, cells: &[&str]) -> (String, RowChange) {
    let mut row = RowValues::new();
    for (column, value) in table.columns.iter().zip(cells) {
        let value = match *value {
            "-" => RowValue::Null,
            value => text(value),
        };
        row.insert(column.column_name.clone(), value);
    }
    let change = RowChange {
        row: Some(row),
        ..deleted(cells[0])
    };
    (table.table_name.clone(), change)
}

fn gone(table: &TableSchema, id: &str) -> (String, RowChange) {
    (table.table_name.clone(), deleted(id))
}

fn commit(rows: impl IntoIterator<Item = (String, RowChange)>) -> ReadModelChange {
    let mut change = ReadModelChange::default();
    for (table, row) in rows {
        change.tables.insert(table.clone());
        change.rows.entry(table).or_default().push(row);
    }
    change
}

fn by_membership() -> FilterExpr {
    rel("members", col("user").eq(claim("x-user-id")))
}

fn may_read() -> FilterExpr {
    by_owner().or(by_membership())
}

fn is_shown() -> FilterExpr {
    col("state")
        .eq("public")
        .or(col("author").eq(claim("x-user-id")))
}

/// The scans of one statement, by their number.
const NOTES: usize = 0;
const COMMENTS: usize = 1;
const MEMBERS: usize = 2;
const TAGGED: usize = 3;
const TAGS: usize = 4;

/// The read of `{ notes { comments tags } }` by `user`.
fn note_read<W>(engine: &mut LiveEngine<W>, user: &str) -> RowRead {
    let claims = [("x-user-id", user)];
    let link = |relationship, column: &str| Link {
        relationship,
        columns: vec![column.to_string()],
    };
    // The places of these in `sources` below.
    let (note, membership, tag) = (0, 1, 2);
    let members_link = (link(Some(by_membership()), "id"), membership);
    let scans = vec![
        scan(
            engine,
            NOTES,
            &notes(),
            &may_read(),
            vec![members_link],
            &claims,
        ),
        scan(
            engine,
            COMMENTS,
            &comments(),
            &is_shown(),
            vec![(link(None, "note"), note)],
            &claims,
        ),
        scan(
            engine,
            MEMBERS,
            &members(),
            &col("user").eq(claim("x-user-id")),
            Vec::new(),
            &claims,
        ),
        scan(
            engine,
            TAGGED,
            &tagged(),
            &all_rows(),
            vec![(link(None, "note"), note)],
            &claims,
        ),
        scan(
            engine,
            TAGS,
            &tags(),
            &col("state").eq("public"),
            vec![(link(None, "id"), tag)],
            &claims,
        ),
    ];
    let source = |scan, place| Source {
        scan,
        values: vec![(place, ColumnType::Text)],
    };
    RowRead {
        scans,
        sources: vec![source(NOTES, 0), source(MEMBERS, 1), source(TAGGED, 1)],
        tables: BTreeSet::new(),
    }
}

/// Rows of a result: a scan and the values it shows of each row.
fn rows(scans: &[(usize, &[&str])]) -> Vec<ScannedRow> {
    let row = |(scan, values): &(usize, &[&str])| ScannedRow {
        scan: *scan,
        values: values.iter().map(|value| JsonValue::from(*value)).collect(),
    };
    scans.iter().map(row).collect()
}

/// Ann owns note `a` with comment `c` and tag `t`; Bob is a member of note `b`.
fn ann_and_bob() -> Named {
    let mut engine = Named::default();
    for (user, holds) in [
        (
            "ann",
            rows(&[
                (NOTES, &["a"]),
                (COMMENTS, &["c"]),
                (TAGGED, &["at", "t"]),
                (TAGS, &["t"]),
            ]),
        ),
        ("bob", rows(&[(NOTES, &["b"]), (MEMBERS, &["m", "b"])])),
    ] {
        let read = note_read(&mut engine, user);
        let held = read.hold(&holds).unwrap();
        let id = engine.open();
        engine.wait(id, &read.interest(&held), user);
    }
    engine
}

/// Who wakes when `rows` are written in one commit.
fn wakes(rows: impl IntoIterator<Item = (String, RowChange)>) -> Vec<&'static str> {
    woken(&mut ann_and_bob(), commit(rows))
}

const NOBODY: [&str; 0] = [];

#[test]
fn a_nested_row_wakes_the_reads_that_hold_its_parent() {
    let comment = |cells: [&str; 4]| wakes([written(&comments(), &cells)]);
    assert_eq!(comment(["n", "a", "cat", "public"]), ["ann"]);
    assert_eq!(comment(["n", "b", "cat", "public"]), ["bob"]);
    assert_eq!(comment(["n", "other", "cat", "public"]), NOBODY);
    assert_eq!(comment(["n", "-", "cat", "public"]), NOBODY);
}

#[test]
fn a_nested_row_is_judged_by_its_own_tables_policy() {
    let comment = |cells: [&str; 4]| wakes([written(&comments(), &cells)]);
    assert_eq!(comment(["n", "a", "cat", "draft"]), NOBODY);
    assert_eq!(comment(["n", "a", "ann", "draft"]), ["ann"]);
    assert_eq!(comment(["n", "a", "bob", "draft"]), NOBODY);
}

#[test]
fn a_nested_row_that_leaves_or_moves_wakes_both_sides() {
    let comment = |cells: [&str; 4]| wakes([written(&comments(), &cells)]);
    assert_eq!(wakes([gone(&comments(), "c")]), ["ann"]);
    assert_eq!(wakes([gone(&comments(), "n")]), NOBODY);
    assert_eq!(comment(["c", "b", "cat", "public"]), ["ann", "bob"]);
    assert_eq!(comment(["c", "a", "cat", "draft"]), ["ann"]);
}

#[test]
fn a_many_to_many_row_is_reached_through_the_join_table() {
    let tag = |cells: [&str; 2]| wakes([written(&tags(), &cells)]);
    assert_eq!(tag(["t", "public"]), ["ann"]);
    assert_eq!(tag(["u", "public"]), NOBODY, "no held note has it");
    let joined = |cells: [&str; 3]| wakes([written(&tagged(), &cells)]);
    assert_eq!(joined(["n", "a", "u"]), ["ann"]);
    assert_eq!(joined(["n", "other", "t"]), NOBODY);
    assert_eq!(joined(["at", "b", "t"]), ["ann", "bob"]);
    assert_eq!(wakes([gone(&tagged(), "at")]), ["ann"]);
}

#[test]
fn a_row_admitted_by_a_relationship_wakes_who_holds_the_related_row() {
    let note = |id: &str, owner: &str| wakes([("notes".into(), owned(id, owner))]);
    assert_eq!(note("b", "cat"), ["bob"]);
    assert_eq!(note("n", "cat"), NOBODY, "nobody is a member of it");
    assert_eq!(note("n", "ann"), ["ann"]);
    let member = |cells: [&str; 3]| wakes([written(&members(), &cells)]);
    assert_eq!(member(["n", "other", "ann"]), ["ann"]);
    assert_eq!(member(["n", "a", "cat"]), NOBODY);
    assert_eq!(member(["m", "b", "cat"]), ["bob"], "he no longer is one");
    assert_eq!(wakes([gone(&members(), "m")]), ["bob"]);
}

#[test]
fn a_row_that_does_not_tell_its_link_wakes_every_read_of_its_shape() {
    let (table, mut comment) = written(&comments(), &["n", "other", "cat", "public"]);
    comment
        .row
        .as_mut()
        .unwrap()
        .insert("note", RowValue::I64(7));
    assert_eq!(wakes([(table, comment)]), ["ann", "bob"]);
    let unnamed = ReadModelChange::new(["tagged"]);
    assert_eq!(woken(&mut ann_and_bob(), unnamed), ["ann", "bob"]);
}

#[test]
fn a_table_that_no_scan_describes_wakes_its_reads_as_a_whole() {
    let mut engine = Named::default();
    let mut read = note_read(&mut engine, "ann");
    read.tables.insert("tags".into());
    let held = read.hold(&[]).unwrap();
    let interest = read.interest(&held);
    for (rows, wakes, singled_out) in [
        (gone(&tags(), "u"), &["ann"][..], false),
        (gone(&comments(), "u"), &[], true),
    ] {
        let id = engine.open();
        engine.wait(id, &interest, "ann");
        let change = commit([rows]);
        assert_eq!(read.touched_by(&held, &change), !wakes.is_empty());
        assert_eq!(woken(&mut engine, change.clone()), wakes);
        engine.skip(id);
        engine.publish(change);
        // A read that is behind sees every change.
        if let Some(offer) = engine.next(id) {
            assert_eq!(offer.singles_out(&interest), singled_out);
        }
        engine.close(id);
    }
}

#[test]
fn a_null_link_ties_nothing_and_an_unspellable_one_is_not_routed() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let member = |note: JsonValue| {
        read.hold(&[ScannedRow {
            scan: MEMBERS,
            values: vec!["m".into(), note],
        }])
    };
    let held = member(JsonValue::Null).unwrap();
    assert!(held.keys.iter().all(Vec::is_empty));
    assert!(member(JsonValue::from(7)).is_none());
}

/// `where: { state: { _eq: $state }, id: { _neq: "x" } }` under no policy.
#[test]
fn reads_that_differ_in_their_arguments_share_a_shape_and_are_looked_up() {
    let mut engine = Named::default();
    let mut reads = Vec::new();
    for state in ["open", "done"] {
        let filter = col("state").eq(state).and(col("id").neq("x"));
        let (filter, arguments) = parameterize(&filter);
        assert_eq!(arguments, [state, "x"]);
        let claims = [("?0", state), ("?1", "x")];
        let scan = scan(&mut engine, 0, &tags(), &filter, Vec::new(), &claims);
        let read = one_scan(scan);
        let interest = read.interest(&read.hold(&page(&["held"])).unwrap());
        let id = engine.open();
        engine.wait(id, &interest, state);
        let change = |id: &str| commit([written(&tags(), &[id, state])]);
        for (id, singled_out) in [("n", false), ("held", false)] {
            let offer = Offer {
                topics: engine.offers(&change(id)),
                change: change(id),
            };
            // Whoever asks for the same state wakes with it.
            assert_eq!(offer.singles_out(&interest), singled_out);
        }
        reads.push(read);
    }
    let [open, done] = [0, 1].map(|read: usize| &reads[read].scans[0].shape);
    assert!(Arc::ptr_eq(open, done));
    let mut wakes = |id: &str, state: &str| {
        let change = commit([written(&tags(), &[id, state])]);
        let topics = engine.offers(&change);
        let held = reads[0].hold(&page(&["held"])).unwrap();
        let accepts = reads[0].touched_by(&held, &change);
        (engine.interested(&topics).len(), accepts)
    };
    assert_eq!(wakes("n", "open"), (1, true));
    assert_eq!(wakes("n", "other"), (0, false));
    assert_eq!(wakes("held", "other"), (2, true), "both hold it");
    // What an argument that is not looked up decides, only the read knows.
    assert_eq!(wakes("x", "open"), (1, false));
}

#[test]
fn arguments_are_spelled_as_the_claims_they_stand_for() {
    let filter = col("org")
        .eq(7)
        .and(col("public").eq(true))
        .and(col("due").is_in([Operand::from("now"), Operand::Lit(LitValue::Null)]))
        .and(rel("author", col("owner").eq("ann")).not());
    let (open, arguments) = parameterize(&filter);
    assert_eq!(arguments, ["7", "true", "now", "ann"]);
    let mut claims = Vec::new();
    open.visit_claims(|claim| claims.push(argument(claim)));
    assert_eq!(claims, [Some(0), Some(1), Some(2), Some(3)]);
    assert_eq!(argument("x-user-id"), None);
}

/// A client that asks in ever new forms widens its own reads, no one else's.
#[test]
fn clients_choose_a_bounded_number_of_shapes() {
    let mut engine = Named::default();
    let link = |relationship: FilterExpr| Link {
        relationship: Some(relationship),
        columns: vec!["id".into()],
    };
    let asked = rel("tags", col("state").eq("public"));
    let mut shape = |form: usize| {
        let filters = (0..form).map(|_| col("owner").neq("x"));
        let client = FilterExpr::And(filters.chain([asked.clone()]).collect());
        let links = vec![link(by_membership()), link(asked.clone())];
        engine.shape(&notes(), [may_read(), client], links)
    };
    let kept: Vec<_> = (0..MAX_SHAPES).map(&mut shape).collect();
    assert!(Arc::ptr_eq(&shape(3), &kept[3]));
    let past = [shape(MAX_SHAPES), shape(MAX_SHAPES + 1)];
    assert!(Arc::ptr_eq(&past[0], &past[1]));
    assert_eq!(past[0].links, [link(by_membership())]);
    assert_eq!(
        past[0].condition,
        FilterExpr::And(vec![may_read(), all_rows()])
    );
    drop(kept);
    let again = shape(MAX_SHAPES);
    assert!(!Arc::ptr_eq(&again, &past[0]), "there is room again");
    drop((past, again));
    engine.publish(change([deleted("n")]));
    assert!(engine.shapes["notes"].is_empty());
}

/// The tables themselves, and what the statement of [`note_read`] returns.
#[derive(Default)]
struct Database(BTreeMap<String, BTreeMap<String, RowValues>>);

impl Database {
    fn apply(&mut self, change: &ReadModelChange) {
        for (table, rows) in &change.rows {
            let table = self.0.entry(table.clone()).or_default();
            for change in rows {
                let Some(RowValue::String(id)) = change.key.get("id") else {
                    unreachable!("every key is text");
                };
                match &change.row {
                    Some(row) => table.insert(id.clone(), row.clone()),
                    None => table.remove(id),
                };
            }
        }
    }

    /// The rows of a table that `meet` a condition, by key.
    fn find<'d>(
        &'d self,
        table: &str,
        meet: impl Fn(&dyn Fn(&str) -> &'d str) -> bool + 'd,
    ) -> impl Iterator<Item = &'d RowValues> + 'd {
        let rows = self.0.get(table).into_iter().flat_map(BTreeMap::values);
        rows.filter(move |row| meet(&|column| cell_of(row, column)))
    }

    /// What `user` sees, two notes and two comments of each at most, and the
    /// rows that are scanned for it.
    fn execute(&self, user: &str) -> (Vec<RowValues>, Vec<ScannedRow>) {
        let mut shows = Vec::new();
        let mut scanned = Vec::new();
        let mut hold = |scan, row: &RowValues, columns: &[&str]| {
            let value = |column: &&str| match cell_of(row, column) {
                "-" => JsonValue::Null,
                value => JsonValue::from(value),
            };
            scanned.push(ScannedRow {
                scan,
                values: columns.iter().map(value).collect(),
            });
        };
        let memberships: Vec<_> = self.find("members", |of| of("user") == user).collect();
        for member in &memberships {
            hold(MEMBERS, member, &["id", "note"]);
        }
        let is_member = |note: &str| memberships.iter().any(|row| cell_of(row, "note") == note);
        let notes = self.find("notes", |of| of("owner") == user || is_member(of("id")));
        for note in notes.take(2) {
            shows.push(note.clone());
            hold(NOTES, note, &["id"]);
            let id = cell_of(note, "id");
            let comments = self.find("comments", |of| {
                of("note") == id && (of("state") == "public" || of("author") == user)
            });
            for comment in comments.take(2) {
                shows.push(comment.clone());
                hold(COMMENTS, comment, &["id"]);
            }
            for joined in self.find("tagged", |of| of("note") == id) {
                hold(TAGGED, joined, &["id", "tag"]);
                let tag = cell_of(joined, "tag");
                for tag in self.find("tags", |of| of("id") == tag && of("state") == "public") {
                    shows.push(tag.clone());
                    hold(TAGS, tag, &["id"]);
                }
            }
        }
        (shows, scanned)
    }
}

/// NULL reads as `-`, which no key and no user is called.
fn cell_of<'r>(row: &'r RowValues, column: &str) -> &'r str {
    match row.get(column) {
        Some(RowValue::String(value)) => value,
        _ => "-",
    }
}

impl Dice {
    fn pick<'c>(&mut self, choices: &[&'c str]) -> &'c str {
        choices[self.below(choices.len() as u64) as usize]
    }

    /// A random write to one of the five tables.
    fn write(&mut self) -> (String, RowChange) {
        let (notes_, users) = (["a", "b", "c", "-"], ["ann", "bob", "cat"]);
        let id = self.pick(&["a", "b", "c", "d"]);
        let table = [
            table("notes", &["id", "owner"]),
            comments(),
            members(),
            tagged(),
            tags(),
        ][self.below(5) as usize]
            .clone();
        if self.below(4) == 0 {
            return gone(&table, id);
        }
        let cells = match table.table_name.as_str() {
            "notes" => vec![id, self.pick(&users)],
            "comments" => vec![
                id,
                self.pick(&notes_),
                self.pick(&users),
                self.pick(&["public", "draft", "-"]),
            ],
            "members" => vec![id, self.pick(&notes_), self.pick(&users)],
            "tagged" => vec![id, self.pick(&notes_), self.pick(&["a", "b", "c", "-"])],
            _ => vec![id, self.pick(&["public", "draft"])],
        };
        written(&table, &cells)
    }
}

/// Over random commits: a read whose result changes is woken and accepts the
/// change, and most of the others sleep.
#[test]
fn routing_never_misses_a_read_whose_result_changes() {
    const USERS: [&str; 3] = ["ann", "bob", "cat"];
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let (mut altered, mut asleep) = (0, 0);
    for _ in 0..200 {
        let mut engine = LiveEngine::<usize>::default();
        let mut database = Database::default();
        let mut reads: Vec<_> = USERS
            .iter()
            .map(|user| {
                let read = note_read(&mut engine, user);
                let (shows, scanned) = database.execute(user);
                let held = read.hold(&scanned).unwrap();
                (engine.open(), read, held, shows)
            })
            .collect();
        for _ in 0..40 {
            for (index, (id, read, held, _)) in reads.iter().enumerate() {
                engine.wait(*id, &read.interest(held), index);
            }
            let writes = 1 + dice.below(2);
            let change = commit((0..writes).map(|_| dice.write()).collect::<Vec<_>>());
            database.apply(&change);
            let woken = engine.publish(change.clone());
            for (index, (id, read, held, shows)) in reads.iter_mut().enumerate() {
                let (now, scanned) = database.execute(USERS[index]);
                let wakes = woken.contains(&index);
                let accepts = read.touched_by(held, &change);
                if now != *shows {
                    altered += 1;
                    assert!(wakes && accepts, "{} missed {change:#?}", USERS[index]);
                }
                if !wakes {
                    asleep += 1;
                    assert!(!accepts, "{} refused {change:#?}", USERS[index]);
                }
                if wakes && accepts {
                    // It executes; a read that sleeps keeps what it held.
                    *held = read.hold(&scanned).unwrap();
                    *shows = now;
                }
                engine.skip(*id);
            }
        }
    }
    assert!(altered > 3_000 && asleep > 8_000, "{altered} {asleep}");
}

/// What one commit costs while a million reads of five scans wait:
/// `cargo test --release … a_commit_costs_the_same_however_many_reads_wait -- --ignored --nocapture`
#[test]
#[ignore = "release measurement: a million reads take minutes to open in a debug build"]
fn a_commit_costs_the_same_however_many_reads_wait() {
    use std::time::Instant;

    const COMMITS: usize = 10_000;
    let mut measured = Vec::new();
    for reads in [1_000, 1_000_000] {
        let mut engine = LiveEngine::<usize>::default();
        let name = |kind: &str, index: usize| format!("{kind}{index}");
        for index in 0..reads {
            let read = note_read(&mut engine, &name("user", index));
            let (note, comment) = (name("note", index), name("comment", index));
            let (shared, tag) = (name("note", index + 1), name("tag", index % 1_000));
            let held = read.hold(&rows(&[
                (NOTES, &[&note]),
                (COMMENTS, &[&comment]),
                (MEMBERS, &[&name("member", index), &shared]),
                (TAGGED, &[&name("tagged", index), &tag]),
                (TAGS, &[&tag]),
            ]));
            let id = engine.open();
            engine.wait(id, &read.interest(&held.unwrap()), index);
        }
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let mut costs = |label: &'static str, write: &dyn Fn(usize) -> (String, RowChange)| {
            let changes: Vec<_> = (0..COMMITS)
                .map(|_| commit([write(dice.below(reads as u64) as usize)]))
                .collect();
            let mut found = 0;
            let mut times = Vec::with_capacity(COMMITS);
            for change in &changes {
                let started = Instant::now();
                let topics = engine.offers(change);
                found += engine.interested(&topics).len();
                times.push(started.elapsed());
            }
            // Unlike the mean, these say little of what else the machine does.
            times.sort();
            println!(
                "{reads:>9} reads, {label}: {:?} a commit, 90% within {:?}, {} index entries found",
                times[COMMITS / 2],
                times[COMMITS * 9 / 10],
                found as f64 / COMMITS as f64
            );
            (label, found.div_ceil(COMMITS))
        };
        measured.push([
            costs("a comment on a held note", &|index| {
                written(&comments(), &["n", &name("note", index), "cat", "public"])
            }),
            costs("a held comment goes", &|index| {
                gone(&comments(), &name("comment", index))
            }),
            costs("a new member", &|index| {
                written(&members(), &["n", "other", &name("user", index)])
            }),
            costs("a note two may read", &|index| {
                (
                    "notes".into(),
                    owned(&name("note", index), &name("user", index)),
                )
            }),
            costs("a note nobody may read", &|_| {
                ("notes".into(), owned("other", "nobody"))
            }),
        ]);
    }
    assert_eq!(measured[0], measured[1], "as many entries are found");
}
