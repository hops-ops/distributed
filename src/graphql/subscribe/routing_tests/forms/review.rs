//! Independent review of row routing: its declared limits, and what one
//! client's read may cost everybody else.
//!
//! The ignored tests are findings: each fails on this branch. Run them with
//! `cargo test … --lib -- routing_tests::forms::review --ignored --nocapture`.
#![cfg(feature = "sqlite")]

use super::super::review::{run, Live};
use super::*;
use crate::graphql::compile::{
    compile_query, BindValue, QueryPlan, RootKind, SelectionNode, SqlPlan,
};
use crate::graphql::live_engine::all_rows;
use std::collections::BTreeMap;

async fn database() -> (crate::SqliteRepository, GraphqlEngine) {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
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
fn busy_posts(posts: usize, comments: usize) -> Vec<TableMutation> {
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

/// The result of `plan` as the database returns it.
async fn text_of(store: &crate::SqliteRepository, plan: &SqlPlan) -> String {
    let mut query = sqlx::query_scalar(sqlx::AssertSqlSafe(plan.sql.to_string()));
    for bind in &plan.binds {
        query = match bind {
            BindValue::I64(value) => query.bind(*value),
            other => panic!("{other:?}"),
        };
    }
    query.fetch_one(store.pool()).await.unwrap()
}

/// A page of 100 posts that shows three counts of each asks the database for
/// 1,025 keys per count and post before the 4,096 rows a read may hold are
/// counted. `max_rows` (200,000) does not see them either.
#[tokio::test]
#[ignore = "review finding: hidden sets are bounded only after they are read"]
async fn a_live_count_asks_for_no_more_rows_than_it_may_hold() {
    let (store, engine) = database().await;
    save(&store, busy_posts(100, 1_100)).await;
    let counts = (0..3).map(|n| count(&format!("n{n}"), "comments", json!({})));
    let root = node("posts", "posts", json!({}), counts.collect());
    let admin = session("admin", "ann", 0);
    let read = open_read(&engine, &admin, root).await;
    assert!(read.held.is_none(), "it holds too many rows");
    let routed = text_of(&store, &read.plan).await;
    let query = text_of(&store, read.query()).await;
    let keys = routed.matches("[\"p").count();
    println!(
        "the query returns {} bytes, its routed form {} bytes with {keys} hidden rows",
        query.len(),
        routed.len()
    );
    assert!(
        keys <= 2 * 4_096,
        "{keys} hidden rows for a read that may hold 4096"
    );
}

/// One subscription asks for a topic per alternative of its filter, row it
/// holds and field: `(64 × 1,000) × fields`. Each is kept three times, and
/// indexed under the lock every commit and every other read takes.
#[tokio::test]
#[ignore = "review finding: one subscription may ask for millions of topics"]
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
    assert!(topics < 100_000, "{topics} topics for one subscription");
}

/// 512 forms of a client's `where` on one table, with 64 alternatives each,
/// are held against every row anybody writes to it, on the writer's thread
/// or the forwarder's, under the hub's lock.
#[tokio::test]
#[ignore = "review finding: a client decides what every commit costs"]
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
    let time = |engine: &GraphqlEngine| {
        let started = std::time::Instant::now();
        engine.change_hub().publish(change.clone());
        started.elapsed()
    };
    let admin = session("admin", "ann", 0);
    let plain = node(
        "posts",
        "posts",
        json!({}),
        vec![count("n", "comments", json!({}))],
    );
    let _one = subscribe(&engine, &admin, &plain).await;
    let alone = time(&engine);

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
    let crowded = time(&engine);
    println!("200 rows of nobody's: {alone:?} with one read, {crowded:?} with five");
    assert!(
        crowded < alone * 50,
        "four subscriptions make a commit cost {crowded:?} instead of {alone:?}"
    );
}

/// A relationship condition counts as looked up when one equality of it names
/// an index. All rows that equality finds are then read, whatever else the
/// condition asks: here every post of one owner, to learn that none has the
/// title, for ten comments whose posts the query looks up by key.
#[tokio::test]
#[ignore = "review finding: the routed form reads rows the query never looks at"]
async fn a_live_read_costs_about_what_its_query_costs() {
    let (store, engine) = database().await;
    save(&store, busy_posts(50_000, 0)).await;
    let comments = (0..10).map(|n| comment(&format!("c{n}"), &format!("p000{n}"), "u", false, "x"));
    save(&store, comments.collect()).await;
    let post = json!({ "owner_id": { "_eq": "u" }, "title": { "_eq": "rare" } });
    let args = json!({ "where": { "post": post } });
    let root = node("comments", "comments", args, vec![leaf("body")]);
    let read = open_read(&engine, &session("admin", "ann", 0), root).await;
    assert!(read.held.is_some(), "it holds no row at all");
    let time = async |plan: &SqlPlan| {
        let mut fastest = Duration::MAX;
        for _ in 0..5 {
            let started = std::time::Instant::now();
            run(&engine.inner, plan, "").await;
            fastest = fastest.min(started.elapsed());
        }
        fastest
    };
    let (query, routed) = (time(read.query()).await, time(&read.plan).await);
    println!("the query takes {query:?}, its routed form {routed:?}");
    assert!(routed < query * 5, "{routed:?} instead of {query:?}");
}

/// The routed form writes each relationship condition of a `where` at least
/// twice, with its values. A read whose own statement is within the
/// database's limit on parameters can so be refused, and never falls back.
#[tokio::test]
#[ignore = "review finding: the routed form may exceed limits the query keeps"]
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
    let mut live = engine
        .execute_stream(&admin, format!("subscription {selection}").into())
        .boxed();
    let first = live.next().await.unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
}

/// Exactly at a limit the read is still routed by row; one past it every
/// change to its tables wakes it. Neither misses a commit.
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
    assert!(live.held.is_some(), "4,096 rows in all are held");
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
    assert!(live.held.is_none(), "4,097 rows in all are not held");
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
    assert!(live.held.is_some(), "4,093 rows are");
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

    // 1,024 rows in one set, then 1,025.
    let of_first = |live: &Live| shows(live, 0);
    let one = || {
        let one = vec![count("n", "comments", json!({}))];
        node("posts", "posts", json!({ "limit": 1 }), one)
    };
    let mut live = open_read(&engine, &admin, one()).await;
    for (id, count) in [("x1", 1_023), ("x2", 1_024)] {
        check(&mut live, comment(id, "p0000", "u", false, "x")).await;
        assert_eq!(of_first(&live), json!(count));
        assert!(live.held.is_some(), "{count} rows in one set are held");
    }
    check(&mut live, comment("x3", "p0000", "u", false, "x")).await;
    assert_eq!(of_first(&live), json!(1_025));
    assert!(live.held.is_none(), "1,025 are not");
    check(&mut live, delete(comment("x3", "p0000", "u", false, "x"))).await;
    assert_eq!(of_first(&live), json!(1_024));
    assert!(live.held.is_some());
}

/// One client uses up every form a table tells apart; what another then opens
/// is routed by its policy alone, and misses nothing.
#[tokio::test]
async fn a_read_past_the_last_form_misses_nothing() {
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
    let hub = engine.change_hub();
    let mut taken = Vec::new();
    for schema in [Post::schema(), Comment::schema(), Member::schema()] {
        let key = &schema.primary_key.columns[0];
        for n in 0..512_i64 {
            let form = [all_rows(), col(key).neq(n)];
            taken.push(hub.shape(schema, form, Vec::new()));
        }
    }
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

/// Conditions on related rows that a read must not mix up or lose: two of one
/// form with different values, the join row of a many-to-many condition, and a
/// condition nested in one no index answers, on a table the read also selects.
#[tokio::test]
async fn each_relationship_condition_is_watched() {
    let first = || {
        vec![
            post("p1", "ann", "first"),
            post("p2", "ben", "first"),
            comment("c1", "p1", "u", false, "x"),
            comment("c2", "p2", "u", false, "x"),
            tag("t1", "one"),
            tagged("p1", "t1"),
            tagged("later", "t1"),
        ]
    };
    let either = "{ comments(where: {_or: [{post: {owner_id: {_eq: \"cat\"}}}, \
                  {post: {owner_id: {_eq: \"dan\"}}}]}) { body } }";
    let with_tag = "{ posts(where: {tags: {tag_id: {_eq: \"t1\"}}}) { title } }";
    let nested = "{ comments(where: {post: {title: {_eq: \"first\"}, \
                  members: {user_id: {_eq: \"zed\"}}}}) \
                  { body post { members { member_id } } } }";
    let cases = [
        (either, vec![post("p1", "cat", "first")]),
        (either, vec![post("p2", "dan", "first")]),
        (with_tag, vec![delete(tagged("p1", "t1"))]),
        (with_tag, vec![tagged("p2", "t1")]),
        (with_tag, vec![post("later", "ann", "first")]),
        (with_tag, vec![delete(tag("t1", "one"))]),
        (nested, vec![member("m", "p1", "zed")]),
    ];
    for (selection, commit) in cases {
        let (store, engine) = database().await;
        save(&store, first()).await;
        let mut reader = Reader::open(&engine, session("admin", "ann", 0), selection).await;
        let before = reader.shows.clone();
        let written = format!("{commit:?}");
        settle(&engine, 1, save(&store, commit)).await;
        while reader.frame() {}
        let now = reader.query(&engine).await;
        assert_ne!(before, now, "{selection} after {written}");
        assert_eq!(reader.shows, now, "{selection} after {written}");
    }
}
