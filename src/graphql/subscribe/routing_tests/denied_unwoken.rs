//! That a commit which the reader's row policy denies does not wake their read,
//! whatever the query is, if the row and the claims alone decide the policy. What
//! does not wake a read tells its reader nothing, however they aim.

use super::*;

/// A name in a query that alters nothing but its text, so that the read has ticks
/// of its own.
fn another(text: &str, number: usize) -> &'static str {
    let always = r#"{ post_id: { _neq: "" } }, "#.repeat(number + 1);
    Box::leak(text.replace("ALWAYS", &always).into_boxed_str())
}

/// Every shape of a page, for a role that reads the posts it owns and all that is
/// below them.
const SHAPES: [&str; 9] = [
    "{ posts { title } }",
    "{ posts(offset: 1) { title } }",
    "{ posts(offset: 1, limit: 1) { title comments { body } } }",
    "{ posts(offset: 2, order_by: [{ title: desc }]) { title } }",
    "{ posts(offset: 90) { title } }",
    r#"{ posts(offset: 1, where: { title: { _ilike: "%i%" } }) { title } }"#,
    "{ posts { comments(offset: 1) { body } } }",
    "{ posts(offset: 1) { comments(offset: 1, limit: 1) { body } } }",
    "{ posts { title comments_aggregate { aggregate { count } } } }",
];

/// Ann's posts and Ben's, and comments on each.
fn of_two() -> Vec<TableMutation> {
    let mut rows = Vec::new();
    for (owner, posts) in [("ann", ["a1", "a2", "a3"]), ("ben", ["A0", "a22", "b1"])] {
        for id in posts {
            rows.push(post(id, owner, &format!("title of {id}")));
            rows.extend([1, 2].map(|number| comment(&format!("{id}{number}"), id, "first")));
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

/// How Ann aims: `reads` of hers each have ticks of their own, and the one of
/// `plain` answers her own change at once.
struct Aim {
    role: &'static str,
    /// With `ALWAYS` where a condition goes.
    ticking: &'static str,
    plain: &'static str,
    /// The change of hers in a round, and the one that she may not see.
    own: fn(usize) -> TableMutation,
    denied: fn(usize) -> TableMutation,
}

/// When each of Ann's reads sent a frame, in order.
type Seen = Vec<(u128, usize)>;

/// In each round Ann makes a change of her own, of which the engine hears up to
/// 25 ms later, as from another process. Just before it somebody writes the denied
/// row, in the rounds that `denied` says. What comes to Ann in each round.
async fn aimed(
    scene: &Scene,
    aim: &Aim,
    rounds: usize,
    denied: impl Fn(usize) -> bool,
) -> Vec<Seen> {
    const READS: usize = 32;
    let (send, mut came) = tokio::sync::mpsc::unbounded_channel();
    let ticking = (0..READS).map(|number| another(aim.ticking, number));
    for (number, selection) in ticking.chain([aim.plain]).enumerate() {
        let name = number.to_string();
        let mut stream = scene
            .open(&name, aim.role, "ann", selection, Duration::ZERO)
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
        scene.database.engine.change_hub().publish(heard);
        sleep_until(start + Duration::from_millis(499)).await;
        rows.push(std::iter::from_fn(|| came.try_recv().ok()).collect());
    }
    rows
}

/// Whether one of the reads that wait for ticks showed Ann's change before the
/// plain one did: something else had it execute.
fn is_told(seen: &Seen) -> bool {
    seen.first().is_some_and(|(_, read)| *read < 32)
        && seen.first().map(|(at, _)| at)
            != seen.iter().find(|(_, read)| *read == 32).map(|(at, _)| at)
}

/// The held-out check of #668 told a denied commit by this from one process to
/// another. It works for no row that Ann's policy denies by itself: to her, all is
/// as if it was never written.
#[tokio::test(start_paused = true)]
async fn whoever_aims_learns_nothing_of_a_row_that_their_policy_denies() {
    let aim = Aim {
        role: "owner",
        ticking: "{ posts(offset: 1, where: { _and: [ALWAYS] }) { title } }",
        plain: "{ posts { title } }",
        own: |round| post("a2", "ann", &format!("edit {round}")),
        denied: |round| post("b1", "ben", &format!("secret {round}")),
    };
    const ROUNDS: usize = 12;
    let template = Scene::new(Vec::new());
    let scene = template.again(of_two());
    let without = aimed(&scene, &aim, ROUNDS, |_| false).await;
    let scene = template.again(of_two());
    let with = aimed(&scene, &aim, ROUNDS, |_| true).await;
    assert!(without.iter().all(|seen| seen.len() == 33), "{without:?}");
    assert_eq!(with, without);
}

/// How many of a hundred denied commits the same tells in real time, and how many
/// it imagines: first of those that Ann's policy denies by itself, then of those
/// that it leaves to the database.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement"]
async fn how_often_one_who_aims_learns_of_a_row_that_only_the_database_can_deny() {
    for (name, aim) in [
        (
            "a claim",
            Aim {
                role: "owner",
                ticking: "{ posts(offset: 1, where: { _and: [ALWAYS] }) { title } }",
                plain: "{ posts { title } }",
                own: |round| post("a2", "ann", &format!("edit {round}")),
                denied: |round| post("b1", "ben", &format!("secret {round}")),
            },
        ),
        (
            "like beside a claim",
            Aim {
                role: "author",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "{ posts { title } }",
                own: |round| post("a2", "ann", &format!("public {round}")),
                denied: |round| post("a9", "ann", &format!("draft {round}")),
            },
        ),
        (
            "like alone",
            Aim {
                role: "public",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "{ posts { title } }",
                own: |round| post("a2", "ann", &format!("public {round}")),
                denied: |round| post("b9", "ben", &format!("draft {round}")),
            },
        ),
        (
            "a relationship without an index",
            Aim {
                role: "reader",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "{ posts { title } }",
                own: |round| post("b1", "ben", &format!("edit {round}")),
                denied: |round| post("b2", "ben", &format!("edit {round}")),
            },
        ),
        (
            "a membership that leads to nothing",
            Aim {
                role: "member",
                ticking: "{ posts(where: { _and: [ALWAYS] }) { title } }",
                plain: "{ posts { title } }",
                own: |round| post("b1", "ben", &format!("edit {round}")),
                denied: |round| member("m9", &format!("none {round}"), "ann"),
            },
        ),
    ] {
        let rounds = rounds(100);
        let scene = Scene::new(seeded());
        let told = aimed(&scene, &aim, 2 * rounds, |round| round % 2 == 1).await;
        let of = |odd| {
            let rounds = told.iter().skip(odd).step_by(2);
            rounds.filter(|seen| is_told(seen)).count()
        };
        println!("{name}: {} of {rounds} told, {} imagined", of(1), of(0));
    }
}
