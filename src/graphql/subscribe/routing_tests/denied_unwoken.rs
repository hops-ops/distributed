//! That a commit which the reader's row policy denies does not wake their read,
//! whatever the query is, if the row and the claims alone decide the policy. What
//! does not wake a read tells its reader nothing, however they aim.

use super::*;
use crate::graphql::execute::execute_plan;

/// A name in a query that alters nothing but its text, so that the read has ticks
/// of its own.
fn another(text: &str, number: usize) -> &'static str {
    let always = r#"{ post_id: { _neq: "" } }, "#.repeat(number + 1);
    Box::leak(text.replace("ALWAYS", &always).into_boxed_str())
}

/// Every shape of a page, for a role that reads the posts it owns and all that is
/// below them.
const SHAPES: [&str; 10] = [
    "{ posts { title } }",
    "{ posts(offset: 1) { title } }",
    "{ posts(offset: 1, limit: 1) { title comments { body } } }",
    "{ posts(offset: 2, order_by: [{ title: desc }]) { title } }",
    "{ posts(offset: 90) { title } }",
    r#"{ posts(offset: 1, where: { title: { _ilike: "%i%" } }) { title } }"#,
    "{ posts { comments(offset: 1) { body } } }",
    "{ posts(offset: 1) { comments(offset: 1, limit: 1) { body } } }",
    "{ posts { comments(offset: 1, order_by: [{ comment_id: desc }]) { body } } }",
    "{ posts { title comments_aggregate { aggregate { count } } } }",
];

/// Ann's posts and Ben's, and comments on each.
fn of_two() -> Vec<TableMutation> {
    let mut rows = Vec::new();
    for (owner, posts) in [("ann", ["a1", "a2", "a3"]), ("ben", ["A0", "a22", "b1"])] {
        for id in posts {
            rows.push(post(id, owner, &format!("title of {id}")));
            rows.extend(
                [1, 2].map(|number| comment(&format!("{id}{number}"), id, &number.to_string())),
            );
        }
    }
    rows
}

/// What Ben and Cat do with their posts and below them. None is, was or becomes
/// Ann's.
fn of_others() -> Vec<TableMutation> {
    vec![
        post("a22", "ben", "edited"),
        post("a22", "cat", "given away"),
        post("a11", "ben", "new, between Ann's"),
        delete_row::<Post>(&[("post_id", "A0")]),
        comment("b11", "b1", "edited"),
        comment("b11", "a22", "moved"),
        delete_row::<Comment>(&[("comment_id", "b12")]),
    ]
}

/// How often each read has executed since it was last asked.
fn executions(log: &Log) -> usize {
    std::mem::take(&mut *lock(log)).len()
}

fn logged(scene: &Scene, role: &str, selection: &'static str) -> (Work, Log) {
    let Work::Real(real) = scene.real(role, "ann", selection, Duration::ZERO) else {
        unreachable!("it is a real one");
    };
    let log = Arc::clone(&real.log);
    (Work::Real(real), log)
}

#[tokio::test(start_paused = true)]
async fn a_read_does_not_execute_for_a_row_that_its_policy_denies() {
    for selection in SHAPES {
        let scene = Scene::new(of_two());
        let (work, log) = logged(&scene, "blogger", selection);
        let mut ann = scene.follow("ann", work);
        ann.next().await.unwrap().unwrap();
        assert_eq!(executions(&log), 1);
        for denied in of_others() {
            scene.commit(vec![denied.clone()]);
            tokio::time::sleep(DEBOUNCE * 2).await;
            assert_eq!(executions(&log), 0, "{selection}: {denied:?}");
        }
        // A post that changes hands is the business of both.
        for (owner, whose) in [("ben", "was hers"), ("ann", "is hers")] {
            scene.commit(vec![post("a1", owner, whose)]);
            tokio::time::sleep(DEBOUNCE * 2).await;
            assert_eq!(executions(&log), 1, "{selection}: {whose}");
        }
    }
}

/// Every row of Ann's goes and comes back: one before a page, on it and after it.
#[tokio::test(start_paused = true)]
async fn a_read_shows_its_page_whichever_of_its_rows_go() {
    let ids = ["a1", "a2", "a3"];
    let posts = ids.map(|id| [post(id, "ben", "a title"), post(id, "ann", "its title")]);
    let comments = ids.iter().flat_map(|id| {
        ["1", "2"].map(|number| {
            let key = format!("{id}{number}");
            let gone = delete_row::<Comment>(&[("comment_id", &key)]);
            [gone, comment(&key, id, "again")]
        })
    });
    let changes: Vec<_> = posts.into_iter().chain(comments).flatten().collect();
    for selection in SHAPES {
        let scene = Scene::new(of_two());
        let (work, log) = logged(&scene, "blogger", selection);
        let mut ann = scene.follow("ann", work);
        let mut shown = ann.next().await.unwrap().unwrap();
        let read = scene.database.compile("blogger", "ann", selection);
        for change in &changes {
            scene.commit(vec![change.clone()]);
            tokio::time::sleep(DEBOUNCE * 2).await;
            let last = lock(&log).drain(..).last();
            shown = last.map_or(shown, |(_, shown)| shown);
            let now = scene.database.answer(&read.read);
            assert_eq!(shown, now, "{selection}: {change:?}");
        }
    }
}

/// More rows before the page than a read holds: which of them went is not known,
/// so each change to the table executes it.
#[tokio::test(start_paused = true)]
async fn a_read_that_skips_more_than_it_holds_misses_nothing() {
    const MANY: usize = 4_200;
    let id = |number: usize| format!("a{number:04}");
    let posts = (0..MANY).map(|number| post(&id(number), "ann", "x"));
    let scene = Scene::new(posts.collect());
    let selection = another("{ posts(offset: 4150, limit: 1) { post_id } }", 0);
    let (work, log) = logged(&scene, "blogger", selection);
    let mut ann = scene.follow("ann", work);
    let first = ann.next().await.unwrap().unwrap();
    assert!(first.to_string().contains(&id(4_150)), "{first}");
    executions(&log);

    scene.commit(vec![post("b1", "ben", "denied")]);
    tokio::time::sleep(DEBOUNCE * 2).await;
    assert_eq!(executions(&log), 1);
    scene.commit(vec![delete_row::<Post>(&[("post_id", &id(7))])]);
    let next = ann.next().await.unwrap().unwrap();
    assert!(next.to_string().contains(&id(4_151)), "{next}");
}

/// What the engine is not told may concern anybody, if the database does not tell
/// it either.
#[tokio::test(start_paused = true)]
async fn a_read_executes_for_a_change_that_does_not_tell_whose_row_it_is() {
    let scene = Scene::new(of_two());
    let (work, log) = logged(&scene, "owner", "{ posts(offset: 1) { title } }");
    let mut ann = scene.follow("ann", work);
    ann.next().await.unwrap().unwrap();
    assert_eq!(executions(&log), 1);
    let rebuilt = ReadModelChange::new(["posts"]);
    for change in [rebuilt, ReadModelChange::default()] {
        scene.database.publish(change.clone());
        tokio::time::sleep(DEBOUNCE * 2).await;
        assert_eq!(executions(&log), 1, "{change:?}");
    }
    // The feed between processes leaves long values out.
    for (owner, executes) in [("ben".repeat(1_000), 0), ("ann".into(), 1)] {
        let long = post("b1", &owner, &"edited".repeat(1_000));
        let change = scene.database.commit(vec![long]);
        let mut partial = serde_json::to_value(change).unwrap();
        let row = &mut partial["rows"]["posts"][0]["row"];
        row.as_object_mut().unwrap().remove("owner_id");
        scene
            .database
            .publish(serde_json::from_value(partial).unwrap());
        tokio::time::sleep(DEBOUNCE * 2).await;
        assert_eq!(executions(&log), executes, "{owner}");
    }
}

/// So that they execute together: what a page skips is not in its text.
#[tokio::test(start_paused = true)]
async fn the_pages_of_a_list_have_one_statement() {
    let scene = Scene::new(of_two());
    let pages = [
        "{ posts(offset: 1) { title } }",
        "{ posts(offset: 2) { title } }",
    ];
    let [one, two] = pages.map(|page| scene.database.compile("owner", "ann", page));
    assert_eq!(one.read.plan.sql, two.read.plan.sql);
}

/// A client may ask for related rows by a column without an index. What finds them
/// is then the index of the column that their policy compares.
#[tokio::test(start_paused = true)]
async fn an_index_for_the_policy_of_related_rows_serves_any_condition_on_them() {
    let selection = r#"{ papers(where: { folder: { name: { _eq: "x" } } }) { title } }"#;
    let executed = two::executions_for(selection, &two::of_ben()).await;
    assert_eq!(executed, [0; 4]);
}

/// Folders with so many lists that have a count below each, and so many plain ones.
fn lists(counts: usize, plain: usize) -> &'static str {
    let count = "papers(limit: 1) { folder { papers_aggregate { aggregate { count } } } }";
    let counts = (0..counts).map(|number| format!("c{number}: {count}"));
    let plain = (0..plain).map(|number| format!("p{number}: papers(limit: 1) {{ title }}"));
    let fields: Vec<_> = counts.chain(plain).collect();
    format!("{{ folders(offset: 1) {{ {} }} }}", fields.join(" ")).leak()
}

/// SQLite refuses to read from the result of a query in a statement that has read
/// from 1,000 things before. The compiler knows which ones: every other statement is
/// executed with what routes its read by row, and none is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_read_asks_sqlite_for_what_it_refuses() {
    let scene = two::of_folders(&Scene::new(Vec::new()));
    for (selection, routed) in [
        (lists(14, 0), true),
        (lists(12, 14), true),  // 999
        (lists(11, 20), false), // 1,004
        (lists(15, 0), false),
    ] {
        let read = scene.database.compile("owner", "ann", selection);
        let (inner, plan) = (&read.read.inner, &read.read.plan);
        assert_eq!(plan.routed.is_some(), routed, "{selection}");
        let execution = execute_plan(inner, &inner.pool, true, plan, None);
        run(scene.database.runtime, execution).unwrap();
    }
}

/// And PostgreSQL refuses none.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn postgres_routes_by_row_what_sqlite_refuses() {
    let Some((_schema, _, _, engine)) = two::folders_on_postgres("live_lists").await else {
        return;
    };
    let reader = Reader::open(&engine, session("owner", "ann", 0), lists(20, 0)).await;
    let read = two::compiled(&engine, reader);
    let (inner, plan) = (&read.read.inner, &read.read.plan);
    assert!(plan.routed.is_some());
    execute_plan(inner, &inner.pool, true, plan, None)
        .await
        .unwrap();
}

/// How Ann aims: 32 reads of hers each have ticks of their own, and the one of
/// `plain` answers her own change at once.
struct Aim {
    role: &'static str,
    /// With `ALWAYS` where a condition goes.
    ticking: &'static str,
    /// The role in which she reads `{ posts { title } }` as well.
    plain: &'static str,
    /// The change of hers in a round, and the one that she may not see.
    own: fn(usize) -> TableMutation,
    denied: fn(usize) -> TableMutation,
}

/// When each of Ann's reads sent a frame, in order. The plain one is the last.
type Seen = Vec<(u128, usize)>;

const READS: usize = 32;

/// In each round Ann makes a change of her own, of which the engine hears up to
/// 25 ms later, as from another process. Just before it somebody writes the denied
/// row, in the rounds that `denied` says. What comes to Ann in each round.
async fn aimed(
    scene: &Scene,
    aim: &Aim,
    rounds: usize,
    denied: impl Fn(usize) -> bool,
) -> Vec<Seen> {
    let (send, mut came) = tokio::sync::mpsc::unbounded_channel();
    let ticking = (0..READS).map(|number| (aim.role, another(aim.ticking, number)));
    let plain = (aim.plain, "{ posts { title } }");
    for (number, (role, selection)) in ticking.chain([plain]).enumerate() {
        let name = number.to_string();
        let mut stream = scene
            .open(&name, role, "ann", selection, Duration::ZERO)
            .await;
        let (send, opened) = (send.clone(), scene.opened);
        tokio::spawn(async move {
            while let Some(frame) = stream.next().await {
                frame.unwrap();
                send.send((opened.elapsed().as_millis(), number)).unwrap();
            }
        });
    }
    let mut dice = dice(3);
    let mut rows = Vec::new();
    for round in 0..rounds {
        let start = scene.opened + Duration::from_millis(500 * (round as u64 + 2));
        let own = start + Duration::from_millis(200 + dice.below(100));
        let before = Duration::from_millis(5 + dice.below(90));
        let late = Duration::from_millis(1 + dice.below(25));
        sleep_until(own - before).await;
        if denied(round) {
            scene.commit(vec![(aim.denied)(round)]);
        }
        sleep_until(own).await;
        let heard = scene.database.commit(vec![(aim.own)(round)]);
        sleep_until(own + late).await;
        scene.database.publish(heard);
        sleep_until(start + Duration::from_millis(499)).await;
        rows.push(std::iter::from_fn(|| came.try_recv().ok()).collect());
    }
    rows
}

/// Whether one of the reads that wait for ticks showed Ann's change before the
/// plain one did: something else had it execute.
fn is_told(seen: &Seen) -> bool {
    let plain = seen.iter().find(|(_, read)| *read == READS);
    seen.first().map(|(at, _)| at) < plain.map(|(at, _)| at)
}

/// The held-out check of #668 told a denied commit by this from one process to
/// another. It works for no row that Ann's policy denies by itself: to her, all is
/// as if it was never written.
#[tokio::test(start_paused = true)]
async fn whoever_aims_learns_nothing_of_a_row_that_their_policy_denies() {
    let aim = Aim {
        role: "owner",
        ticking: "{ posts(offset: 1, where: { _and: [ALWAYS] }) { title } }",
        plain: "owner",
        own: |round| post("a2", "ann", &format!("edit {round}")),
        denied: |round| post("b1", "ben", &format!("secret {round}")),
    };
    const ROUNDS: usize = 12;
    let template = Scene::new(Vec::new());
    let scene = template.again(of_two());
    let without = aimed(&scene, &aim, ROUNDS, |_| false).await;
    let scene = template.again(of_two());
    let with = aimed(&scene, &aim, ROUNDS, |_| true).await;
    assert!(
        without.iter().all(|seen| seen.len() == READS + 1),
        "{without:?}"
    );
    assert_eq!(with, without);
}

/// Nor does it work for a row that Ann's policy leaves to the database, which is
/// asked whom the row concerns. Of a hundred, 83 to 95 were told when each executed
/// the reads that it may concern.
#[tokio::test(start_paused = true)]
async fn whoever_aims_learns_nothing_of_a_row_that_the_database_denies() {
    for (name, aim) in [
        (
            "a claim",
            Aim {
                role: "owner",
                ticking: "{ posts(offset: 1, where: { _and: [ALWAYS] }) { title } }",
                plain: "owner",
                own: |round| post("a2", "ann", &format!("edit {round}")),
                denied: |round| post("b1", "ben", &format!("secret {round}")),
            },
        ),
        (
            "like beside a claim",
            Aim {
                role: "author",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "author",
                own: |round| post("a2", "ann", &format!("public {round}")),
                denied: |round| post("a9", "ann", &format!("draft {round}")),
            },
        ),
        (
            "like alone",
            Aim {
                role: "public",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "owner",
                own: |round| post("a2", "ann", &format!("public {round}")),
                denied: |round| post("b9", "ben", &format!("draft {round}")),
            },
        ),
        (
            "a relationship without an index",
            Aim {
                role: "reader",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "member",
                own: |round| post("b1", "ben", &format!("edit {round}")),
                denied: |round| post("b2", "ben", &format!("edit {round}")),
            },
        ),
        (
            "a membership that leads to nothing",
            Aim {
                role: "member",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "member",
                own: |round| post("b1", "ben", &format!("edit {round}")),
                denied: |round| member("m9", &format!("none {round}"), "ann"),
            },
        ),
    ] {
        let rounds = rounds(20);
        let scene = Scene::new(seeded());
        let told = aimed(&scene, &aim, 2 * rounds, |round| round % 2 == 1).await;
        let of = |odd| {
            let rounds = told.iter().skip(odd).step_by(2);
            rounds.filter(|seen| is_told(seen)).count()
        };
        println!("{name}: {} of {rounds} told, {} imagined", of(1), of(0));
        assert_eq!((of(1), of(0)), (0, 0), "{name}");
    }
}

/// What one execution takes with the rows that the page skips, and without.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement"]
async fn what_the_rows_before_a_page_cost() {
    let posts = (0..4_300).map(|number| post(&format!("a{number:04}"), "ann", "title"));
    let scene = Scene::new(posts.collect());
    for selection in [
        "{ posts(offset: 0, limit: 20) { title } }",
        "{ posts(offset: 100, limit: 20) { title } }",
        "{ posts(offset: 1000, limit: 20) { title } }",
        "{ posts(offset: 4000, limit: 20) { title } }",
        "{ posts(offset: 4200, limit: 20) { title } }",
    ] {
        let read = scene.database.compile("owner", "ann", selection);
        let (inner, plan) = (&read.read.inner, &read.read.plan);
        let time = |plan: &SqlPlan| {
            let mut times: Vec<_> = (0..100)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let execution = execute_plan(inner, &inner.pool, true, plan, None);
                    run(scene.database.runtime, execution).unwrap();
                    started.elapsed().as_micros()
                })
                .collect();
            times.sort_unstable();
            times[50]
        };
        let (routed, query) = (time(plan), time(plan.query()));
        println!("{selection}: {routed} us, {query} us as a query");
    }
}
