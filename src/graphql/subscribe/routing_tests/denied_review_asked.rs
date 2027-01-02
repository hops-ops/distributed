//! The review of #685: what still wakes a read for a row that its reader may not see,
//! and what an answer of the database costs the engine.

use super::*;

/// As [`clubs_builder`], with policies on the related tables as well: `author` and
/// `place` see their own labels and places, and no club but those that they have a
/// place in. `open_club` sees the talks of open clubs, and no club at all.
fn closed_clubs(pool: impl Into<GraphqlPool>) -> GraphqlEngine {
    let roles = ["author", "place", "open_club"];
    let all = || read().all_columns().aggregations();
    let own = |column: &str| col(column).eq(user());
    let nobody = || col("name").eq("nobody has this name");
    let in_club = || rel("places", own("user_id"));
    let talks = ModelPermissions::new()
        .grant("author", all().rows(own("author_id")))
        .grant("place", all().rows(rel("club", in_club())))
        .grant("open_club", all().rows(rel("club", col("open").eq(true))));
    let clubs = ModelPermissions::new()
        .grant("author", all().rows(in_club()))
        .grant("place", all().rows(in_club()))
        .grant("open_club", all().rows(nobody()));
    fn of_their_own<M>(column: &str) -> ModelPermissions<M> {
        ["author", "place", "open_club"]
            .iter()
            .fold(ModelPermissions::new(), |granted, role| {
                let own = col(column).eq(user());
                granted.grant(*role, read().all_columns().aggregations().rows(own))
            })
    }
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Talk>(talks)
        .model::<Club>(clubs)
        .model::<Place>(of_their_own("user_id"))
        .model::<Label>(of_their_own("owner_id"))
        .model::<TalkLabel>(roles.iter().fold(ModelPermissions::new(), |granted, role| {
            granted.grant(*role, all())
        }))
        .statement_timeout(PATIENCE)
        .change_stream(broadcast::channel(1).1)
        .build()
        .unwrap()
}

/// Ben's commits, of which Ann may see nothing by any policy. Returns those that
/// wake her read.
async fn what_wakes_ann(
    cases: &[(&'static str, &'static str, &'static str, TableMutation)],
) -> Vec<&'static str> {
    let (store, _) = clubs_on_sqlite().await;
    let engine = closed_clubs(store.pool().clone());
    let mut heard = store.read_model_changes();
    let seeded = vec![
        club("c1", "a", 1, true),
        place("c1", "ann", "guest"),
        place("c1", "ben", "chair"),
        talk("t1", "c1", "ann", "first"),
        talk("t2", "c2", "ben", "second"),
        label("l1", "ann"),
        label("l2", "ben"),
        label("l3", "ben"),
        labelled("t1", "l1"),
        labelled("t1", "l3"),
        // Ann has no place there.
        club("c3", "a", 1, true),
        talk("t3", "c3", "ann", "third"),
    ];
    heard_of(&store, &mut heard, seeded.clone()).await;
    let mut woken = Vec::new();
    for (what, role, selection, write) in cases {
        let reader = Reader::open(&engine, session(role, "ann", 0), selection);
        let read = compiled(&engine, reader.await);
        let (before, held) = routed(&read.read).await;
        assert!(held.is_some(), "{what}");
        let change = heard_of(&store, &mut heard, vec![write.clone()]).await;
        let wakes = touches(&read.read, &held, &change).await;
        assert_eq!(before, plainly(&read.read).await, "{what}: Ann sees it");
        println!(
            "{} {role}: {what}: {selection}",
            if wakes { "WAKES" } else { "     " }
        );
        woken.extend(wakes.then_some(*what));
        // As it was.
        let gone: Vec<_> = match key_of(write) {
            (table, key) if table == "talk_labels" => {
                let Some(RowValue::String(label)) = key.get("label_id") else {
                    unreachable!("it names a label");
                };
                match label.as_str() {
                    "l2" => vec![delete_row::<TalkLabel>(&[
                        ("talk_id", "t1"),
                        ("label_id", "l2"),
                    ])],
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        };
        heard_of(&store, &mut heard, [&seeded[..], &gone].concat()).await;
    }
    woken
}

/// The contract (docs/live-query-delivery.md, "What the time of a frame tells") says
/// that nothing tells of a row that the reader may not see, and lists what does all the
/// same. None of these is on the list.
#[tokio::test]
#[ignore = "review finding: a label that Ann may not see, put on her talk, wakes her read of its labels"]
async fn a_row_that_leads_from_a_shown_row_to_a_hidden_one_wakes_nobody() {
    let labels = "{ talks { talk_id labels { label_id } } }";
    let count = "{ talks { labels_aggregate { aggregate { count } } } }";
    let gone = [("talk_id", "t1"), ("label_id", "l3")];
    let woken = what_wakes_ann(&[
        (
            "Ben labels her talk",
            "author",
            labels,
            labelled("t1", "l2"),
        ),
        (
            "Ben takes his label",
            "author",
            labels,
            delete_row::<TalkLabel>(&gone),
        ),
        (
            "Ben labels it, counted",
            "author",
            count,
            labelled("t1", "l2"),
        ),
        ("Ben labels his own", "author", labels, labelled("t2", "l2")),
        ("Ben alters his label", "author", labels, label("l3", "cat")),
    ])
    .await;
    assert!(woken.is_empty(), "{woken:?}");
}

/// The same of the rows by which a policy shows Ann her talks. She may not read them.
#[tokio::test]
#[ignore = "review finding: a write to a hidden related row, by which a reader sees another, wakes their read at once"]
async fn a_hidden_row_by_which_a_reader_sees_another_wakes_nobody_if_it_still_does() {
    let talks = "{ talks { talk_id } }";
    let of_club = "{ talks { talk_id club { name } } }";
    let woken = what_wakes_ann(&[
        (
            "another name of a club",
            "open_club",
            talks,
            club("c1", "b", 1, true),
        ),
        ("her rank", "place", talks, place("c1", "ann", "chair")),
        ("Ben's rank", "place", talks, place("c1", "ben", "guest")),
        (
            "a club nobody asks for",
            "author",
            talks,
            club("c1", "b", 1, true),
        ),
        (
            "a hidden club of hers",
            "author",
            of_club,
            club("c3", "b", 1, true),
        ),
        ("Ben joins", "place", talks, place("c1", "cat", "guest")),
    ])
    .await;
    assert!(woken.is_empty(), "{woken:?}");
}

/// A talk that many may see, once the database has said who they are.
async fn answered(users: usize) -> (GraphqlEngine, Arc<Offer>) {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let seeded = vec![club("c1", "a", 1, false), place("c9", "ann", "guest")];
    heard_of(&store, &mut heard, seeded).await;
    run(store.pool(), many_places("c1", users)).await;
    let _ann = Reader::open(&engine, session("place", "ann", 0), TALKS[0]).await;
    let change = heard_of(&store, &mut heard, vec![talk("t1", "c1", "-", "x")]).await;
    let mut offers = offers(engine.change_hub(), change).await;
    assert_eq!(offers.len(), 2);
    (engine, offers.remove(1))
}

/// Each read that wakes looks at every row of the answer
/// ([`RowRead::shows`](crate::graphql::live_engine::RowRead)), and the engine keeps it
/// for as long as one is behind.
#[tokio::test]
#[ignore = "review finding: an answer has the row once for each reader that it concerns"]
async fn an_answer_has_each_row_once() {
    for users in [1, 100, 4_000, 20_000] {
        let (_engine, answer) = answered(users).await;
        let rows = answer.change.rows["talks"].len();
        println!("{users} users: {rows} rows");
        assert_eq!(rows, 1, "one talk for {users} users");
    }
}

/// Four commits that are not for Ann are asked about. Hers comes next, and who it is
/// for is asked as well, or she waits for as long as those questions take: that says
/// how many people the others concern. At a tick, as before, she would wait for
/// nobody.
#[tokio::test]
#[ignore = "review finding: whom a commit concerns is asked only after what others wait for"]
async fn a_row_of_hers_does_not_wait_for_what_is_asked_of_others() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let hub = engine.change_hub();
    let mut heard = store.read_model_changes();
    let seeded = vec![place("c1", "ann", "guest"), place("c2", "ben", "guest")];
    heard_of(&store, &mut heard, seeded).await;
    let _ann = Reader::open(&engine, session("author_like", "ann", 0), TALKS[0]).await;
    let _ben = Reader::open(&engine, session("place", "ben", 0), TALKS[0]).await;
    let mut asked = Vec::new();
    for other in 0..4 {
        let new = vec![talk(&format!("b{other}"), "c2", "-", "closed")];
        let change = heard_of(&store, &mut heard, new).await;
        let mut engine = lock(&hub.engine);
        engine.publish(change);
        asked.push(engine.ask_now().expect("nobody else asks yet"));
    }
    let hers = vec![talk("a1", "c1", "ann", "open to all")];
    let hers = heard_of(&store, &mut heard, hers).await;
    let mut engine = lock(&hub.engine);
    engine.publish(hers);
    assert!(engine.ask_now().is_some(), "she waits for the others");
}

/// For how long no commit is published and no read looks, while the engine takes in an
/// answer; and what the 1st look at it costs a read that it does not concern.
#[tokio::test]
#[ignore = "a measurement"]
async fn what_an_answer_costs_the_engine() {
    for users in [100, 1_000, 10_000, 60_000] {
        let (store, builder) = clubs_on_sqlite().await;
        let engine = builder.build().unwrap();
        let hub = engine.change_hub();
        let mut heard = store.read_model_changes();
        let seeded = vec![
            club("c1", "a", 1, false),
            club("c9", "a", 1, false),
            place("c9", "ann", "guest"),
            talk("t9", "c9", "-", "x"),
        ];
        heard_of(&store, &mut heard, seeded).await;
        run(store.pool(), many_places("c1", users)).await;
        let reader = Reader::open(&engine, session("place", "ann", 0), TALKS[0]).await;
        let read = compiled(&engine, reader);
        let (_, held) = routed(&read.read).await;
        let body = "x".repeat(1_000);
        let (mut asks, mut takes, mut looks) = (Vec::new(), Vec::new(), Vec::new());
        for round in 0..rounds(10) {
            let awake = hub.changes();
            let new = vec![talk(&format!("n{round}"), "c1", "-", &body)];
            let change = heard_of(&store, &mut heard, new).await;
            lock(&hub.engine).publish(change);
            let questions = lock(&hub.engine).ask_now().unwrap();
            let begun = std::time::Instant::now();
            let answers = hub.database.as_ref().unwrap().answer(&questions).await;
            asks.push(begun.elapsed().as_secs_f64() * 1e3);
            let begun = std::time::Instant::now();
            lock(&hub.engine).answer(&questions, &answers);
            takes.push(begun.elapsed().as_secs_f64() * 1e3);
            assert!(lock(&hub.engine).ask_on().is_none());
            let offers = unseen(hub, &awake);
            let begun = std::time::Instant::now();
            assert!(!read.read.touched_by(&held, offers.last().unwrap()));
            looks.push(begun.elapsed().as_secs_f64() * 1e3);
        }
        let [asks, takes, looks] = [asks, takes, looks].map(|mut took| {
            took.sort_by(f64::total_cmp);
            format!(
                "{:.1} [{:.1}-{:.1}]",
                took[took.len() / 2],
                took[0],
                took[took.len() - 1]
            )
        });
        println!("{users:6} users: {asks} ms to ask, {takes} ms under the lock, {looks} ms for another read to look");
    }
}

/// One reader under each of the 18 policies. What a commit of so many talks takes: the
/// statements, how long the one who commits waits, and how long until each that it
/// concerns has executed.
async fn what_many_rows_cost<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    builder: GraphqlEngineBuilder,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let engine = builder.build().unwrap();
    let mut readers = Vec::new();
    for policy in &POLICIES {
        let ann = session(policy.role, "ann", 7);
        readers.push(Reader::open(&engine, ann, TALKS[0]).await);
    }
    let clubs = (0..50).map(|at| club(&format!("c{at}"), "a", at, false));
    let clubs = clubs.chain((0..50).map(|at| place(&format!("c{at}"), &format!("user {at}"), "x")));
    heard_of(store, &mut heard, clubs.collect()).await;
    for rows in [1, 1, 100, 1_000, 1_024, 1_025, 10_000] {
        let talks = (0..rows).map(|at| {
            let club = format!("c{}", at % 50);
            talk(&format!("r{rows}-{at}"), &club, "-", "closed")
        });
        let change = heard_of(store, &mut heard, talks.collect()).await;
        let begun = std::time::Instant::now();
        let mut published = 0.0;
        let publishes = async {
            engine.change_hub().publish(change);
            published = begun.elapsed().as_secs_f64() * 1e3;
        };
        let ((), ran) = statements(pool, settle(&engine, 1, publishes)).await;
        let settled = begun.elapsed().as_secs_f64() * 1e3;
        let asked = ran.iter().filter(|sql| is_question(sql));
        let longest = asked.clone().map(String::len).max().unwrap_or(0);
        let executed = ran
            .iter()
            .filter(|sql| sql.contains("\"talks\"") && !is_question(sql));
        println!(
            "{rows:6} talks: {} questions of up to {longest} bytes, {} executions, {published:.1} ms to publish, {settled:.0} ms in all",
            asked.count(),
            executed.count(),
        );
        frames(&mut readers);
    }
}

#[tokio::test]
#[ignore = "a measurement"]
async fn what_many_rows_cost_on_sqlite() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&clubs_registry())
        .await
        .unwrap();
    let builder = clubs_builder(pool.clone(), broadcast::channel(1).1);
    what_many_rows_cost(&pool, &store, store.read_model_changes(), builder).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "a measurement"]
async fn what_many_rows_cost_on_postgres() {
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_postgres_pool(&counting, "DISTRIBUTED_TEST_POSTGRES_URL", "live_rows");
    let Some((_schema, pool)) = pool.await else {
        return;
    };
    let store = crate::PostgresRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&clubs_registry())
        .await
        .unwrap();
    let builder = clubs_builder(pool.clone(), broadcast::channel(1).1);
    let heard = from_here(store.read_model_changes()).await;
    what_many_rows_cost(&pool, &store, heard, builder).await;
}

/// A client keeps so many expensive queries open at a time. Ben's commits concern
/// nobody who reads; how many of them wake Ann's read because the database did not say
/// so in time. The pool has 10 connections.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_many_queries_keep_the_database_from_answering_on_postgres() {
    let Some((_schema, store, builder)) = clubs_on_postgres("live_busy").await else {
        return;
    };
    // 5 seconds unless the app says otherwise.
    let builder = builder.statement_timeout(Duration::from_secs(2));
    let engine = Arc::new(builder.build().unwrap());
    let many = "WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 3000) \
                INSERT INTO talks (talk_id, club_id, author_id, title) \
                SELECT 't' || n, 'c' || (n % 3), 'ben', 'x' FROM n";
    run(store.pool(), many.into()).await;
    let mut heard = from_here(store.read_model_changes()).await;
    let clubs = (0..3).map(|at| club(&format!("c{at}"), "a", 1, true));
    let clubs = clubs.chain([club("c9", "a", 1, false), place("c9", "ann", "x")]);
    let clubs = clubs.chain([talk("t9", "c9", "-", "x")]);
    heard_of(&store, &mut heard, clubs.collect()).await;
    let reader = Reader::open(&engine, session("place", "ann", 0), TALKS[0]).await;
    let read = compiled(&engine, reader);
    let (_, held) = routed(&read.read).await;
    // Seconds of counting, and a small answer.
    let expensive = "{ talks(limit: 1000) { club { talks(limit: 30) { club { talks_aggregate { aggregate { count } } } } } } }";
    for queries in [0, 8, 16, 24, 40] {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let clients: Vec<_> = (0..queries)
            .map(|_| {
                let (engine, stop) = (Arc::clone(&engine), Arc::clone(&stop));
                tokio::spawn(async move {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let session = session("open_club", "cat", 0);
                        engine
                            .execute(&session, format!("query {expensive}").into())
                            .await;
                    }
                })
            })
            .collect();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (mut woken, mut took) = (0, Vec::new());
        for round in 0..8 {
            let id = format!("b{queries}-{round}");
            // Nobody knows of it, so nobody may be told.
            let key = key_of(&talk(&id, "c1", "ben", "x")).1;
            let row = Some(RowValues::default());
            let rows = BTreeMap::from([("talks".to_string(), vec![RowChange { key, row }])]);
            let change = ReadModelChange::from(rows);
            let begun = std::time::Instant::now();
            woken += usize::from(touches(&read.read, &held, &change).await);
            took.push(begun.elapsed().as_millis());
        }
        println!("{queries:3} queries at a time: woken by {woken} of 8, answers after {took:?} ms");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        for client in clients {
            client.await.unwrap();
        }
    }
}

/// How PostgreSQL answers, with 1,000,000 places and 1,000,000 talks.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_postgres_answers() {
    let Some((_schema, store, builder)) = clubs_on_postgres("live_explained").await else {
        return;
    };
    let pool = store.pool();
    for sql in [
        "INSERT INTO clubs (club_id, name, level, open) SELECT 'c' || n, 'a', 1, false FROM generate_series(1, 10000) n",
        "INSERT INTO places (club_id, user_id, rank) SELECT 'c' || (n % 9990 + 11), 'user ' || n, 'x' FROM generate_series(1, 1000000) n",
        "INSERT INTO places (club_id, user_id, rank) SELECT 'c1', 'user ' || n, 'x' FROM generate_series(1, 10000) n",
        "INSERT INTO places (club_id, user_id, rank) SELECT 'c2', 'user ' || n, 'x' FROM generate_series(1, 60000) n",
        "INSERT INTO talks (talk_id, club_id, title) SELECT 't' || n, 'c' || (n % 9990 + 11), 'x' FROM generate_series(1, 1000000) n",
        "INSERT INTO talks (talk_id, club_id, title) VALUES ('of 100', 'c100', 'x'), ('of 10000', 'c1', 'x'), ('of 60000', 'c2', 'x')",
        "CREATE INDEX by_club ON talks (club_id)",
        "ANALYZE",
    ] {
        run(pool, sql.into()).await;
    }
    let engine = builder.build().unwrap();
    let hub = engine.change_hub();
    let _ann = Reader::open(&engine, session("place", "ann", 0), TALKS[1]).await;
    for (what, write) in [
        ("a talk of 100", talk("of 100", "c100", "-", "x")),
        ("a talk of 10,000", talk("of 10000", "c1", "-", "x")),
        ("a talk of 60,000", talk("of 60000", "c2", "-", "x")),
        (
            "a place that leads to 100 talks",
            place("c100", "user 89", "x"),
        ),
    ] {
        let (table, key) = key_of(&write);
        let row = Some(RowValues::default());
        let rows = BTreeMap::from([(table, vec![RowChange { key, row }])]);
        lock(&hub.engine).publish(ReadModelChange::from(rows));
        let questions = lock(&hub.engine).ask_now().unwrap();
        let plan = ask(&questions, hub.database.as_ref().unwrap().dialect).unwrap();
        lock(&hub.engine).answer(&questions, &[]);
        assert!(lock(&hub.engine).ask_on().is_none());
        let mut sql = plan.sql.to_string();
        for (at, bind) in plan.binds.iter().enumerate().rev() {
            let BindValue::Text(text) = bind else {
                panic!("{bind:?}");
            };
            sql = sql.replace(&format!("${}", at + 1), &format!("'{text}'"));
        }
        if what == "a talk of 100" {
            println!("{}\n", plan.sql);
        }
        for _ in 0..2 {
            let explain = format!("EXPLAIN (ANALYZE, BUFFERS, COSTS OFF) {sql}");
            let lines: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(explain))
                .fetch_all(pool)
                .await
                .unwrap();
            let lines: Vec<_> = lines.into_iter().map(|(line,)| line).collect();
            println!("== {what}\n{}\n", lines.join("\n"));
        }
    }
}

// ---- One who aims ---------------------------------------------------------------

/// For each policy a change of Ann's own, and one that is not for her.
fn aims_at_policies() -> Vec<Aim> {
    fn own(round: usize) -> TableMutation {
        talk("a1", "c1", "ann", &format!("open {round}"))
    }
    let of_a_talk = |role: &'static str| Aim {
        name: role,
        role,
        aimed: "{ talks(where: { _and: [ALWAYS] }) { title } }".into(),
        key: "talk_id",
        plain: "{ talks { title } }",
        own,
        denied: match role {
            "like" => |round| talk("b1", "c2", "ben", &format!("closed {round}")),
            _ => |round| match round % 8 {
                1 => talk("b1", "c2", "ben", &format!("open {round}")),
                3 => place("c2", "ben", &format!("rank {round}")),
                5 => labelled("b1", &format!("l{}", 2 + round % 4)),
                // Hers, and it leads to nothing.
                _ => place("empty", "ann", &format!("rank {round}")),
            },
        },
    };
    let roles = [
        "author",
        "like",
        "author_like",
        "open_club",
        "level",
        "place",
        "chair",
        "author_or_place",
        "label",
        "label_and_place",
        "two_users",
    ];
    roles.into_iter().map(of_a_talk).collect()
}

fn aimed_at() -> Vec<TableMutation> {
    vec![
        club("c1", "a", 0, true),
        club("c2", "b", 1, false),
        place("c1", "ann", "chair"),
        talk("a1", "c1", "ann", "open"),
        talk("b1", "c2", "ben", "closed"),
        label("l1", "ann"),
        label("l3", "ben"),
        label("l5", "ben"),
        labelled("a1", "l1"),
    ]
}

fn clubs_and_nobodys() -> TableSchemaRegistry {
    let mut registry = clubs_registry();
    registry.register_schema(Nobodys::schema().clone()).unwrap();
    registry
}

async fn aim_at_policies(engine: GraphqlEngine, there: &impl ReadModelWritePlanStore) {
    let only = std::env::var("REVIEW_AIM").unwrap_or_default();
    for aim in aims_at_policies() {
        if only.is_empty() || aim.name == only {
            for near in [false, true] {
                aim_for_real(&engine, there, &aim, 0, near).await;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_one_who_aims_learns_under_each_policy_on_sqlite() {
    let file = File::new();
    let here = crate::SqliteRepository::connect_and_migrate(&file.url())
        .await
        .unwrap();
    let there = crate::SqliteRepository::connect(&file.url()).await.unwrap();
    here.bootstrap_table_schema_for_dev(&clubs_and_nobodys())
        .await
        .unwrap();
    write_to(&here, aimed_at()).await;
    let changes = from_here(here.read_model_changes()).await;
    let engine = clubs_builder(here.pool().clone(), changes).build().unwrap();
    aim_at_policies(engine, &there).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_one_who_aims_learns_under_each_policy_on_postgres() {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let variable = "DISTRIBUTED_TEST_POSTGRES_URL";
    let schema = postgres_test_schema(variable, "one who aims", "live_aims_at");
    let Some((_schema, url)) = schema.await else {
        return;
    };
    let connect = || {
        sqlx::postgres::PgPoolOptions::new()
            .max_connections(20)
            .connect(&url)
    };
    let pool = connect().await.unwrap();
    crate::PostgresRepository::migrate_pool(&pool)
        .await
        .unwrap();
    let here = crate::PostgresRepository::new(pool.clone());
    let there = crate::PostgresRepository::new(connect().await.unwrap());
    here.bootstrap_table_schema_for_dev(&clubs_and_nobodys())
        .await
        .unwrap();
    write_to(&here, aimed_at()).await;
    let changes = from_here(here.read_model_changes()).await;
    let engine = clubs_builder(pool, changes).build().unwrap();
    aim_at_policies(engine, &there).await;
}

/// What the process holds, in MiB.
fn resident() -> f64 {
    let pid = std::process::id().to_string();
    let ps = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap();
    let kilobytes = String::from_utf8(ps.stdout).unwrap();
    kilobytes.trim().parse::<f64>().unwrap() / 1024.0
}

/// What the engine keeps of its answers while one read is behind, as one is that
/// executes or waits for its tick.
#[tokio::test]
#[ignore = "a measurement"]
async fn what_the_engine_keeps_of_answers() {
    for users in [1, 1_000, 10_000, 60_000] {
        let (store, builder) = clubs_on_sqlite().await;
        let engine = builder.build().unwrap();
        let mut heard = store.read_model_changes();
        let seeded = vec![club("c1", "a", 1, false), place("c9", "ann", "guest")];
        heard_of(&store, &mut heard, seeded).await;
        run(store.pool(), many_places("c1", users)).await;
        let _ann = Reader::open(&engine, session("place", "ann", 0), TALKS[0]).await;
        let behind = engine.change_hub().changes();
        let body = "x".repeat(1_000);
        let before = resident();
        for round in 0..10 {
            let new = vec![talk(&format!("n{round}"), "c1", "-", &body)];
            let change = heard_of(&store, &mut heard, new).await;
            publish(engine.change_hub(), change).await;
        }
        println!(
            "10 talks for {users} users each: {:.0} MiB more",
            resident() - before
        );
        drop(behind);
    }
}
