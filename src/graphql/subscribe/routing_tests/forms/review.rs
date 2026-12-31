//! What a live read may cost the hub, the database and everybody else, and
//! that a read past each of those limits misses nothing.
#![cfg(feature = "sqlite")]

use super::super::review::{run, Live};
use super::*;
use crate::graphql::compile::{
    compile_query, BindValue, QueryPlan, RootKind, SelectionNode, SqlPlan,
};
use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

async fn database() -> (crate::SqliteRepository, GraphqlEngine) {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:").await;
    open_on(store.unwrap()).await
}

async fn open_on(store: crate::SqliteRepository) -> (crate::SqliteRepository, GraphqlEngine) {
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    let engine = engine(store.pool().clone(), store.read_model_changes());
    (store, engine)
}

async fn save(store: &crate::SqliteRepository, rows: Vec<TableMutation>) {
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let plan = TableWritePlan::new(rows.by_ref().take(2_000).collect());
        store.commit_write_plan(plan).await.unwrap();
    }
}

fn node(key: &str, field: &str, args: Json, children: Vec<SelectionNode>) -> SelectionNode {
    let Json::Object(args) = args else {
        unreachable!("arguments are an object");
    };
    SelectionNode {
        response_key: key.into(),
        field_name: field.into(),
        args: args
            .into_iter()
            .map(|(name, value)| (name, Value::from_json(value).unwrap()))
            .collect::<BTreeMap<_, _>>(),
        children,
    }
}

fn leaf(field: &str) -> SelectionNode {
    node(field, field, json!({}), Vec::new())
}

/// `{key}: {relationship}_aggregate(where: …) { aggregate { count } }`
fn count(key: &str, relationship: &str, args: Json) -> SelectionNode {
    let count = node("aggregate", "aggregate", json!({}), vec![leaf("count")]);
    let field = format!("{relationship}_aggregate");
    node(key, &field, args, vec![count])
}

/// The read as its producer opens it.
async fn open_read(engine: &GraphqlEngine, session: &Session, root: SelectionNode) -> Live {
    let inner = &engine.inner;
    let model = match root.field_name.as_str() {
        "posts" => &Post::schema().model_name,
        _ => &Comment::schema().model_name,
    };
    let role = session.get(ROLE_KEY).unwrap();
    let plan = compile_query(inner, session, role, model, RootKind::Live, &root);
    let Ok(QueryPlan::Sql(plan)) = plan else {
        panic!("{:?}", plan.err());
    };
    let changes = engine.change_hub().changes();
    let (shows, held) = run(inner, &plan, "").await;
    Live {
        plan,
        changes,
        held,
        shows,
        about: String::new(),
    }
}

/// The read as a client writes it.
fn written(node: &SelectionNode) -> String {
    fn literal(value: &Json) -> String {
        match value {
            Json::Object(members) => {
                let members = members.iter().map(|(k, v)| format!("{k}: {}", literal(v)));
                format!("{{{}}}", members.collect::<Vec<_>>().join(", "))
            }
            Json::Array(items) => {
                let items: Vec<_> = items.iter().map(literal).collect();
                format!("[{}]", items.join(", "))
            }
            scalar => scalar.to_string(),
        }
    }
    let args: Vec<_> = node
        .args
        .iter()
        .map(|(name, value)| {
            let value = value.clone().into_json().unwrap();
            format!("{name}: {}", literal(&value))
        })
        .collect();
    let args = match args.is_empty() {
        true => String::new(),
        false => format!("({})", args.join(", ")),
    };
    let children: Vec<_> = node.children.iter().map(written).collect();
    let children = match children.is_empty() {
        true => String::new(),
        false => format!(" {{ {} }}", children.join(" ")),
    };
    format!("{}: {}{args}{children}", node.response_key, node.field_name)
}

/// The read as a subscriber opens it.
async fn subscribe(engine: &GraphqlEngine, session: &Session, root: &SelectionNode) -> Reader {
    let selection: &'static str = Box::leak(format!("{{ {} }}", written(root)).into_boxed_str());
    Reader::open(engine, session.clone(), selection).await
}

/// `posts` posts with `comments` comments each.
pub(super) fn busy_posts(posts: usize, comments: usize) -> Vec<TableMutation> {
    (0..posts)
        .flat_map(|p| {
            let id = format!("p{p:04}");
            let of_post = {
                let id = id.clone();
                (0..comments).map(move |c| comment(&format!("{id}-{c:04}"), &id, "u", false, "x"))
            };
            std::iter::once(post(&id, "u", "first")).chain(of_post)
        })
        .collect()
}

/// The result of `plan` as the database returns it, and how many steps its
/// virtual machine took to find it.
async fn answer(store: &crate::SqliteRepository, plan: &SqlPlan) -> (String, u64) {
    let mut query = sqlx::query_scalar(sqlx::AssertSqlSafe(plan.sql.to_string()));
    for bind in &plan.binds {
        query = match bind {
            BindValue::I64(value) => query.bind(*value),
            BindValue::Text(value) => query.bind(value.clone()),
            other => panic!("{other:?}"),
        };
    }
    let mut connection = store.pool().acquire().await.unwrap();
    let steps = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&steps);
    let mut handle = connection.lock_handle().await.unwrap();
    handle.set_progress_handler(1, move || {
        count.fetch_add(1, Ordering::Relaxed);
        true
    });
    drop(handle);
    let text = query.fetch_one(&mut *connection).await.unwrap();
    let mut handle = connection.lock_handle().await.unwrap();
    handle.remove_progress_handler();
    (text, steps.load(Ordering::Relaxed))
}

/// The tables any change to which wakes the read. None: it is routed by row.
fn whole(live: &Live) -> BTreeSet<&str> {
    let held = live.held.as_ref().expect("the read is routed");
    held.tables.iter().map(String::as_str).collect()
}

/// What a page of 100 posts counts is more than a read may hold. The database
/// stops counting it there, and no more is returned than the query returns.
#[tokio::test]
async fn a_live_count_asks_for_no_more_rows_than_it_may_hold() {
    let (store, engine) = database().await;
    save(&store, busy_posts(100, 1_100)).await;
    let counts = (0..3).map(|n| count(&format!("n{n}"), "comments", json!({})));
    let root = node("posts", "posts", json!({}), counts.collect());
    let admin = session("admin", "ann", 0);
    let read = open_read(&engine, &admin, root).await;
    assert_eq!(whole(&read), ["comments"].into(), "the posts are held");
    let (routed, steps) = answer(&store, &read.plan).await;
    let (query, of_query) = answer(&store, read.query()).await;
    let keys = routed.matches("[\"p").count();
    println!(
        "the query returns {} bytes in {of_query} steps, its routed form {} bytes with {keys} \
         hidden rows in {steps} steps",
        query.len(),
        routed.len()
    );
    assert_eq!(keys, 0, "hidden rows that are too many to hold");
    assert!(steps < of_query * 2, "{steps} steps instead of {of_query}");
}

/// A list of 64 values, 1,000 rows held and 20 fields do not multiply to what
/// one subscription has indexed under the lock that every commit and every
/// other read takes.
#[tokio::test]
async fn a_read_waits_on_a_bounded_number_of_topics() {
    let (store, engine) = database().await;
    save(&store, busy_posts(1_000, 0)).await;
    let counts = (0..20).map(|n| {
        let bodies: Vec<_> = (0..64).map(|v| format!("{n}-{v}")).collect();
        let args = json!({ "where": { "body": { "_in": bodies } } });
        count(&format!("n{n}"), "comments", args)
    });
    let root = node(
        "posts",
        "posts",
        json!({ "limit": 1_000 }),
        counts.collect(),
    );
    let admin = session("admin", "ann", 0);
    // The engine accepts it from a client.
    drop(subscribe(&engine, &admin, &root).await);
    let read = open_read(&engine, &admin, root).await;
    assert!(read.held.is_some());
    let started = std::time::Instant::now();
    let interest = read.interest();
    let made = started.elapsed();
    let topics = format!("{interest:?}").matches("Topic(").count();
    println!("{topics} topics, made in {made:?}");
    let started = std::time::Instant::now();
    assert!(read.changes.next(&interest).now_or_never().is_none());
    println!("indexed under the hub's lock in {:?}", started.elapsed());
    assert!(topics < 8_192, "{topics} topics for one subscription");
    assert!(whole(&read).is_empty(), "it is routed by row");
}

/// 512 forms of a client's `where` on one table, with 64 alternatives each,
/// add nothing to what a row that somebody writes to it is held against.
#[tokio::test]
async fn a_client_does_not_decide_what_a_commit_costs() {
    let (store, engine) = database().await;
    save(&store, busy_posts(1, 0)).await;
    let rows: Vec<_> = (0..200)
        .map(|n| {
            let mut row = RowValues::new();
            let id = RowValue::String(format!("c{n}"));
            row.insert("comment_id", id.clone());
            row.insert("post_id", RowValue::String("elsewhere".into()));
            row.insert("author_id", RowValue::String("u".into()));
            row.insert("hidden", RowValue::Bool(false));
            row.insert("body", RowValue::String("x".into()));
            RowChange {
                key: RowKey::new([("comment_id", id)]),
                row: Some(row),
            }
        })
        .collect();
    let mut change = ReadModelChange::new(["comments"]);
    change.rows.insert("comments".into(), rows);
    // The lookups each written row goes through, and the time that takes.
    let cost = |engine: &GraphqlEngine| {
        let publish = |_| {
            let started = std::time::Instant::now();
            engine.change_hub().publish(change.clone());
            started.elapsed()
        };
        let fastest = (0..5).map(publish).min().unwrap();
        let lookups = lock(&engine.change_hub().engine).lookups("comments");
        (lookups, fastest)
    };
    let admin = session("admin", "ann", 0);
    let plain = node(
        "posts",
        "posts",
        json!({}),
        vec![count("n", "comments", json!({}))],
    );
    let _one = subscribe(&engine, &admin, &plain).await;
    let (alone, took) = cost(&engine);

    // Four subscriptions of 128 counts: each count a form of its own.
    let mut reads = Vec::new();
    for read in 0..4 {
        let counts = (0..128).map(|n| {
            let form = read * 128 + n;
            // `form` in base two decides which operators the filter has.
            let mut all: Vec<_> = (0..9)
                .map(|bit| match form >> bit & 1 {
                    0 => json!({ "author_id": { "_neq": "a" } }),
                    _ => json!({ "author_id": { "_gt": "a" } }),
                })
                .collect();
            let bodies: Vec<_> = (0..64).map(|v| v.to_string()).collect();
            all.push(json!({ "body": { "_in": bodies } }));
            count(
                &format!("n{n}"),
                "comments",
                json!({ "where": { "_and": all } }),
            )
        });
        let root = node("posts", "posts", json!({ "limit": 1 }), counts.collect());
        reads.push(subscribe(&engine, &admin, &root).await);
    }
    settle(&engine, 0, async {}).await;
    let (crowded, takes) = cost(&engine);
    println!(
        "200 rows of nobody's: {alone} lookups in {took:?} with one read, \
         {crowded} in {takes:?} with five"
    );
    assert_eq!((alone, crowded), (1, 1));
}

/// One equality of a relationship condition names an index and finds every post
/// of one owner; another decides that none of them has the title. Only so many
/// are looked at, however many the owner has.
#[tokio::test]
async fn a_live_read_costs_about_what_its_query_costs() {
    let (store, engine) = database().await;
    let comments = (0..10).map(|n| comment(&format!("c{n}"), &format!("p000{n}"), "u", false, "x"));
    save(&store, comments.collect()).await;
    let post = json!({ "owner_id": { "_eq": "u" }, "title": { "_eq": "rare" } });
    let args = json!({ "where": { "post": post } });
    let root = node("comments", "comments", args, vec![leaf("body")]);
    let mut costs = Vec::new();
    for posts in [2_000, 10_000] {
        save(&store, busy_posts(posts, 0)).await;
        let read = open_read(&engine, &session("admin", "ann", 0), root.clone()).await;
        assert_eq!(whole(&read), ["posts"].into(), "the comments are held");
        let (_, query) = answer(&store, read.query()).await;
        let (_, routed) = answer(&store, &read.plan).await;
        println!("{posts} posts: the query takes {query} steps, its routed form {routed}");
        costs.push(routed);
    }
    assert_eq!(costs[0], costs[1], "what routing adds grows with the table");
    // For each of the 1,025 posts looked at.
    assert!(costs[0] < 30 * 1_025, "{} steps", costs[0]);
}

/// The routed form of a statement has more parameters than the query, and here
/// more than the database allows. The read then executes the query, and wakes
/// for any change to its tables.
#[tokio::test]
async fn a_read_the_database_can_answer_stays_live() {
    let (store, engine) = database().await;
    save(
        &store,
        vec![post("p", "1", "first"), comment("c", "p", "u", false, "x")],
    )
    .await;
    // 17,000 values in lists of at most `max_in_list`.
    let owners = (0..17).map(|list| {
        let ids: Vec<_> = (0..1_000)
            .map(|n| format!("\"{}\"", list * 1_000 + n))
            .collect();
        format!("{{owner_id: {{_in: [{}]}}}}", ids.join(","))
    });
    let owners = owners.collect::<Vec<_>>().join(",");
    let selection = format!("{{ comments(where: {{post: {{_or: [{owners}]}}}}) {{ body }} }}");
    let admin = session("admin", "ann", 0);
    let query = engine
        .execute(&admin, format!("query {selection}").into())
        .await;
    assert_eq!(data(query), json!({ "comments": [{ "body": "x" }] }));
    let selection: &'static str = Box::leak(selection.into_boxed_str());
    let mut live = Reader::open(&engine, admin, selection).await;
    assert_eq!(live.shows, json!({ "comments": [{ "body": "x" }] }));
    for commit in [
        comment("c", "p", "u", false, "y"),
        post("p", "none", "first"),
    ] {
        settle(&engine, 1, save(&store, vec![commit])).await;
        while live.frame() {}
        assert_eq!(live.shows, live.query(&engine).await);
    }
    assert_eq!(live.shows, json!({ "comments": [] }));
}

/// The rows of a resumable frame decide nothing, so the read that goes on from
/// it does not ask for them.
#[tokio::test]
async fn a_read_that_resumes_executes_its_query_alone() {
    let (_store, engine) = database().await;
    let comments = count("comments", "comments", json!({}));
    let root = node("posts", "posts", json!({}), vec![comments]);
    let plan = open_read(&engine, &session("admin", "ann", 0), root)
        .await
        .plan;
    let read = PlanRead {
        inner: Arc::clone(&engine.inner),
        plan,
        role_surface: None,
    };
    let (routed, query) = (&*read.plan.sql, &*read.plan.query().sql);
    assert_ne!(routed, query);
    assert_eq!(read.statement(&RequestedLiveResume::Absent).0, routed);
    assert_eq!(
        read.statement(&super::super::super::tests::cursor(1)).0,
        query
    );
}

/// A statement may fail for want of time or of a connection. The read then
/// executes the query alone, and wakes for any change to its tables until it
/// has executed again: a busy moment must not make every later one busier.
#[tokio::test]
async fn a_read_that_failed_once_is_routed_by_row_again() {
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let (store, engine) = open_on(crate::SqliteRepository::new(pool.clone())).await;
    save(&store, busy_posts(2, 2)).await;
    let selection = "{ posts { comments_aggregate { aggregate { count } } } }";
    let _reader = Reader::open(&engine, session("admin", "ann", 0), selection).await;

    let fails = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let failing = Arc::clone(&fails);
    let mut connection = pool.acquire().await.unwrap();
    let mut handle = connection.lock_handle().await.unwrap();
    handle.set_progress_handler(1, move || !failing.swap(false, Ordering::Relaxed));
    drop(handle);
    drop(connection);

    let executions = |ran: &[String]| ran.iter().filter(|sql| sql.contains("json_")).count();
    let publish = async {
        fails.store(true, Ordering::Relaxed);
        let change = ReadModelChange::new(["comments".to_string()]);
        engine.change_hub().publish(change);
    };
    let ((), ran) = statements(&pool, settle(&engine, 1, publish)).await;
    assert!(
        !fails.load(Ordering::Relaxed),
        "a statement was interrupted"
    );
    assert_eq!(executions(&ran), 1, "the query is executed alone: {ran:?}");
    for (id, expected) in [("n1", 1), ("n2", 0)] {
        let nobodys = save(&store, vec![comment(id, "p9", "u", false, "x")]);
        let ((), ran) = statements(&pool, settle(&engine, 1, nobodys)).await;
        assert_eq!(executions(&ran), expected, "{id}");
    }
}

/// The database takes long and then fails to find the rows a read is routed
/// by; it answers the query alone at once. What the next execution costs is
/// both, so the read is slow.
#[tokio::test]
async fn a_read_is_as_slow_as_what_failed_before_its_query() {
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let (store, engine) = open_on(crate::SqliteRepository::new(pool.clone())).await;
    save(&store, busy_posts(2, 2)).await;
    let selection = "{ posts { comments_aggregate { aggregate { count } } } }";
    let _reader = Reader::open(&engine, session("admin", "ann", 0), selection).await;

    let fails = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let failing = Arc::clone(&fails);
    let mut connection = pool.acquire().await.unwrap();
    let mut handle = connection.lock_handle().await.unwrap();
    handle.set_progress_handler(1, move || {
        let fails = failing.swap(false, Ordering::Relaxed);
        if fails {
            std::thread::sleep(HOLD);
        }
        !fails
    });
    drop(handle);
    drop(connection);

    settle(&engine, 1, async {
        let change = ReadModelChange::new(["comments".to_string()]);
        engine.change_hub().publish(change);
    })
    .await;
    assert!(!fails.load(Ordering::Relaxed), "it was interrupted");
    let company = open_reads(&engine)[0].company.load(Ordering::Relaxed);
    assert!(company <= MOST_TOGETHER / 2, "it may have {company}");
}

/// Exactly at a limit the read is still routed by row; one past it every
/// change to the table it cannot hold wakes it. Neither misses a commit.
#[tokio::test]
async fn a_read_at_its_limits_misses_nothing() {
    let (store, engine) = database().await;
    // Four posts with 1,023 comments: 4 posts and 4,092 counted rows are
    // 4,096 in all.
    save(&store, busy_posts(4, 1_023)).await;
    let read = || {
        let one = vec![count("n", "comments", json!({}))];
        node("posts", "posts", json!({}), one)
    };
    let admin = session("admin", "ann", 0);
    let shows = |live: &Live, post: usize| live.shows[post]["n"]["aggregate"]["count"].clone();

    let mut live = open_read(&engine, &admin, read()).await;
    assert!(whole(&live).is_empty(), "4,096 rows in all are held");
    let check = async |live: &mut Live, mutation: TableMutation| {
        let interest = live.interest();
        assert!(live.changes.next(&interest).now_or_never().is_none());
        save(&store, vec![mutation]).await;
        let offer = tokio::time::timeout(Duration::from_secs(20), live.changes.next(&interest));
        let offer = offer.await.expect("the read is woken").unwrap();
        assert!(live.touched_by(&offer.change));
        live.changes.skip();
        let (shows, held) = run(&engine.inner, &live.plan, "").await;
        (live.shows, live.held) = (shows, held);
    };
    check(&mut live, comment("p0001-one", "p0001", "u", false, "x")).await;
    assert_eq!(shows(&live, 1), json!(1_024));
    assert_eq!(
        whole(&live),
        ["comments"].into(),
        "4,097 rows in all are not"
    );
    check(&mut live, comment("p0002-one", "p0002", "u", false, "x")).await;
    assert_eq!(shows(&live, 2), json!(1_024));
    check(
        &mut live,
        delete(comment("p0000-0000", "p0000", "u", false, "x")),
    )
    .await;
    assert_eq!(shows(&live, 0), json!(1_022));
    check(
        &mut live,
        delete(comment("p0001-one", "p0001", "u", false, "x")),
    )
    .await;
    check(
        &mut live,
        delete(comment("p0002-one", "p0002", "u", false, "x")),
    )
    .await;
    assert!(whole(&live).is_empty(), "4,095 rows are");
    check(
        &mut live,
        delete(comment("p0003-1022", "p0003", "u", false, "x")),
    )
    .await;
    assert_eq!(
        shows(&live, 3),
        json!(1_022),
        "the last row counted is held"
    );

    // One post with more comments than the database is asked for.
    let one = || {
        let one = vec![count("n", "comments", json!({}))];
        node("posts", "posts", json!({ "limit": 1 }), one)
    };
    let more = (0..4_097 - 1_022).map(|n| comment(&format!("x{n}"), "p0000", "u", false, "x"));
    save(&store, more.collect()).await;
    let mut live = open_read(&engine, &admin, one()).await;
    assert_eq!(shows(&live, 0), json!(4_097));
    for (gone, count) in [(0, 4_096), (1, 4_095), (2, 4_094)] {
        let is_whole = if count < 4_095 {
            vec![]
        } else {
            vec!["comments"]
        };
        assert_eq!(whole(&live), BTreeSet::from_iter(is_whole), "{count}");
        let gone = delete(comment(&format!("x{gone}"), "p0000", "u", false, "x"));
        check(&mut live, gone).await;
        assert_eq!(shows(&live, 0), json!(count));
    }
}

/// Conditions of a policy, of the client, on related rows and negated, under
/// every role: what each reader is shown is what it would be told if it asked.
#[tokio::test]
async fn every_reader_is_shown_each_commit() {
    let (store, engine) = database().await;
    let rows = |body: &str| {
        vec![
            post("p1", "ann", "first"),
            post("p2", "ben", "first"),
            comment("c1", "p1", "ben", false, body),
            comment("c2", "p2", "ann", false, body),
            member("m", "p2", "ann"),
        ]
    };
    save(&store, rows("x")).await;
    let selections = [
        "{ posts(where: {title: {_eq: \"second\"}}) { title comments(where: {body: {_eq: \"y\"}}) { body } } }",
        "{ comments(where: {post: {owner_id: {_eq: \"ann\"}}}) { body post { title } } }",
        "{ posts { title comments_aggregate(where: {body: {_in: [\"y\", \"z\"]}}) { aggregate { count } } } }",
        "{ comments(where: {_not: {post: {members: {user_id: {_eq: \"ann\"}}}}}) { body } }",
    ];
    let mut readers = Vec::new();
    for role in ["owner", "member", "author", "admin"] {
        for user in ["ann", "ben"] {
            for selection in selections {
                readers.push(Reader::open(&engine, session(role, user, 0), selection).await);
            }
        }
    }
    let commits = [
        rows("y"),
        vec![post("p1", "ann", "second")],
        vec![post("p1", "ben", "second")],
        vec![delete(member("m", "p2", "ann"))],
        vec![member("m", "p1", "ann")],
        vec![comment("c1", "p2", "ann", true, "z")],
        vec![comment("c3", "p1", "ben", false, "y")],
        vec![delete(post("p1", "", ""))],
        vec![post("p1", "ann", "second")],
    ];
    for commit in commits {
        let written = format!("{commit:?}");
        settle(&engine, 1, save(&store, commit)).await;
        for reader in &mut readers {
            while reader.frame() {}
            assert_eq!(
                reader.shows,
                reader.query(&engine).await,
                "{:?} {} after {written}",
                reader.session,
                reader.selection
            );
        }
    }
}

/// What ties rows to a read that it must not mix up or lose: two conditions of
/// one form with different values, the join row of a many-to-many condition, a
/// condition nested in another, whether an index answers it or not, keys of two
/// columns, and two counts of one relationship, each with its own filter.
#[tokio::test]
async fn each_link_and_condition_is_watched() {
    let first = || {
        vec![
            post("p1", "ann", "first"),
            post("p2", "ben", "first"),
            comment("c1", "p1", "u", false, "x"),
            comment("c2", "p2", "u", false, "x"),
            tag("t1", "one"),
            tagged("p1", "t1"),
            tagged("later", "t1"),
            member("m1", "p1", "ann"),
            vote("v1", "p1", "t1", "ann"),
            vote("v2", "p1", "t2", "ann"),
        ]
    };
    let of_votes = || {
        vec![
            vote("v3", "p1", "t1", "ben"),
            vote("v2", "p1", "t1", "ann"),
            delete(vote("v1", "", "", "")),
        ]
    };
    let either = "{ comments(where: {_or: [{post: {owner_id: {_eq: \"cat\"}}}, \
                  {post: {owner_id: {_eq: \"dan\"}}}]}) { body } }";
    let with_tag = "{ posts(where: {tags: {tag_id: {_eq: \"t1\"}}}) { title } }";
    let nested = "{ comments(where: {post: {title: {_eq: \"first\"}, \
                  members: {user_id: {_eq: \"zed\"}}}}) \
                  { body post { members { member_id } } } }";
    let nested_by_index = "{ comments(where: {post: {post_id: {_eq: \"p1\"}, \
                           members: {user_id: {_eq: \"zed\"}}}}) { body } }";
    let votes = "{ post_tags { tag_id votes { user_id } } }";
    let counted = "{ post_tags { tag_id votes_aggregate { aggregate { count } } } }";
    let two_counts = "{ posts { a: comments_aggregate(where: {author_id: {_eq: \"ann\"}}) \
                      { aggregate { count } } \
                      b: comments_aggregate(where: {author_id: {_eq: \"u\"}}) \
                      { aggregate { count } } } }";
    let voted = "{ post_tags(where: {votes: {user_id: {_eq: \"zed\"}}}) { tag_id } }";
    // A row of nobody's that is written like those that alter the read. The
    // read must not execute for it: one whose statement fails would, and would
    // then show the right rows whatever its links are.
    let cases = [
        (
            either,
            Some(post("p9", "eve", "first")),
            vec![post("p1", "cat", "first"), post("p2", "dan", "first")],
        ),
        (
            with_tag,
            Some(tagged("p9", "t9")),
            vec![
                delete(tagged("p1", "t1")),
                tagged("p2", "t1"),
                post("later", "ann", "first"),
                delete(tag("t1", "one")),
            ],
        ),
        // No index finds a post by its title: any member counts.
        (nested, None, vec![member("m", "p1", "zed")]),
        (
            nested_by_index,
            Some(member("m9", "p9", "eve")),
            vec![member("m", "p1", "zed")],
        ),
        (votes, Some(vote("v9", "p1", "t9", "ben")), of_votes()),
        (counted, Some(vote("v9", "p1", "t9", "ben")), of_votes()),
        (
            two_counts,
            Some(comment("c9", "p9", "u", false, "x")),
            vec![
                comment("c3", "p1", "ann", false, "x"),
                comment("c3", "p1", "u", false, "x"),
                delete(comment("c1", "", "", false, "")),
            ],
        ),
        (
            voted,
            Some(vote("v9", "p1", "t9", "ben")),
            vec![vote("v1", "p1", "t1", "zed")],
        ),
    ];
    let counting = COUNTING.lock().await;
    let executions = |ran: &[String]| ran.iter().filter(|sql| sql.contains("json_")).count();
    for (selection, nobodys, commits) in cases {
        for commit in commits {
            let pool = counted_sqlite_pool(&counting).await;
            let (store, engine) = open_on(crate::SqliteRepository::new(pool.clone())).await;
            save(&store, first()).await;
            let mut reader = Reader::open(&engine, session("admin", "ann", 0), selection).await;
            if let Some(row) = nobodys.clone() {
                let saved = settle(&engine, 1, save(&store, vec![row]));
                let ((), ran) = statements(&pool, saved).await;
                assert_eq!(executions(&ran), 0, "{selection} is not routed by row");
            }
            let before = reader.shows.clone();
            let written = format!("{commit:?}");
            let saved = settle(&engine, 1, save(&store, vec![commit]));
            let ((), ran) = statements(&pool, saved).await;
            assert_eq!(executions(&ran), 1, "{selection} after {written}");
            while reader.frame() {}
            let now = reader.query(&engine).await;
            assert_ne!(before, now, "{selection} after {written}");
            assert_eq!(reader.shows, now, "{selection} after {written}");
        }
    }
}
