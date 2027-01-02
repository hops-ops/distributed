//! The third review of #668: rows before a page that are too many to hold, a page
//! below 64 conditions, and how much SQLite reads before it refuses a statement.

use super::*;
use crate::graphql::execute::execute_plan;

#[path = "denied_audience.rs"]
mod audience;
#[path = "denied_review_four.rs"]
mod four;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("rooms")]
struct Room {
    #[id("room_id")]
    room_id: String,
    #[index]
    owner_id: String,
    /// As `owner_id`, without an index.
    name: String,
    #[readmodel(has_many = "Seat", foreign_key = "room_id")]
    seats: Vec<Seat>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("seats")]
struct Seat {
    #[id("seat_id")]
    seat_id: String,
    #[index]
    room_id: String,
    #[index]
    holder_id: String,
    /// As `holder_id`, without an index.
    label: String,
    #[readmodel(belongs_to = "Room", foreign_key = "room_id")]
    room: Option<Box<Room>>,
}

fn room(id: &str, owner: &str) -> TableMutation {
    put::<Room>(1, &[("room_id", id), ("owner_id", owner), ("name", owner)])
}

fn seat(id: &str, room: &str, holder: &str) -> TableMutation {
    put::<Seat>(
        1,
        &[
            ("seat_id", id),
            ("room_id", room),
            ("holder_id", holder),
            ("label", holder),
        ],
    )
}

fn no_seat(id: &str) -> TableMutation {
    delete_row::<Seat>(&[("seat_id", id)])
}

fn no_room(id: &str) -> TableMutation {
    delete_row::<Room>(&[("room_id", id)])
}

fn rooms_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    registry.register_schema(Room::schema().clone()).unwrap();
    registry.register_schema(Seat::schema().clone()).unwrap();
    registry
}

/// `indexed` and `bare` read what a related row makes theirs, by a column with an
/// index and by one without. `any` reads everything.
fn rooms_engine(pool: impl Into<GraphqlPool>) -> GraphqlEngine {
    let all = || read().all_columns().aggregations();
    let mine = |column: &str| col(column).eq(claim("x-user-id"));
    let seats = ModelPermissions::new()
        .grant("indexed", all().rows(rel("room", mine("owner_id"))))
        .grant("bare", all().rows(rel("room", mine("name"))))
        .grant("own", all().rows(mine("holder_id")))
        .grant("any", all());
    let rooms = ModelPermissions::new()
        .grant("indexed", all().rows(rel("seats", mine("holder_id"))))
        .grant("bare", all().rows(rel("seats", mine("label"))))
        .grant("own", all().rows(mine("owner_id")))
        .grant("any", all());
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["indexed", "bare", "own", "any"])
        .model::<Room>(rooms)
        .model::<Seat>(seats)
        .statement_timeout(PATIENCE)
        .max_rows(1 << 40)
        // What is committed, each test publishes itself.
        .change_stream(broadcast::channel(1).1)
        .build()
        .unwrap()
}

async fn rooms_on_sqlite() -> (crate::SqliteRepository, GraphqlEngine) {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&rooms_registry())
        .await
        .unwrap();
    let engine = rooms_engine(store.pool().clone());
    (store, engine)
}

#[cfg(feature = "postgres")]
async fn rooms_on_postgres(
    name: &str,
) -> Option<(impl Drop, crate::PostgresRepository, GraphqlEngine)> {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let schema = postgres_test_schema("DISTRIBUTED_TEST_POSTGRES_URL", "a review", name);
    let (schema, url) = schema.await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await
        .unwrap();
    crate::PostgresRepository::migrate_pool(&pool)
        .await
        .unwrap();
    let store = crate::PostgresRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&rooms_registry())
        .await
        .unwrap();
    Some((schema, store, rooms_engine(pool)))
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

async fn read_of(
    engine: &GraphqlEngine,
    role: &str,
    user: &str,
    selection: &'static str,
) -> Arc<Shared<PlanRead>> {
    let reader = Reader::open(engine, session(role, user, 0), selection).await;
    let read = compiled(engine, reader);
    while engine.inner.live.plans.len() > 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    read
}

/// What the query shows without the rows that it is routed by.
async fn plainly(read: &PlanRead) -> async_graphql::Value {
    let (inner, query) = (&read.inner, read.plan.query());
    let executed = execute_plan(inner, &inner.pool, true, query, None).await;
    executed.unwrap().value
}

/// What the statement shows that says by which rows `read` is routed, and these.
async fn routed(read: &PlanRead) -> (async_graphql::Value, Option<HeldRows>) {
    let reads = [(read, RequestedLiveResume::Absent)];
    let (mut answers, _) = PlanRead::execute(&reads).await.unwrap();
    let (frame, held) = answers.remove(0);
    (frame.value, held)
}

/// The database does not refuse the statement, nor as many in one as the engine ever
/// puts there, and each of these shows `shown`.
async fn is_not_refused(read: &PlanRead, shown: &async_graphql::Value) {
    let plan = &read.plan;
    let most = most_together(plan.sql.len(), plan.binds.len(), plan.reads_from);
    for together in [1, most.max(1)] {
        let plans = vec![&**plan; together];
        let pool = &read.inner.pool;
        let executed = execute_plans(&read.inner, pool, true, &plans, None).await;
        let (executed, _) = executed.unwrap_or_else(|error| {
            let reads_from = plan.reads_from;
            panic!(
                "{together} that read from {reads_from}: {error}\n{}",
                plan.sql
            )
        });
        assert!(executed.iter().all(|one| one.value == *shown), "{together}");
    }
}

#[derive(Debug, Default)]
struct Seen {
    changes: usize,
    moved: usize,
    woken: usize,
    /// Executions that say which rows they held, and did not watch a table.
    held: usize,
}

/// Commit `changes` one by one: each that alters what `read` shows must wake it.
async fn no_change_is_missed(
    store: &impl ReadModelWritePlanStore,
    heard: &mut broadcast::Receiver<ReadModelChange>,
    read: &PlanRead,
    changes: Vec<TableMutation>,
    seen: &mut Seen,
) {
    for mutation in changes {
        let (before, held) = routed(read).await;
        assert_eq!(before, plainly(read).await, "what is routed shows the same");
        write_to(store, vec![mutation.clone()]).await;
        let mut change = heard.recv().await.unwrap();
        while change.rows.is_empty() {
            change = heard.recv().await.unwrap();
        }
        let moved = plainly(read).await != before;
        let woken = touches(read, &held, &change).await;
        assert!(woken || !moved, "missed {mutation:?}\n{}", read.plan.sql);
        seen.changes += 1;
        seen.moved += usize::from(moved);
        seen.woken += usize::from(woken);
        seen.held += usize::from(held.is_some_and(|held| held.tables.is_empty()));
    }
}

// ---- Far down -------------------------------------------------------------------

/// Ann's 4,800 seats in 800 rooms, six in each. So a list finds all of her rooms.
/// 4,000 more rooms have a seat each, which is hers.
fn a_full_house() -> Vec<TableMutation> {
    let rooms = (0..800).map(|number| room(&format!("r{number:05}"), "ann"));
    let seats = (0..4_800).map(|number| {
        let room = format!("r{:05}", number / 6);
        seat(&format!("s{number:05}"), &room, "ann")
    });
    let more = (1_000..5_000).flat_map(|number| {
        let id = format!("r{number:05}");
        [room(&id, "cat"), seat(&format!("t{number:05}"), &id, "ann")]
    });
    rooms.chain(seats).chain(more).collect()
}

/// Rows that seats and rooms far down follow, as they go and come back.
fn what_shifts_a_far_page() -> Vec<TableMutation> {
    vec![
        // Related rows of skipped seats.
        room("r00005", "ben"),
        room("r00005", "ann"),
        no_room("r00006"),
        room("r00006", "ann"),
        // Skipped seats, which are related rows of skipped rooms.
        seat("s00060", "r04000", "ben"),
        no_seat("s00061"),
        no_seat("s00062"),
        seat("s00061", "r00010", "ann"),
        // One that was not there before.
        seat("s00000a", "r00000", "ann"),
        room("r00000a", "ann"),
        seat("s00000b", "r00000a", "ann"),
        // The last of a skipped room.
        seat("t01001", "r01001", "ben"),
        seat("t01001", "r01001", "ann"),
        seat("t01001", "r01000", "ann"),
    ]
}

/// A page by what related rows make of the root's, in its policy and its `where`,
/// by a column with an index and by one without.
fn far_pages(offset: usize) -> Vec<(&'static str, &'static str)> {
    let page = |role, root: &str, key: &str, only: &str| {
        let text = format!(
            "{{ {root}(offset: {offset}, limit: 2, order_by: [{{ {key}: asc }}]{only}) {{ {key} }} }}"
        );
        (role, leak(text))
    };
    let by_name = r#", where: { room: { name: { _eq: "ann" } } }"#;
    let by_owner = r#", where: { room: { owner_id: { _eq: "ann" } } }"#;
    let by_label = r#", where: { seats: { label: { _eq: "ann" } } }"#;
    let by_both = r#", where: { room: { seats: { label: { _eq: "ann" } } } }"#;
    vec![
        page("indexed", "seats", "seat_id", ""),
        page("any", "rooms", "room_id", by_label),
        page("bare", "seats", "seat_id", ""),
        page("any", "seats", "seat_id", by_owner),
        page("any", "seats", "seat_id", by_name),
        page("any", "seats", "seat_id", by_both),
        page("bare", "rooms", "room_id", ""),
    ]
}

async fn far_down(
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: &GraphqlEngine,
    offsets: &[usize],
    pages: usize,
) {
    for rows in a_full_house().chunks(1_000) {
        write_to(store, rows.to_vec()).await;
    }
    while heard.try_recv().is_ok() {}
    for offset in offsets {
        for (role, selection) in far_pages(*offset).into_iter().take(pages) {
            let read = read_of(engine, role, "ann", selection).await;
            let mut seen = Seen::default();
            let changes = what_shifts_a_far_page();
            no_change_is_missed(store, &mut heard, &read.read, changes, &mut seen).await;
            let (_, held) = routed(&read.read).await;
            let whole = held.map(|held| held.tables);
            println!("{role}: {selection}: {seen:?}, watches {whole:?}");
            assert!(seen.moved >= 4, "{role}: {selection}: {seen:?}");
            // As it was.
            write_to(
                store,
                vec![
                    seat("s00060", "r00010", "ann"),
                    seat("s00062", "r00010", "ann"),
                    no_seat("s00000a"),
                    no_seat("s00000b"),
                    no_room("r00000a"),
                    seat("t01001", "r01001", "ann"),
                ],
            )
            .await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            while heard.try_recv().is_ok() {}
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_related_row_of_a_row_far_before_a_page_moves_it() {
    let (store, engine) = rooms_on_sqlite().await;
    let heard = store.read_model_changes();
    far_down(&store, heard, &engine, &[4_097], 2).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_related_row_of_a_row_far_before_a_page_moves_it_on_postgres() {
    if let Some((_schema, store, engine)) = rooms_on_postgres("live_far_down").await {
        let heard = from_here(store.read_model_changes()).await;
        far_down(&store, heard, &engine, &[4_097], 2).await;
    }
}

/// Also with the rows before the page held, and around the limit.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "takes minutes"]
async fn a_related_row_of_a_row_before_a_page_moves_it_at_any_offset() {
    let (store, engine) = rooms_on_sqlite().await;
    let heard = store.read_model_changes();
    far_down(&store, heard, &engine, &[1_500, 4_096, 4_097], 7).await;
    if let Some((_schema, store, engine)) = rooms_on_postgres("live_any_offset").await {
        let heard = from_here(store.read_model_changes()).await;
        far_down(&store, heard, &engine, &[1_500, 4_096, 4_097], 7).await;
    }
}

/// An empty page at such an offset executes for each change to its table, whoever's
/// the row is, and sends nothing.
#[tokio::test(start_paused = true)]
async fn an_empty_page_far_down_executes_for_every_row_and_sends_nothing() {
    let writes = [of_ben(), vec![folder("a1", "ann", "edited")]].concat();
    for (offset, executed) in [(4_096, [0, 0, 0, 0, 1]), (4_097, [1, 0, 1, 0, 1])] {
        let selection = leak(format!("{{ folders(offset: {offset}) {{ name }} }}"));
        let scene = of_folders(&Scene::new(Vec::new()));
        let executions = executions_of(&scene, "owner", "ann", selection, &writes).await;
        assert_eq!(executions, executed, "{offset}");

        let scene = of_folders(&Scene::new(Vec::new()));
        let work = scene.real("owner", "ann", selection, Duration::ZERO);
        let mut ann = scene.follow("ann", work);
        let first = ann.next().await.unwrap().unwrap();
        for write in &writes {
            scene.commit(vec![write.clone()]);
            let next = tokio::time::timeout(DEBOUNCE * 3, ann.next()).await;
            assert!(next.is_err(), "{offset}: {first} after {write:?}");
        }
    }
}

/// The documentation says that nothing tells of a row which its policy denies by
/// itself, for any `limit` and for an `offset` up to 4,096.
#[tokio::test]
#[ignore = "review finding E, of the documentation: a page is held up to 4,096 rows with those before it, not up to an offset of 4,096"]
async fn a_page_from_an_offset_up_to_4096_does_not_wake_for_denied_rows() {
    let (store, engine) = rooms_on_sqlite().await;
    let mut heard = store.read_model_changes();
    let own = (0..4_200).map(|number| room(&format!("r{number:04}"), "ann"));
    write_to(&store, own.collect()).await;
    write_to(&store, vec![room("x", "ben")]).await;
    let _hers = heard.recv().await.unwrap();
    let denied = heard.recv().await.unwrap();
    let mut woken = Vec::new();
    for (offset, limit) in [(0, 100), (4_000, 95), (4_000, 97), (4_096, 1)] {
        let selection = leak(format!(
            "{{ rooms(offset: {offset}, limit: {limit}) {{ room_id }} }}"
        ));
        let read = read_of(&engine, "own", "ann", selection).await;
        let (shown, held) = routed(&read.read).await;
        let shown = shown.to_string().matches("room_id").count();
        let tables = held.as_ref().map(|held| held.tables.clone());
        println!("offset {offset}, limit {limit}, {shown} shown: watches {tables:?}");
        if touches(&read.read, &held, &denied).await {
            woken.push((offset, limit));
        }
    }
    assert!(woken.is_empty(), "{woken:?}");
}

/// A read holds 4,096 rows, those of the page and those before it together. Up to
/// there a denied row does not wake it, and from there on each row of the table does.
#[tokio::test]
async fn a_page_wakes_for_denied_rows_once_it_ends_below_the_4096th_row() {
    let (store, engine) = rooms_on_sqlite().await;
    let mut heard = store.read_model_changes();
    let own = (0..4_200).map(|number| room(&format!("r{number:04}"), "ann"));
    write_to(&store, own.collect()).await;
    write_to(&store, vec![room("x", "ben")]).await;
    let _hers = heard.recv().await.unwrap();
    let denied = heard.recv().await.unwrap();
    for (offset, limit, wakes) in [
        (4_000, 96, false),
        (4_000, 97, true),
        (4_095, 1, false),
        (4_095, 2, true),
        (4_096, 1, true),
    ] {
        let selection = leak(format!(
            "{{ rooms(offset: {offset}, limit: {limit}) {{ room_id }} }}"
        ));
        let read = read_of(&engine, "own", "ann", selection).await;
        let (_, held) = routed(&read.read).await;
        let woken = touches(&read.read, &held, &denied).await;
        assert_eq!(woken, wakes, "{selection}");
    }
}

/// A condition on related rows, as a client may write one.
fn a_condition(dice: &mut Dice, of_room: bool, depth: u64) -> String {
    let inner = |dice: &mut Dice| match depth {
        0 => String::new(),
        _ => a_condition(dice, of_room, depth - 1),
    };
    let column = match (of_room, dice.below(3)) {
        (true, 0) => "owner_id",
        (true, 1) => "room_id",
        (true, _) => "name",
        (false, 0) => "label",
        (false, 1) => "seat_id",
        (false, _) => "holder_id",
    };
    let compare = ["_eq", "_neq", "_gt", "_like"][dice.below(4) as usize];
    let value = ["ann", "ben", "r01", "s01%"][dice.below(4) as usize];
    let plain = format!(r#"{{ {column}: {{ {compare}: "{value}" }} }}"#);
    if depth == 0 {
        return plain;
    }
    match dice.below(6) {
        0 => plain,
        1 => format!("{{ _not: {} }}", inner(dice)),
        2 => format!("{{ _or: [{}, {}] }}", inner(dice), inner(dice)),
        3 => format!("{{ _and: [{}, {}] }}", inner(dice), inner(dice)),
        _ => {
            let related = if of_room { "seats" } else { "room" };
            let inner = a_condition(dice, !of_room, depth - 1);
            format!("{{ {related}: {inner} }}")
        }
    }
}

/// Each policy compares an indexed column with the claim. Then no condition that a
/// client writes on related rows wakes their read for a row denied by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_index_of_what_each_policy_compares_serves_any_condition() {
    let (store, engine) = rooms_on_sqlite().await;
    let mut heard = store.read_model_changes();
    let mut dice = dice(seed());
    let who = |dice: &mut Dice| ["ann", "ben", "cat"][dice.below(3) as usize];
    let (mut woken, mut moved, mut denied) = (0, 0, 0);
    let mut owners = BTreeMap::new();
    for _ in 0..rounds(60) {
        let only = a_condition(&mut dice, true, 4);
        let (offset, limit) = (dice.below(3), 1 + dice.below(5));
        let below = [
            "",
            "seats(offset: 1) { label }",
            "seats_aggregate { aggregate { count } }",
        ];
        let below = below[dice.below(3) as usize];
        let selection = leak(format!(
            "{{ rooms(offset: {offset}, limit: {limit}, where: {only}) {{ room_id {below} }} }}"
        ));
        let read = read_of(&engine, "own", "ann", selection).await;
        for _ in 0..12 {
            let owner = who(&mut dice);
            let (id, room_id) = (dice.below(20), format!("r{:02}", dice.below(8)));
            let mutation = match id {
                0..8 => room(&format!("r{id:02}"), owner),
                _ => seat(&format!("s{:02}", id - 8), &room_id, owner),
            };
            let (before, held) = routed(&read.read).await;
            let was_hers = owners.insert(id, owner) == Some("ann");
            write_to(&store, vec![mutation.clone()]).await;
            let change = heard.recv().await.unwrap();
            let wakes = touches(&read.read, &held, &change).await;
            let now = plainly(&read.read).await;
            assert!(wakes || now == before, "missed {mutation:?}: {selection}");
            moved += usize::from(now != before);
            if owner != "ann" && !was_hers {
                denied += 1;
                assert!(!wakes, "{mutation:?} wakes {selection}");
            }
            woken += usize::from(wakes);
        }
    }
    println!("{woken} woken, {moved} moved, {denied} denied");
}

// ---- 64 conditions and a page ---------------------------------------------------

/// The most rows that each list of a statement may have.
fn lists(sql: &str) -> Vec<usize> {
    let most = sql.split("CASE WHEN count(*) <= ").skip(1);
    let most = most.map(|rest| rest.split(' ').next().unwrap().parse().unwrap());
    most.collect()
}

/// Rooms of few, and seats in them that few hold, but for `crowd` more that h0 does.
fn a_small_house(dice: &mut Dice, crowd: usize) -> Vec<TableMutation> {
    let rooms = (0..24).map(|number| room(&format!("r{number:02}"), "ann"));
    let mut rows: Vec<_> = rooms.collect();
    rows.extend((0..30).map(|number| {
        let (room, holder) = (dice.below(24), dice.below(70));
        seat(
            &format!("s{number:03}"),
            &format!("r{room:02}"),
            &format!("h{holder}"),
        )
    }));
    rows.extend((0..crowd).map(|number| {
        let room = format!("r{:02}", number % 7);
        seat(&format!("t{number:04}"), &room, "h0")
    }));
    rows
}

fn any_of_the_house(dice: &mut Dice) -> TableMutation {
    let room_id = format!("r{:02}", dice.below(26));
    let seat_id = format!("s{:03}", dice.below(32));
    match dice.below(8) {
        0 => no_room(&room_id),
        1 | 2 => room(&room_id, ["ann", "ben"][dice.below(2) as usize]),
        3 => no_seat(&seat_id),
        _ => seat(&seat_id, &room_id, &format!("h{}", dice.below(70))),
    }
}

/// A page of rooms that any of `conditions` admits, each with a list of its own.
fn page_by_conditions(dice: &mut Dice, conditions: u64) -> &'static str {
    let conditions: Vec<_> = (0..conditions)
        .map(|number| format!(r#"{{ seats: {{ holder_id: {{ _eq: "h{number}" }} }} }}"#))
        .collect();
    let (offset, limit) = (1 + dice.below(8), 1 + dice.below(4));
    let order = ["room_id: asc", "room_id: desc", "owner_id: desc"][dice.below(3) as usize];
    let below = [
        "",
        "seats(limit: 2) { label }",
        "seats(offset: 1) { seat_id }",
    ];
    let below = below[dice.below(3) as usize];
    leak(format!(
        "{{ rooms(offset: {offset}, limit: {limit}, order_by: [{{ {order} }}], where: {{ _or: [{}] }}) {{ room_id {below} }} }}",
        conditions.join(", ")
    ))
}

async fn pages_by_many_conditions(
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: &GraphqlEngine,
    pages: usize,
) {
    let mut dice = dice(seed());
    let mut seen = Seen::default();
    let mut most = 0;
    for page in 0..pages {
        // Sometimes one of the lists cannot have all that it found.
        let crowd = if page % 4 == 3 { 260 } else { 0 };
        let mut rows = a_small_house(&mut dice, crowd);
        if crowd == 0 {
            rows.extend((0..260).map(|number| no_seat(&format!("t{number:04}"))));
        }
        write_to(store, rows).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        while heard.try_recv().is_ok() {}
        let conditions = if page == 0 { 64 } else { 61 + dice.below(5) };
        let selection = page_by_conditions(&mut dice, conditions);
        let read = read_of(engine, "any", "ann", selection).await;
        let lists = lists(&read.read.plan.sql);
        assert!(lists.len() <= 65, "{} lists: {selection}", lists.len());
        assert!(lists.iter().sum::<usize>() <= 4 * 4_096, "{lists:?}");
        most = most.max(lists.len());
        is_not_refused(&read.read, &routed(&read.read).await.0).await;
        let changes = (0..12).map(|_| any_of_the_house(&mut dice)).collect();
        no_change_is_missed(store, &mut heard, &read.read, changes, &mut seen).await;
    }
    println!("{pages} pages, up to {most} lists: {seen:?}");
    assert_eq!(most, 65);
    assert!(seen.moved > 0 && seen.held > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_by_64_conditions_misses_nothing() {
    let (store, engine) = rooms_on_sqlite().await;
    let heard = store.read_model_changes();
    pages_by_many_conditions(&store, heard, &engine, rounds(12)).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_by_64_conditions_misses_nothing_on_postgres() {
    if let Some((_schema, store, engine)) = rooms_on_postgres("live_64_conditions").await {
        let heard = from_here(store.read_model_changes()).await;
        pages_by_many_conditions(&store, heard, &engine, rounds(6)).await;
    }
}

// ---- What SQLite refuses --------------------------------------------------------

/// A query of rooms with many lists, counts and conditions, as chance has it.
fn a_wide_read(dice: &mut Dice) -> &'static str {
    fn below(dice: &mut Dice, of_room: bool, depth: u64, wide: u64) -> String {
        let mut text = String::new();
        for number in 0..1 + dice.below(wide) {
            let paged = ["", "(limit: 2)", "(offset: 1)", "(offset: 2, limit: 1)"];
            let paged = paged[dice.below(4) as usize];
            let asked = [
                "(where: { room: { owner_id: { _eq: \"ann\" } } })",
                "(where: { holder_id: { _neq: \"h1\" } })",
            ][dice.below(2) as usize];
            let deeper = match depth {
                0 => String::new(),
                _ => below(dice, !of_room, depth - 1, 2),
            };
            text.push_str(&match (of_room, dice.below(4)) {
                (true, 0) => {
                    format!(
                        " a{depth}_{number}: seats_aggregate{asked} {{ aggregate {{ count }} }}"
                    )
                }
                (true, 1) => format!(" b{depth}_{number}: seats{asked} {{ label {deeper} }}"),
                (true, _) => format!(" c{depth}_{number}: seats{paged} {{ seat_id {deeper} }}"),
                (false, _) => format!(" d{depth}_{number}: room {{ name {deeper} }}"),
            });
        }
        text
    }
    let wide = 2 + dice.below(20);
    let depth = dice.below(4);
    let below = below(dice, true, depth, wide);
    let conditions = dice.below(12);
    let conditions: Vec<_> = (0..conditions)
        .map(|number| format!(r#"{{ seats: {{ holder_id: {{ _eq: "h{number}" }} }} }}"#))
        .collect();
    let only = match conditions.is_empty() {
        true => String::new(),
        false => format!(
            r#", where: {{ _or: [{{ name: {{ _neq: "" }} }}, {}] }}"#,
            conditions.join(", ")
        ),
    };
    let offset = dice.below(3);
    leak(format!(
        "{{ rooms(limit: 3, offset: {offset}{only}) {{ name {below} }} }}"
    ))
}

/// Whatever the compiler routes by row, the database executes, alone and with as
/// many as the engine puts in one statement.
async fn wide_reads(
    store: &impl ReadModelWritePlanStore,
    engine: &GraphqlEngine,
    reads: usize,
) -> [usize; 3] {
    let mut dice = dice(seed());
    write_to(store, a_small_house(&mut dice, 0)).await;
    let (mut by_row, mut by_table, mut close, mut joined) = (0, 0, 0, 0);
    for _ in 0..reads {
        let selection = a_wide_read(&mut dice);
        let reader = tokio::time::timeout(
            Duration::from_secs(60),
            Reader::open(engine, session("any", "ann", 0), selection),
        );
        let Ok(reader) = reader.await else {
            panic!("{selection}");
        };
        let read = compiled(engine, reader);
        let plan = &read.read.plan;
        let (shown, held) = routed(&read.read).await;
        assert_eq!(shown, plainly(&read.read).await, "{selection}");
        is_not_refused(&read.read, &shown).await;
        match &plan.routed {
            Some(_) => {
                assert!(held.is_some(), "{} {selection}", plan.reads_from);
                by_row += 1;
                close += usize::from(plan.reads_from > 900);
                let most = most_together(plan.sql.len(), plan.binds.len(), plan.reads_from);
                joined += usize::from(most > 1);
            }
            None => by_table += 1,
        }
        while engine.inner.live.plans.len() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    println!("{by_row} by row, {close} of them read from more than 900 and {joined} share a statement, {by_table} by table");
    [by_row, by_table, joined]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sqlite_executes_whatever_is_routed_by_row() {
    let (store, engine) = rooms_on_sqlite().await;
    let [by_row, by_table, joined] = wide_reads(&store, &engine, rounds(150)).await;
    assert!(by_row > 0 && by_table > 0 && joined > 0);
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn postgres_executes_whatever_is_routed_by_row() {
    if let Some((_schema, store, engine)) = rooms_on_postgres("live_wide_reads").await {
        let [_, by_table, ..] = wide_reads(&store, &engine, rounds(20)).await;
        assert_eq!(by_table, 0);
    }
}

/// A read of many nested counts is routed by row on PostgreSQL, however many they are.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_of_20_nested_counts_does_not_wake_for_denied_rows_on_postgres() {
    let Some((_schema, here, _there, _follows)) = folders_on_postgres("live_20_counts").await
    else {
        return;
    };
    let engine = folder_engine(here.pool().clone(), broadcast::channel(1).1);
    let mut heard = here.read_model_changes();
    for counts in [13, 14, 15, 20, 40] {
        let lists = (0..counts).map(|number| {
            format!("c{number}: papers(limit: 1) {{ folder {{ papers_aggregate {{ aggregate {{ count }} }} }} }}")
        });
        let lists: Vec<_> = lists.collect();
        let selection = leak(format!(
            "{{ folders(offset: 1) {{ name {} }} }}",
            lists.join(" ")
        ));
        let read = read_of(&engine, "owner", "ann", selection).await;
        let (shown, held) = routed(&read.read).await;
        assert_eq!(shown, plainly(&read.read).await);
        for (denied, wakes) in of_ben()
            .into_iter()
            .map(|denied| (denied, false))
            .chain([(paper("pa", "a2", "ann", "edited"), true)])
        {
            write_to(&here, vec![denied]).await;
            let mut change = heard.recv().await.unwrap();
            while change.rows.is_empty() {
                change = heard.recv().await.unwrap();
            }
            let woken = touches(&read.read, &held, &change).await;
            assert_eq!(woken, wakes, "{counts} counts: {change:?}");
        }
    }
}
