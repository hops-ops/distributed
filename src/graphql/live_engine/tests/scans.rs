//! Reads of several scans: notes with their comments and tags, which a user
//! may read by owning the note or by being a member of it.

use std::sync::LazyLock;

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

fn by_author() -> FilterExpr {
    col("author").eq(claim("x-user-id"))
}

fn is_shown() -> FilterExpr {
    col("state").eq("public").or(by_author())
}

/// The scans of one statement, by their number.
const NOTES: usize = 0;
const COMMENTS: usize = 1;
const MEMBERS: usize = 2;
const TAGGED: usize = 3;
const TAGS: usize = 4;

/// The tables of the scans, one of each for all reads.
static TABLES: LazyLock<[Arc<TableSchema>; 5]> =
    LazyLock::new(|| [notes(), comments(), members(), tagged(), tags()].map(Arc::new));

/// The read of `{ notes { comments tags } }` by `user`.
fn note_read<W>(engine: &mut LiveEngine<W>, user: &str) -> RowRead {
    let link = |column: &str, source| Link {
        columns: vec![column.to_string()],
        source,
    };
    // The places of these in `sources` below.
    let (note, membership, tag) = (0, 1, 2);
    let scan = |id: usize, policy, within| Scan {
        within,
        ..scan(id, Arc::clone(&TABLES[id]), policy, &[("x-user-id", user)])
    };
    let source = |scan, place| Source {
        scan,
        values: vec![(place, ColumnType::Text)],
    };
    let read = RowRead {
        scans: vec![
            Scan {
                related: vec![(by_membership(), link("id", membership))],
                ..scan(NOTES, may_read(), None)
            },
            scan(COMMENTS, is_shown(), Some(link("note", note))),
            scan(MEMBERS, col("user").eq(claim("x-user-id")), None),
            scan(TAGGED, all_rows(), Some(link("note", note))),
            scan(TAGS, col("state").eq("public"), Some(link("id", tag))),
        ],
        sources: vec![source(NOTES, 0), source(MEMBERS, 1), source(TAGGED, 1)],
        unseen: BTreeSet::from([MEMBERS, TAGGED]),
        leads: vec![(membership, source(NOTES, 0)), (tag, source(TAGS, 0))],
        ..RowRead::default()
    };
    watched(engine, read)
}

/// Rows of a result: a scan and the values it shows of each row.
fn rows(scans: &[(usize, &[&str])]) -> Scanned {
    let row = |(scan, values): &(usize, &[&str])| ScannedRow {
        scan: *scan,
        values: values.iter().map(|value| JsonValue::from(*value)).collect(),
    };
    Scanned {
        rows: scans.iter().map(row).collect(),
        ..Scanned::default()
    }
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
        let held = read.hold(&holds);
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

/// A last result of Ann's: her note `a` with a comment, a tag that she may see
/// and one that she may not, and Cat's note `b`, of which she is a member. She
/// is one of note `z` too, which her query does not ask for.
fn of_ann() -> Scanned {
    rows(&[
        (NOTES, &["a"]),
        (NOTES, &["b"]),
        (COMMENTS, &["c"]),
        (MEMBERS, &["mb", "b"]),
        (MEMBERS, &["mz", "z"]),
        (TAGGED, &["at", "t"]),
        (TAGGED, &["au", "u"]),
        (TAGS, &["t"]),
    ])
}

fn note(id: &str, owner: &str) -> (String, RowChange) {
    ("notes".into(), owned(id, owner))
}

/// What is not sure, the reader must not learn of.
#[test]
fn a_change_shows_by_rows_that_the_reader_surely_sees() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let held = read.hold(&of_ann());
    let interest = read.interest(&held);
    let engine = std::cell::RefCell::new(engine);
    let offers = |row| offered(&mut engine.borrow_mut(), &commit([row]));
    let shows = |row| read.shows(&held, &interest, &offers(row));
    let wrote = |table: TableSchema, cells: &[&str]| shows(written(&table, cells));

    assert!(shows(note("a", "ann")) && shows(note("b", "cat")));
    assert!(shows(note("a", "cat")) && shows(gone(&notes(), "b")));
    assert!(shows(note("n", "ann")));
    assert!(!shows(note("n", "cat")));
    assert!(!shows(note("z", "cat")), "why it is not shown is not known");

    assert!(wrote(comments(), &["n", "b", "cat", "public"]));
    assert!(wrote(comments(), &["c", "a", "cat", "draft"]));
    assert!(!wrote(comments(), &["n", "b", "cat", "draft"]));
    assert!(!wrote(comments(), &["n", "z", "cat", "public"]));

    // What leads to something that is shown, and what does not.
    assert!(shows(gone(&members(), "mb")) && shows(gone(&tagged(), "at")));
    assert!(!shows(gone(&members(), "mz")) && !shows(gone(&tagged(), "au")));
    assert!(!wrote(members(), &["n", "other", "ann"]));
    assert!(!wrote(tagged(), &["n", "a", "u"]));
    assert!(wrote(tags(), &["t", "draft"]));
    assert!(!wrote(tags(), &["u", "public"]), "no sure row leads to it");
}

/// The last result says nothing of a scan for certain when it cannot tell why a
/// row is in it, nor of the rows that are tied to those.
#[test]
fn nothing_is_sure_below_a_scan_of_which_nothing_is() {
    for (unsure, untold) in [
        (Some(NOTES), None),
        (Some(MEMBERS), None),
        (None, Some(NOTES)),
        (None, Some(MEMBERS)),
    ] {
        let mut engine = Named::default();
        let mut read = note_read(&mut engine, "ann");
        read.unsure.extend(unsure);
        let held = read.hold(&Scanned {
            untold: untold.into_iter().collect(),
            ..of_ann()
        });
        let interest = read.interest(&held);
        // Her own note is by her claim, unless any note wakes the read.
        let own = commit([note("n", "ann")]);
        let by_claim = unsure == Some(MEMBERS);
        assert_eq!(
            read.shows(&held, &interest, &offered(&mut engine, &own)),
            by_claim
        );
        for row in [
            note("b", "cat"),
            gone(&members(), "mb"),
            written(&comments(), &["c", "a", "cat", "public"]),
            written(&tags(), &["t", "public"]),
        ] {
            let change = commit([row]);
            assert!(
                read.touched_by(&held, &offered(&mut engine, &change)),
                "{change:?}"
            );
            assert!(
                !read.shows(&held, &interest, &offered(&mut engine, &change)),
                "{change:?}"
            );
        }
    }
}

/// What a client asks of a row does not decide whether they may see it.
#[test]
fn a_row_is_sure_whatever_the_client_asks_beside_the_policy() {
    for (of_client, sure) in [(true, true), (false, false)] {
        let mut engine = Named::default();
        let mut read = note_read(&mut engine, "ann");
        // Nothing is known of the comments that this looks for.
        let asked = rel("comments", col("state").eq("new"));
        let link = Link {
            columns: vec!["id".into()],
            source: read.sources.len(),
        };
        read.sources.push(Source {
            scan: 9,
            values: vec![(0, ColumnType::Text)],
        });
        let notes = &mut read.scans[NOTES];
        notes.related.push((asked.clone(), link));
        match of_client {
            true => notes.condition.client = asked,
            false => notes.condition.policy = may_read().and(asked),
        }
        let held = read.hold(&of_ann());
        let interest = read.interest(&held);
        let change = commit([written(&comments(), &["c", "a", "cat", "public"])]);
        assert_eq!(
            read.shows(&held, &interest, &offered(&mut engine, &change)),
            sure
        );
    }
}

/// "Not where I am a member": a row that is not sure is held all the same, so it
/// keeps what it decides from waking the read.
#[test]
fn a_row_that_hides_others_is_held() {
    let mut engine = Named::default();
    let mut read = note_read(&mut engine, "ann");
    read.scans[NOTES].condition.policy = FilterExpr::Not(Box::new(by_membership()));
    read.unsure.insert(NOTES);
    let held = read.hold(&rows(&[(NOTES, &["a"]), (MEMBERS, &["mz", "z"])]));
    let interest = read.interest(&held);
    for (row, touches) in [
        (note("z", "cat"), false),
        (note("n", "cat"), true),
        (note("a", "cat"), true),
        (gone(&members(), "mz"), true),
    ] {
        let change = commit([row]);
        assert_eq!(
            read.touched_by(&held, &offered(&mut engine, &change)),
            touches,
            "{change:?}"
        );
        assert!(
            !read.shows(&held, &interest, &offered(&mut engine, &change)),
            "{change:?}"
        );
    }
}

/// While the read waits with a change that wrote a row which is sure, that may
/// no longer be so.
#[test]
fn nothing_is_sure_once_a_change_to_a_sure_row_waits() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let held = read.hold(&of_ann());
    for (waits, stale) in [
        (commit([note("b", "cat")]), true),
        (commit([note("n", "cat"), gone(&members(), "mb")]), true),
        (commit([gone(&tags(), "t")]), true),
        (commit([note("z", "cat")]), false),
        (commit([gone(&members(), "mz"), note("n", "cat")]), false),
        (commit([gone(&tagged(), "au")]), false),
        (
            commit([written(&comments(), &["n", "b", "cat", "x"])]),
            false,
        ),
        (ReadModelChange::new(["notes", "members"]), false),
        (ReadModelChange::default(), false),
    ] {
        let mut interest = read.interest(&held);
        let offer = offered(&mut engine, &waits);
        interest.wait_with(&offer);
        assert_eq!(interest.is_stale(), stale, "{offer:?}");
        let comment = commit([written(&comments(), &["n", "b", "cat", "public"])]);
        assert_eq!(
            read.shows(&held, &interest, &offered(&mut engine, &comment)),
            !stale
        );
        interest.wait_with(&offered(&mut engine, &comment));
        assert_eq!(interest.is_stale(), stale, "one before it stays");
    }
}

/// Commits of another process can come as one change. What is sure by a row
/// that one of them took away is not, whichever was first.
#[test]
fn nothing_in_a_change_is_sure_by_a_row_that_it_may_take_away() {
    let mut engine = Named::default();
    let mut read = note_read(&mut engine, "ann");
    // As if the list of notes had an offset.
    read.tables.insert("notes".into());
    let held = read.hold(&of_ann());
    let interest = read.interest(&held);
    let mut shows = |rows: &[(String, RowChange)]| {
        let change = commit(rows.iter().cloned());
        read.shows(&held, &interest, &offered(&mut engine, &change))
    };
    let comment = |note| written(&comments(), &["n", note, "cat", "public"]);
    assert!(!shows(&[note("a", "ann")]) && shows(&[comment("a")]));
    assert!(shows(&[note("a", "ann"), comment("a")]));
    assert!(!shows(&[note("a", "cat"), comment("a")]));
    assert!(!shows(&[comment("b"), gone(&notes(), "b")]));
    // Ann is answered at once for this alone, so with what Cat wrote then, too.
    let removed = gone(&members(), "mb");
    assert!(shows(std::slice::from_ref(&removed)) && shows(&[removed, note("b", "cat")]));
}

/// A read wants nothing at once of a row that its `where` leaves out.
#[test]
fn a_row_that_the_client_does_not_ask_for_does_not_show() {
    let mut engine = Named::default();
    let mut scan = scan(0, comments(), by_author(), &[("x-user-id", "ann")]);
    scan.condition.client = col("state").neq("done");
    let read = one_scan(&mut engine, scan);
    let held = read.hold(&page(&["held"]));
    let interest = read.interest(&held);
    for (cells, shows) in [
        (["n", "a", "ann", "open"], true),
        (["n", "a", "ann", "done"], false),
        (["held", "a", "ann", "done"], true),
    ] {
        let change = commit([written(&comments(), &cells)]);
        assert_eq!(
            read.shows(&held, &interest, &offered(&mut engine, &change)),
            shows,
            "{cells:?}"
        );
    }
}

/// However many changes come, a read that is about to execute wakes for those
/// alone that it may have to execute for at once.
#[test]
fn a_read_that_is_about_to_execute_wakes_for_sure_rows_alone() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let held = read.hold(&of_ann());
    let interest = read.interest(&held);
    let id = engine.open();
    engine.wait(id, &interest, "waits");
    let first = commit([gone(&members(), "mz")]);
    assert_eq!(woken(&mut engine, first.clone()), ["waits"]);
    assert_eq!(engine.next(id).unwrap().change, first);

    let mut looked = 0;
    assert!(engine.ahead(id, &mut looked).is_none());
    engine.listen(id, &interest, "sure");
    let others = [
        commit([note("z", "cat")]),
        commit([written(&members(), &["n", "other", "ann"])]),
        commit([gone(&tagged(), "au")]),
        ReadModelChange::new(["notes"]),
        ReadModelChange::default(),
    ];
    for change in others.clone() {
        assert_eq!(woken(&mut engine, change), NOBODY);
    }
    let sure = commit([written(&comments(), &["n", "b", "cat", "public"])]);
    assert_eq!(woken(&mut engine, sure.clone()), ["sure"]);
    assert_eq!(woken(&mut engine, sure.clone()), NOBODY, "once");

    // It sees all of them, and may still have to execute for them later.
    let all: Vec<_> = others.into_iter().chain([sure.clone(), sure]).collect();
    let ahead = std::iter::from_fn(|| engine.ahead(id, &mut looked));
    let ahead: Vec<_> = ahead.map(|offer| offer.change.clone()).collect();
    assert_eq!(ahead, all);
    let next = std::iter::from_fn(|| engine.next(id));
    let next: Vec<_> = next.map(|offer| offer.change.clone()).collect();
    assert_eq!(next, all);
}

#[test]
fn a_read_that_is_about_to_execute_finds_a_sure_row_after_any_number_of_others() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let interest = read.interest(&read.hold(&of_ann()));
    let id = engine.open();
    let mut looked = 0;
    engine.listen(id, &interest, "sure");
    for _ in 0..MAX_CHANGES * 2 {
        assert_eq!(woken(&mut engine, commit([note("n", "cat")])), NOBODY);
    }
    let sure = commit([note("a", "ann")]);
    assert_eq!(woken(&mut engine, sure.clone()), ["sure"]);
    let ahead = std::iter::from_fn(|| engine.ahead(id, &mut looked));
    assert_eq!(ahead.last().unwrap().change, sure);
    assert!(engine.next(id).unwrap().change.is_empty(), "it is behind");
}

#[test]
fn a_row_that_does_not_tell_its_link_wakes_every_read_of_its_lookup() {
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
    let held = read.hold(&Scanned::default());
    let interest = read.interest(&held);
    for (rows, wakes) in [
        (gone(&tags(), "u"), &["ann"][..]),
        (gone(&comments(), "u"), &[]),
    ] {
        let id = engine.open();
        engine.wait(id, &interest, "ann");
        let change = commit([rows]);
        assert_eq!(
            read.touched_by(&held, &offered(&mut engine, &change)),
            !wakes.is_empty()
        );
        assert!(!read.shows(&held, &interest, &offered(&mut engine, &change)));
        assert_eq!(woken(&mut engine, change), wakes);
        engine.close(id);
    }
}

#[test]
fn a_null_link_ties_nothing_and_an_unspellable_one_may_tie_anything() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let member = |note: JsonValue| {
        read.hold(&Scanned {
            rows: vec![ScannedRow {
                scan: MEMBERS,
                values: vec!["m".into(), note],
            }],
            ..Scanned::default()
        })
    };
    let note = offered(&mut engine, &commit([("notes".into(), owned("n", "cat"))]));
    assert!(!read.touched_by(&member(JsonValue::Null), &note));
    assert!(read.touched_by(&member(JsonValue::from(7)), &note));
}

/// What a read does not know of one scan leaves the others routed by row.
#[test]
fn a_scan_that_is_not_all_told_widens_its_own_table_and_those_tied_to_it() {
    let written = [
        ("notes", vec![("notes".into(), owned("n", "cat"))]),
        (
            "comments",
            vec![written(&comments(), &["n", "x", "cat", "public"])],
        ),
        ("members", vec![written(&members(), &["n", "x", "cat"])]),
        ("tagged", vec![written(&tagged(), &["n", "x", "t"])]),
        ("tags", vec![written(&tags(), &["n", "public"])]),
    ];
    for (untold, widened) in [
        (NOTES, &["notes", "comments", "tagged"][..]),
        (COMMENTS, &["comments"]),
        (MEMBERS, &["members", "notes"]),
        (TAGGED, &["tagged", "tags"]),
        (TAGS, &["tags"]),
    ] {
        let mut engine = Named::default();
        let read = note_read(&mut engine, "ann");
        let held = read.hold(&Scanned {
            untold: BTreeSet::from([untold]),
            ..rows(&[(NOTES, &["a"])])
        });
        let id = engine.open();
        for (table, written) in &written {
            while engine.next(id).is_some() {}
            engine.wait(id, &read.interest(&held), "ann");
            let change = commit(written.clone());
            let widens = widened.contains(table);
            assert_eq!(
                read.touched_by(&held, &offered(&mut engine, &change)),
                widens,
                "{untold} {table}"
            );
            let wakes = woken(&mut engine, change) == ["ann"];
            assert_eq!(wakes, widens, "{untold} {table}");
        }
    }
}

/// What a read waits for is bounded, however many rows it holds: past that it
/// waits for any change to the table.
#[test]
fn a_read_that_holds_many_rows_waits_on_a_bounded_number_of_topics() {
    let mut engine = Named::default();
    let read = note_read(&mut engine, "ann");
    let id = engine.open();
    for notes in [100, 2_000, 2_100, 4_000] {
        let ids: Vec<_> = (0..notes).map(|n| format!("n{n}")).collect();
        let holds: Vec<_> = ids.iter().map(|id| [id.as_str()]).collect();
        let holds: Vec<_> = holds.iter().map(|id| (NOTES, &id[..])).collect();
        let held = read.hold(&rows(&holds));
        let interest = read.interest(&held);
        assert!(
            interest.sure.len() + interest.own.len() <= MAX_TOPICS + 20,
            "{notes}"
        );
        for (note, table) in [("n0", comments()), (&ids[notes - 1], tagged())] {
            while engine.next(id).is_some() {}
            engine.wait(id, &interest, "ann");
            let cells = ["n", note, "ann", "public"];
            let row = written(&table, &cells[..table.columns.len()]);
            assert_eq!(woken(&mut engine, commit([row])), ["ann"], "{notes}");
        }
    }
}

/// A link of two columns ties a row by both, and by no one of them.
#[test]
fn a_link_of_two_columns_compares_both() {
    let mut engine = Named::default();
    let mut read = note_read(&mut engine, "ann");
    // Comments hang on their note and its author.
    read.sources[0].values.push((1, ColumnType::Text));
    let within = read.scans[COMMENTS].within.as_mut().unwrap();
    within.columns.push("author".into());
    let read = watched(&mut engine, read);
    let held = read.hold(&rows(&[(NOTES, &["a", "cat"]), (NOTES, &["b", "dan"])]));
    let id = engine.open();
    for (note, author, tied) in [
        ("a", "cat", true),
        ("b", "dan", true),
        ("a", "dan", false),
        ("b", "-", false),
    ] {
        while engine.next(id).is_some() {}
        engine.wait(id, &read.interest(&held), "ann");
        let change = commit([written(&comments(), &["n", note, author, "public"])]);
        assert_eq!(
            read.touched_by(&held, &offered(&mut engine, &change)),
            tied,
            "{note} {author}"
        );
        let wakes = woken(&mut engine, change) == ["ann"];
        assert_eq!(wakes, tied, "{note} {author}");
    }
}

/// `where: { state: { _eq: $state }, id: { _neq: "x" } }` under no policy.
#[test]
fn a_value_the_client_asks_for_is_looked_up() {
    let mut engine = Named::default();
    let reads = ["open", "done"].map(|state| {
        let mut scan = scan(0, tags(), all_rows(), &[]);
        scan.condition.client = col("state").eq(state).and(col("id").neq("x"));
        let read = one_scan(&mut engine, scan);
        let held = read.hold(&page(&["held"]));
        let interest = read.interest(&held);
        let id = engine.open();
        engine.wait(id, &interest, state);
        (read, held, interest)
    });
    let (open, held, interest) = &reads[0];
    let mut wakes = |id: &str, state: &str| {
        let change = commit([written(&tags(), &[id, state])]);
        let offer = offered(&mut engine, &change);
        let accepts = open.touched_by(held, &offer);
        let shows = open.shows(held, interest, &offer);
        let wakes = entries(&engine, &offer.topics);
        (wakes, accepts, shows)
    };
    // Whoever asks for the same state wakes with it.
    assert_eq!(wakes("n", "open"), (1, true, false));
    assert_eq!(wakes("n", "other"), (0, false, false));
    assert_eq!(wakes("held", "other"), (2, true, true), "both hold it");
    // What the client asks beside it, only the read knows.
    assert_eq!(wakes("x", "open"), (1, false, false));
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
    fn execute(&self, user: &str) -> (Vec<RowValues>, Scanned) {
        let mut shows = Vec::new();
        let mut scanned = Scanned::default();
        let mut hold = |scan, row: &RowValues, columns: &[&str]| {
            let value = |column: &&str| match cell_of(row, column) {
                "-" => JsonValue::Null,
                value => JsonValue::from(value),
            };
            scanned.rows.push(ScannedRow {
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
                let held = read.hold(&scanned);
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
            let offer = offered(&mut engine, &change);
            let woken = engine.publish(change.clone());
            for (index, (id, read, held, shows)) in reads.iter_mut().enumerate() {
                let (now, scanned) = database.execute(USERS[index]);
                let wakes = woken.contains(&index);
                let accepts = read.touched_by(held, &offer);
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
                    *held = read.hold(&scanned);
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
            engine.wait(id, &read.interest(&held), index);
        }
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let mut costs = |label: &'static str, write: &dyn Fn(usize) -> (String, RowChange)| {
            let changes: Vec<_> = (0..COMMITS)
                .map(|_| commit([write(dice.below(reads as u64) as usize)]))
                .collect();
            let mut found = 0;
            let mut times = Vec::with_capacity(COMMITS);
            for change in changes {
                let started = Instant::now();
                let topics = engine.offer(change).0.topics;
                found += entries(&engine, &topics);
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

/// How many index entries a change that offers `topics` finds.
fn entries<W>(engine: &LiveEngine<W>, topics: &BTreeSet<Topic>) -> usize {
    let asked = [&engine.sure, &engine.own, &engine.wholesale];
    asked.map(|index| index.reads(topics).len()).iter().sum()
}
