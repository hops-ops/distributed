//! The second review of #668: that a row which its policy denies by itself wakes
//! no read, what its reader can do about that, and what the rows before a page
//! cost.

use super::*;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("folders")]
struct Folder {
    #[id("folder_id")]
    folder_id: String,
    #[index]
    owner_id: String,
    name: String,
    #[readmodel(has_many = "Paper", foreign_key = "folder_id")]
    papers: Vec<Paper>,
}

/// A policy on `author_id` is decided from the row, so nothing asks for an index
/// of it.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("papers")]
struct Paper {
    #[id("paper_id")]
    paper_id: String,
    #[index]
    folder_id: String,
    author_id: String,
    title: String,
    #[readmodel(belongs_to = "Folder", foreign_key = "folder_id")]
    folder: Option<Box<Folder>>,
}

/// A row that comparisons with a number decide, and whether it is closed.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("docs")]
struct Doc {
    #[id("doc_id")]
    doc_id: String,
    level: i64,
    closed: Option<String>,
}

fn doc(id: &str, level: i64, closed: bool) -> TableMutation {
    let mut doc = put::<Doc>(1, &[("doc_id", id)]);
    let TableMutation::UpsertRow(row) = &mut doc else {
        unreachable!("it puts a row");
    };
    row.values.insert("level", RowValue::I64(level));
    let closed = match closed {
        true => RowValue::String("yes".into()),
        false => RowValue::Null,
    };
    row.values.insert("closed", closed);
    doc
}

/// A policy on [`Doc`], and the rows that it admits to a user who is called 5.
type Decided = (&'static str, fn() -> FilterExpr, fn(i64, bool) -> bool);

/// Every way in which a row and the claims alone decide a policy.
const DECIDED: [Decided; 11] = [
    ("is", || level().eq(five()), |level, _| level == 5),
    ("is_not", || level().neq(five()), |level, _| level != 5),
    ("above", || level().gt(five()), |level, _| level > 5),
    ("from", || level().gte(five()), |level, _| level >= 5),
    ("below", || level().lt(five()), |level, _| level < 5),
    ("up_to", || level().lte(five()), |level, _| level <= 5),
    (
        "among",
        || level().is_in([five(), 7.into()]),
        |level, _| level == 5 || level == 7,
    ),
    (
        "not_among",
        || level().not_in([five(), 7.into()]),
        |level, _| level != 5 && level != 7,
    ),
    ("open", || col("closed").is_null(true), |_, closed| !closed),
    (
        "open_from",
        || level().gte(five()).and(col("closed").is_null(true)),
        |level, closed| level >= 5 && !closed,
    ),
    (
        "not_is_or_open",
        || level().eq(five()).or(col("closed").is_null(true)).not(),
        |level, closed| level != 5 && closed,
    ),
];

fn level() -> crate::graphql::filter::ColRef {
    col("level")
}

fn five() -> crate::graphql::filter::Operand {
    claim("x-user-id").into()
}

fn folder(id: &str, owner: &str, name: &str) -> TableMutation {
    put::<Folder>(1, &[("folder_id", id), ("owner_id", owner), ("name", name)])
}

fn paper(id: &str, folder: &str, author: &str, title: &str) -> TableMutation {
    put::<Paper>(
        1,
        &[
            ("paper_id", id),
            ("folder_id", folder),
            ("author_id", author),
            ("title", title),
        ],
    )
}

/// Ann's folders and Ben's, and a paper in each. Everybody reads their own.
fn folders() -> Vec<TableMutation> {
    vec![
        folder("a1", "ann", "first"),
        folder("a2", "ann", "second"),
        folder("b1", "ben", "third"),
        paper("pa", "a2", "ann", "hers"),
        paper("pb", "b1", "ben", "his"),
    ]
}

fn folder_engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    let of = |column: &str| {
        let own = col(column).eq(claim("x-user-id"));
        read().all_columns().aggregations().rows(own)
    };
    let roles: Vec<_> = DECIDED
        .iter()
        .map(|(role, ..)| *role)
        .chain(["owner"])
        .collect();
    let docs = DECIDED.into_iter();
    let docs = docs.fold(ModelPermissions::new(), |docs, (role, policy, _)| {
        docs.grant(role, read().all_columns().rows(policy()))
    });
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Doc>(docs)
        .model::<Folder>(ModelPermissions::new().grant("owner", of("owner_id")))
        .model::<Paper>(ModelPermissions::new().grant("owner", of("author_id")))
        .statement_timeout(PATIENCE)
        .change_stream(changes)
        .build()
        .unwrap()
}

/// A scene of folders, with the ticks of `template`.
fn of_folders(template: &Scene) -> Scene {
    let mut scene = template.again(Vec::new());
    let database = &scene.database;
    let (silent, changes) = broadcast::channel(1);
    let engine = run(database.runtime, async {
        let mut registry = TableSchemaRegistry::new();
        registry.register_schema(Folder::schema().clone()).unwrap();
        registry.register_schema(Paper::schema().clone()).unwrap();
        registry.register_schema(Doc::schema().clone()).unwrap();
        let store = &database.store;
        store
            .bootstrap_table_schema_for_dev(&registry)
            .await
            .unwrap();
        folder_engine(store.pool().clone(), changes)
    });
    let changes = Mutex::new(database.store.read_model_changes());
    scene.database = Arc::new(Database {
        runtime: database.runtime,
        store: database.store.clone(),
        engine,
        changes,
        _silent: silent,
    });
    scene.commit(folders());
    scene
}

/// How often Ann's read executes for each of `denied`, which are not hers.
async fn executions_for(selection: &'static str, denied: &[TableMutation]) -> Vec<usize> {
    let scene = of_folders(&Scene::new(Vec::new()));
    executions_of(&scene, "owner", "ann", selection, denied).await
}

async fn executions_of(
    scene: &Scene,
    role: &str,
    user: &str,
    selection: &'static str,
    denied: &[TableMutation],
) -> Vec<usize> {
    let log = Log::default();
    let Work::Real(real) = scene.real(role, user, selection, Duration::ZERO) else {
        unreachable!("it is a real one");
    };
    let real = Real {
        log: Arc::clone(&log),
        ..real
    };
    let mut ann = scene.follow("ann", Work::Real(real));
    ann.next().await.unwrap().unwrap();
    let mut executed = Vec::new();
    for denied in denied {
        lock(&log).clear();
        scene.commit(vec![denied.clone()]);
        tokio::time::sleep(DEBOUNCE * 2).await;
        executed.push(lock(&log).len());
    }
    executed
}

/// Ben's work with his folders and papers.
fn of_ben() -> Vec<TableMutation> {
    vec![
        folder("b1", "ben", "edited"),
        paper("pb", "b1", "ben", "edited"),
        folder("b2", "ben", "new"),
        delete_row::<Paper>(&[("paper_id", "pb")]),
    ]
}

/// Whatever comparison denies a row: it wakes the reader if and only if they may see
/// it, before the change or after.
#[tokio::test(start_paused = true)]
async fn a_row_wakes_whom_its_policy_admits_and_nobody_else() {
    let rows = [
        (4, false),
        (5, false),
        (6, false),
        (7, true),
        (5, true),
        (8, true),
        (4, true),
    ];
    for (role, _, admits) in DECIDED {
        let scene = of_folders(&Scene::new(Vec::new()));
        scene.commit(vec![
            doc("d0", 5, false),
            doc("d1", 6, true),
            doc("d2", 4, true),
        ]);
        let writes = rows.map(|(level, closed)| doc("d3", level, closed));
        let selection = "{ docs(offset: 1) { doc_id level } }";
        let executed = executions_of(&scene, role, "5", selection, &writes).await;
        let sees = rows.map(|(level, closed)| admits(level, closed));
        let before = [false].into_iter().chain(sees);
        let wakes: Vec<_> = sees
            .iter()
            .zip(before)
            .map(|(now, before)| *now || before)
            .collect();
        let woken: Vec<_> = executed.iter().map(|executions| *executions > 0).collect();
        assert_eq!(woken, wakes, "{role}: {rows:?}");
    }
}

/// The shapes that the change was made for: none of them executes.
#[tokio::test(start_paused = true)]
async fn a_folder_of_ben_wakes_no_page_of_ann() {
    for selection in [
        "{ folders { name papers { title } } }",
        "{ folders(offset: 1) { name papers(offset: 1) { title } } }",
        "{ papers(offset: 1) { title folder { name } } }",
        r#"{ folders(where: { papers: { folder_id: { _eq: "b1" } } }) { name } }"#,
    ] {
        let executed = executions_for(selection, &of_ben()).await;
        assert_eq!(executed, [0; 4], "{selection}");
    }
}

/// However fast her own rows change.
#[tokio::test(start_paused = true)]
async fn a_read_is_answered_at_once_every_25_ms_at_most() {
    let scene = of_folders(&Scene::new(Vec::new()));
    let log = Log::default();
    let Work::Real(real) = scene.real("owner", "ann", "{ folders { name } }", Duration::ZERO)
    else {
        unreachable!("it is a real one");
    };
    let real = Real {
        log: Arc::clone(&log),
        ..real
    };
    let mut ann = scene.follow("ann", Work::Real(real));
    ann.next().await.unwrap().unwrap();
    tokio::spawn(async move { while ann.next().await.is_some() {} });
    lock(&log).clear();
    for number in 0..500 {
        scene.commit(vec![folder("a1", "ann", &number.to_string())]);
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let executed = lock(&log).len();
    assert!((18..=21).contains(&executed), "{executed} in 500 ms");
}

/// Ann asks for folders by a column of their papers that has no index. Ben's
/// papers are denied to her by themselves, and each commit to one wakes her read.
const BY_TITLE: &str = r#"{ folders(where: { _and: [ALWAYS], _or: [{ name: { _neq: "" } }, { papers: { title: { _eq: "x" } } }] }) { name } }"#;

#[tokio::test(start_paused = true)]
#[ignore = "review finding A: a condition of the client on a relationship without an index wakes for each denied row"]
async fn a_clients_condition_on_a_relationship_does_not_wake_for_denied_rows() {
    let selection = with_name(BY_TITLE, "folder_id", 0);
    let executed = executions_for(selection, &of_ben()).await;
    assert_eq!(executed, [0; 4], "{selection}");
}

/// Ann asks for 14 lists with a count below each. By the sum of `SqlPlan::reads_from`
/// that is above `MOST_READ_FROM`, so no row routes the read: each commit to its
/// tables wakes it. Before #668 both databases routed this one by row, and
/// PostgreSQL any number.
fn with_many_lists() -> String {
    let lists = (0..14).map(|number| {
        format!("p{number}: papers(limit: 1) {{ folder {{ papers_aggregate {{ aggregate {{ count }} }} }} }}")
    });
    let lists: Vec<_> = lists.collect();
    format!(
        "{{ folders(where: {{ _and: [ALWAYS] }}) {{ name {} }} }}",
        lists.join(" ")
    )
}

#[tokio::test(start_paused = true)]
#[ignore = "review finding B: a read of 14 lists is woken by each denied row"]
async fn a_read_of_many_lists_does_not_wake_for_denied_rows() {
    let selection = with_name(&with_many_lists(), "folder_id", 0);
    let executed = executions_for(selection, &of_ben()).await;
    assert_eq!(executed, [0; 4], "14 lists");
}

/// PostgreSQL has no such limit as the one that SQLite has.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "review finding B: a read of 14 lists is woken by each denied row"]
async fn a_read_of_many_lists_does_not_wake_for_denied_rows_on_postgres() {
    let Some((_schema, here, _, engine)) = folders_on_postgres("live_many_lists").await else {
        return;
    };
    let mut changes = here.read_model_changes();
    let selection = with_name(&with_many_lists(), "folder_id", 0);
    let reader = Reader::open(&engine, session("owner", "ann", 0), selection).await;
    let read = compiled(&engine, reader);
    let reads = [(&read.read, RequestedLiveResume::Absent)];
    let (mut answers, _) = PlanRead::execute(&reads).await.unwrap();
    let (_, held) = answers.remove(0);
    for denied in of_ben() {
        write_to(&here, vec![denied]).await;
        let mut change = changes.recv().await.unwrap();
        while change.rows.is_empty() {
            change = changes.recv().await.unwrap();
        }
        assert!(!read.read.touched_by(&held, &change), "{change:?}");
    }
}

/// A page below 64 conditions on related rows. Each has a list of what it found, so
/// that there is no room for the rows before the page, and the table wakes it.
fn with_many_conditions() -> String {
    let conditions =
        (0..64).map(|number| format!(r#"{{ papers: {{ folder_id: {{ _eq: "{number}" }} }} }}"#));
    let conditions: Vec<_> = conditions.collect();
    format!(
        r#"{{ folders(offset: 1, limit: 1, where: {{ _and: [ALWAYS], _or: [{{ name: {{ _neq: "" }} }}, {}] }}) {{ folder_id }} }}"#,
        conditions.join(", ")
    )
}

#[tokio::test(start_paused = true)]
#[ignore = "review finding D: a client that uses up the lists of its read is woken by each denied row"]
async fn a_page_with_many_conditions_does_not_wake_for_denied_rows() {
    let selection = with_name(&with_many_conditions(), "folder_id", 0);
    let executed = executions_for(selection, &of_ben()).await;
    assert_eq!(executed, [0; 4], "64 conditions");
}

/// The rows before a page are those that the client's condition admits, and they
/// move it also when there is no room to hold them. No other test notices if the
/// condition is left out, or the table not watched instead.
#[tokio::test(start_paused = true)]
async fn whichever_row_before_a_page_goes_the_page_moves() {
    let named = r#"{ folders(offset: 1, where: { name: { _eq: "second" } }) { name } }"#;
    for (selection, goes) in [
        (named, "a2"),
        (with_name(&with_many_conditions(), "folder_id", 0), "a1"),
    ] {
        let scene = of_folders(&Scene::new(Vec::new()));
        scene.commit(vec![folder("a3", "ann", "second")]);
        let work = scene.real("owner", "ann", selection, Duration::ZERO);
        let mut ann = scene.follow("ann", work);
        let first = ann.next().await.unwrap().unwrap();
        scene.commit(vec![delete_row::<Folder>(&[("folder_id", goes)])]);
        let frame = tokio::time::timeout(DEBOUNCE * 3, ann.next()).await;
        let frame = frame.unwrap_or_else(|_| panic!("the page without {goes} did not move"));
        assert_ne!(frame.unwrap().unwrap(), first);
    }
}

/// `text` with conditions that alter nothing where it says `ALWAYS`, so that each
/// number has ticks of its own.
fn with_name(text: &str, key: &str, number: usize) -> &'static str {
    let always = format!(r#"{{ {key}: {{ _neq: "" }} }}, "#).repeat(number + 1);
    Box::leak(text.replace("ALWAYS", &always).into_boxed_str())
}

/// `ticks_are_those_of_a_statement_on_a_server` asserts of one pair of servers, and
/// of one of statements, that their ticks differ. One pair in 102 has the same, so it
/// fails in 2 of 100 runs (8 of 500).
#[tokio::test]
#[ignore = "review finding C: a test of the change fails by chance"]
async fn no_two_servers_have_the_same_ticks() {
    let read = Compiled::new(forms().remove(0)).await;
    let read = read.answers(Duration::ZERO);
    let tick = || {
        let server = LiveRegistry::<(), Answers>::new(Arc::new(Semaphore::new(1)));
        let opened = server.queue.opened;
        server.queue.tick(&read, opened) - opened
    };
    let same = (0..2_000).filter(|_| tick() == tick()).count();
    assert_eq!(same, 0, "of 2000 pairs");
}

// ---- What a client makes of it -----------------------------------------------

const AIMED: usize = 32;

/// How Ann aims: 32 reads with ticks of their own, and a plain one. She makes a
/// change of her own in another process, of which the engine hears up to 25 ms
/// later. What woke one of the 32 in between shows it to her before.
struct Aim {
    name: &'static str,
    role: &'static str,
    /// With `ALWAYS` where a condition on `key` goes.
    aimed: String,
    key: &'static str,
    plain: &'static str,
    own: fn(usize) -> TableMutation,
    denied: fn(usize) -> TableMutation,
}

fn by_folder(name: &'static str, aimed: String) -> Aim {
    Aim {
        name,
        role: "owner",
        aimed,
        key: "folder_id",
        plain: "{ folders { name } }",
        own: |round| folder("a2", "ann", &format!("edit {round}")),
        denied: |round| match round % 4 {
            1 => folder("b1", "ben", &format!("secret {round}")),
            _ => paper("pb", "b1", "ben", &format!("secret {round}")),
        },
    }
}

fn page_of_folders() -> Aim {
    let page = "{ folders(offset: 1, where: { _and: [ALWAYS] }) { name } }";
    by_folder("a page", page.to_string())
}

fn aims() -> [Aim; 4] {
    [
        page_of_folders(),
        by_folder("a condition on a relationship", BY_TITLE.to_string()),
        by_folder("14 lists", with_many_lists()),
        by_folder("64 conditions", with_many_conditions()),
    ]
}

impl Aim {
    fn reads(&self) -> impl Iterator<Item = &'static str> + '_ {
        let aimed = (0..AIMED).map(|number| with_name(&self.aimed, self.key, number));
        aimed.chain([self.plain])
    }
}

/// On the paused clock: how many of `rounds` commits that she may not see tell Ann
/// of themselves, and how many she imagines.
async fn told_on_the_paused_clock(aim: &Aim, rounds: usize) -> [usize; 2] {
    let scene = of_folders(&Scene::new(Vec::new()));
    let (send, mut came) = tokio::sync::mpsc::unbounded_channel();
    for (number, selection) in aim.reads().enumerate() {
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
    let mut dice = dice(seed());
    let mut told = [0; 2];
    for round in 0..2 * rounds {
        tokio::time::sleep(Duration::from_millis(300 + dice.below(100))).await;
        while came.try_recv().is_ok() {}
        if round % 2 == 1 {
            scene.commit(vec![(aim.denied)(round)]);
        }
        tokio::time::sleep(Duration::from_millis(5 + dice.below(90))).await;
        let heard = scene.database.commit(vec![(aim.own)(round)]);
        tokio::time::sleep(Duration::from_millis(1 + dice.below(25))).await;
        scene.database.engine.change_hub().publish(heard);
        tokio::time::sleep(Duration::from_millis(150)).await;
        let seen: Vec<_> = std::iter::from_fn(|| came.try_recv().ok()).collect();
        let plain = seen.iter().find(|(_, read)| *read == AIMED).unwrap().0;
        told[round % 2] += usize::from(seen.iter().any(|(at, _)| *at < plain));
    }
    told
}

#[tokio::test(start_paused = true)]
#[ignore = "review findings A, B and D: such a client learns of most denied commits"]
async fn whoever_aims_with_a_query_of_their_choice_learns_nothing_of_a_denied_row() {
    let mut all = Vec::new();
    for aim in aims() {
        let [imagined, told] = told_on_the_paused_clock(&aim, rounds(40)).await;
        println!("{}: {told} told, {imagined} imagined", aim.name);
        all.push((aim.name, told));
    }
    assert!(all.iter().all(|(_, told)| *told == 0), "{all:?}");
}

/// How likely one of `with` is above one of `without`: half of the time if they
/// do not differ.
fn above(with: &[f64], without: &[f64]) -> f64 {
    let pairs = with.iter().flat_map(|with| {
        let without = without.iter();
        without.map(move |without| match with.total_cmp(without) {
            std::cmp::Ordering::Greater => 1.0,
            std::cmp::Ordering::Equal => 0.5,
            std::cmp::Ordering::Less => 0.0,
        })
    });
    pairs.sum::<f64>() / (with.len() * without.len()) as f64
}

/// The same over a real engine with real threads, which hears of both commits
/// through the feed between processes. Before the commits of half of the rounds
/// is one that she may not see, and before the others one to a table that nobody
/// reads. What can she tell by her own frames?
async fn aim_for_real(
    engine: &GraphqlEngine,
    there: &impl ReadModelWritePlanStore,
    aim: &Aim,
    of_ben: usize,
    near: bool,
) {
    let epoch = Instant::now();
    let (send, mut came) = tokio::sync::mpsc::unbounded_channel();
    let mut tasks = tokio::task::JoinSet::new();
    for (number, selection) in aim.reads().enumerate() {
        let mut ann = Reader::open(engine, session(aim.role, "ann", 0), selection).await;
        let send = send.clone();
        tasks.spawn(async move {
            while let Some(frame) = ann.stream.next().await {
                data(frame);
                let _ = send.send((epoch.elapsed().as_secs_f64() * 1_000.0, number));
            }
        });
    }
    for number in 0..of_ben {
        let selection = with_name(&page_of_folders().aimed, "folder_id", 100 + number);
        let mut ben = Reader::open(engine, session("owner", "ben", 0), selection).await;
        tasks.spawn(async move {
            while let Some(frame) = ben.stream.next().await {
                data(frame);
            }
        });
    }
    let mut dice = dice(seed());
    // The gap from the first frame to the half of them, from the change to the
    // plain frame, and to the last.
    let mut seen = [(); 2].map(|()| [(); 3].map(|()| Vec::new()));
    for round in 0..2 * rounds(100) {
        tokio::time::sleep(Duration::from_micros(250_000 + dice.below(100_000))).await;
        while came.try_recv().is_ok() {}
        let denied = match dice.below(2) {
            1 => (1, (aim.denied)(round)),
            _ => (
                0,
                put::<Nobodys>(1, &[("id", "n"), ("text", &format!("{round}"))]),
            ),
        };
        write_to(there, vec![denied.1]).await;
        let after = match near {
            true => dice.below(3_000),
            false => 5_000 + dice.below(90_000),
        };
        tokio::time::sleep(Duration::from_micros(after)).await;
        write_to(there, vec![(aim.own)(round)]).await;
        let made = epoch.elapsed().as_secs_f64() * 1_000.0;
        let mut frames = Vec::new();
        while frames.len() <= AIMED {
            let frame = tokio::time::timeout(Duration::from_secs(5), came.recv()).await;
            frames.push(frame.expect("each read sends a frame").unwrap());
        }
        let plain = frames.iter().find(|(_, read)| *read == AIMED);
        let plain = plain.map_or(f64::NAN, |(at, _)| *at);
        let of = &mut seen[denied.0];
        of[0].push(frames[AIMED / 2].0 - frames[0].0);
        of[1].push(plain - made);
        of[2].push(frames[AIMED].0 - made);
    }
    let [without, with] = &seen;
    print!(
        "{}, {of_ben} of Ben's, {} ({}/{})",
        aim.name,
        if near {
            "at most 3 ms before"
        } else {
            "5 to 95 ms before"
        },
        with[0].len(),
        without[0].len()
    );
    for (index, what) in ["first to half", "plain", "last"].into_iter().enumerate() {
        let (with, without) = (&with[index], &without[index]);
        print!(
            " | {what}: {:.2} ({} ms with, {} without)",
            above(with, without),
            middle(with.clone()),
            middle(without.clone())
        );
    }
    println!();
}

/// A table that no live read has to do with.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("nobodys")]
struct Nobodys {
    #[id("id")]
    id: String,
    text: String,
}

fn folder_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    registry.register_schema(Folder::schema().clone()).unwrap();
    registry.register_schema(Paper::schema().clone()).unwrap();
    registry.register_schema(Nobodys::schema().clone()).unwrap();
    registry.register_schema(Doc::schema().clone()).unwrap();
    registry
}

async fn aim_at(engine: GraphqlEngine, there: &impl ReadModelWritePlanStore) {
    let only = std::env::var("REVIEW_AIM").unwrap_or_default();
    for aim in aims().iter().filter(|aim| aim.name.contains(&only)) {
        for (of_ben, near) in [(0, false), (1, false), (1, true), (30, true)] {
            aim_for_real(&engine, there, aim, of_ben, near).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_one_who_aims_learns_from_a_real_engine_on_sqlite() {
    let file = File::new();
    let here = crate::SqliteRepository::connect_and_migrate(&file.url())
        .await
        .unwrap();
    let there = crate::SqliteRepository::connect(&file.url()).await.unwrap();
    here.bootstrap_table_schema_for_dev(&folder_registry())
        .await
        .unwrap();
    write_to(&here, folders()).await;
    let changes = from_here(here.read_model_changes()).await;
    aim_at(folder_engine(here.pool().clone(), changes), &there).await;
}

/// The folders in PostgreSQL, as two processes see them, and the engine of the
/// first.
#[cfg(feature = "postgres")]
async fn folders_on_postgres(
    name: &str,
) -> Option<(
    impl Drop,
    crate::PostgresRepository,
    crate::PostgresRepository,
    GraphqlEngine,
)> {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let schema = postgres_test_schema("DISTRIBUTED_TEST_POSTGRES_URL", "a review", name);
    let (schema, url) = schema.await?;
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
    here.bootstrap_table_schema_for_dev(&folder_registry())
        .await
        .unwrap();
    write_to(&here, folders()).await;
    let changes = from_here(here.read_model_changes()).await;
    Some((schema, here, there, folder_engine(pool, changes)))
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_one_who_aims_learns_from_a_real_engine_on_postgres() {
    if let Some((_schema, _here, there, engine)) = folders_on_postgres("live_aim").await {
        aim_at(engine, &there).await;
    }
}

// ---- What it costs ------------------------------------------------------------

fn compiled(engine: &GraphqlEngine, reader: Reader) -> Arc<Shared<PlanRead>> {
    let [read] = <[_; 1]>::try_from(open_reads(engine)).ok().unwrap();
    drop(reader);
    read
}

/// What one execution takes with the rows that the page skips, and without, for a
/// list of 20,000 rows that an index orders and one that none does.
async fn what_pages_cost(store: &impl ReadModelWritePlanStore, engine: &GraphqlEngine) {
    for thousand in 0..20 {
        let posts = (0..1_000).map(|number| {
            let number = thousand * 1_000 + number;
            let title = format!("public {}", (number * 7_919) % 20_011);
            post(&format!("a{number:05}"), "ann", &title)
        });
        write_to(store, posts.collect()).await;
    }
    for order in ["post_id", "title"] {
        for offset in [0, 1, 100, 1_000, 4_000, 4_200, 15_000] {
            let selection = format!(
                "{{ posts(offset: {offset}, limit: 20, order_by: [{{ {order}: asc }}]) {{ title }} }}"
            );
            let selection: &'static str = Box::leak(selection.into_boxed_str());
            let reader = Reader::open(engine, session("owner", "ann", 0), selection).await;
            let read = compiled(engine, reader);
            let (inner, plan) = (&read.read.inner, &read.read.plan);
            let mut times = [vec![], vec![]];
            for _ in 0..30 {
                for (index, plan) in [&**plan, plan.query()].into_iter().enumerate() {
                    let started = std::time::Instant::now();
                    let execution =
                        crate::graphql::execute::execute_plan(inner, &inner.pool, true, plan, None);
                    execution.await.unwrap();
                    times[index].push(started.elapsed().as_secs_f64() * 1_000.0);
                }
            }
            let [routed, query] = times;
            println!(
                "by {order}, offset {offset:6}: {} ms, {} ms as a query",
                middle(routed),
                middle(query)
            );
            while engine.inner.live.plans.len() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_pages_cost_on_sqlite() {
    let (store, engine) = sqlite().await;
    what_pages_cost(&store, &engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_pages_cost_on_postgres() {
    if let Some((_schema, store, engine)) = postgres("live_review_pages").await {
        what_pages_cost(&store, &engine).await;
    }
}

/// Bytes of memory that this process has.
fn resident() -> u64 {
    let pid = std::process::id().to_string();
    let ps = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap();
    let kilobytes = String::from_utf8(ps.stdout).unwrap();
    kilobytes.trim().parse::<u64>().unwrap() * 1_024
}

/// What the server keeps for a subscriber who shows one row, by how many come
/// before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_a_page_far_down_keeps_in_memory() {
    let (store, engine) = sqlite().await;
    let posts = (0..5_000).map(|number| post(&format!("a{number:05}"), "ann", "public"));
    write_to(&store, posts.collect()).await;
    for offset in [0, 1_000, 4_000] {
        let mut open = Vec::new();
        let read = |number: usize| {
            let text = format!(
                r#"{{ posts(offset: {offset}, limit: 1, where: {{ title: {{ _neq: "{number}" }} }}) {{ title }} }}"#
            );
            Reader::open(
                &engine,
                session("owner", "ann", 0),
                Box::leak(text.into_boxed_str()),
            )
        };
        for number in 0..20 {
            open.push(read(number).await);
        }
        let before = resident();
        for number in 20..220 {
            open.push(read(number).await);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        println!(
            "offset {offset}: {} bytes a subscriber",
            resident().saturating_sub(before) / 200
        );
    }
}

/// One commit to 1,000 tables, with a read of each: how its executions spread.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_the_ticks_of_many_statements_spread() {
    let hall = Hall::new(Duration::ZERO);
    let reads: Vec<_> = (0..1_000)
        .map(|read| {
            let table = format!("table {read}");
            hall.follow(table.clone(), Crowded::OfATable(table))
        })
        .collect();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let changed = Instant::now();
    let tables = (0..1_000).map(|table| format!("table {table}"));
    hall.hub
        .publish(ReadModelChange::new(tables.collect::<Vec<_>>()));
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut slots = vec![0; 250];
    for (_, executed) in &reads {
        let at = *lock(executed).last().unwrap();
        slots[(at - changed).as_millis() as usize] += 1;
    }
    let most = |width: usize| {
        let windows = slots.windows(width);
        windows.map(|window| window.iter().sum::<usize>()).max()
    };
    println!(
        "most in 1 ms: {:?}, in 10 ms: {:?}, last after {:?} ms",
        most(1),
        most(10),
        slots.iter().rposition(|slot| *slot > 0)
    );
}

// ---- Commits that are heard of later ------------------------------------------

/// A commit at a millisecond, and how much later the engine hears of it.
type Late = (u64, u64, Vec<TableMutation>);

/// As [`Scene::frames`], with commits of other processes. Each waits by a timer
/// that was set before all others, so none moves another of the same millisecond.
async fn frames_of(scene: &Scene, work: Work, commits: &[Late]) -> Frames {
    let mut stream = scene.follow("ann", work);
    stream.next().await.unwrap().unwrap();
    let at = |at: u64| sleep_until(scene.opened + Duration::from_millis(at));
    let commits = commits.iter().map(|(when, late, mutations)| async move {
        let (made, heard) = (at(*when), at(when + late));
        tokio::pin!(made, heard);
        // Both timers are set now.
        let _ = futures_util::poll!(&mut made);
        let _ = futures_util::poll!(&mut heard);
        made.await;
        let change = scene.database.commit(mutations.clone());
        heard.await;
        scene.database.engine.change_hub().publish(change);
    });
    let commit = async {
        futures_util::future::join_all(commits).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let mut frames = Vec::new();
    let receive = async {
        while let Some(frame) = stream.next().await {
            frames.push((scene.opened.elapsed().as_millis(), frame.unwrap()));
        }
    };
    tokio::select! {
        () = commit => {}
        () = receive => unreachable!("the subscription goes on"),
    }
    frames
}

/// Whether Ann's claim alone denies her `row`, or the post it is below.
fn a_claim_denies(world: &World, row: &TableMutation) -> bool {
    match key_of(row).0.as_str() {
        "posts" | "tags" => cell(row, "owner_id") != "ann",
        "comments" | "members" => !world.sees_post("owner", &cell(row, "post_id")),
        _ => false,
    }
}

/// A random history of commits that are heard of up to 25 ms later, in any order,
/// with and without writes to rows that Ann's claim denies, just as they are, and
/// has for `long` ms: `None` if it has none of these, or what differs.
async fn told_by_late_commits(seed: u64, long: u64) -> Option<Option<String>> {
    let mut dice = dice(seed);
    let more = [
        (
            "owner",
            "{ posts(offset: 2, limit: 1) { title tags(offset: 1) { label } } }",
        ),
        (
            "blogger",
            "{ posts(offset: 1) { comments_aggregate { aggregate { count } } } }",
        ),
        (
            "owner",
            r#"{ posts(offset: 1, where: { tags: { label: { _neq: "" } } }) { title } }"#,
        ),
    ];
    let reads = READ.into_iter().chain(more);
    // What a condition on comments makes of theirs is a finding of its own.
    let reads: Vec<_> = reads
        .filter(|(role, read)| {
            ["owner", "blogger"].contains(role) && !read.contains("where: { comments")
        })
        .collect();
    let (role, selection) = reads[dice.below(reads.len() as u64) as usize];
    let mut world = World::default();
    let seeded: Vec<_> = (0..24).map(|_| any_mutation(&mut dice)).collect();
    seeded.iter().for_each(|mutation| world.apply(mutation));
    let seeded: Vec<_> = world.0.values().cloned().collect();

    let template = Scene::new(Vec::new());
    let work = template.real(role, "ann", selection, Duration::ZERO);
    let ticks = template.ticks(&work, 900, 3_000);
    let mut taken = BTreeSet::new();
    let mut times = Vec::new();
    while times.len() < 4 + seed as usize % 8 {
        let (at, late) = (1_000 + dice.below(500), dice.below(26));
        let clear = [at, at + late].iter().all(|at| {
            // Nor in the millisecond of a timer of the read.
            clear(&ticks, *at) && !taken.contains(at)
        });
        if clear {
            taken.extend([at, at + late]);
            times.push((at, late));
        }
    }
    times.sort_unstable();
    let (mut open, mut denied) = (Vec::<Late>::new(), Vec::<Late>::new());
    // The worlds from each commit on.
    let mut worlds = vec![(0, world.clone())];
    for (at, late) in times {
        let hidden = world.0.values().filter(|row| {
            let since = worlds.iter().rposition(|(from, _)| *from + long <= at);
            worlds[since.unwrap_or(0)..]
                .iter()
                .all(|(_, world)| a_claim_denies(world, row))
                && worlds[since.unwrap_or(0)..].iter().all(|(_, world)| {
                    let same = world.0.values().find(|other| key_of(other) == key_of(row));
                    same.is_none_or(|other| a_claim_denies(world, other))
                })
        });
        let hidden: Vec<_> = hidden.cloned().collect();
        if dice.below(2) == 0 && !hidden.is_empty() {
            let row = hidden[dice.below(hidden.len() as u64) as usize].clone();
            denied.push((at, late, vec![row]));
        } else {
            let mutation = any_mutation(&mut dice);
            world.apply(&mutation);
            worlds.push((at, world.clone()));
            open.push((at, late, vec![mutation]));
        }
    }
    if denied.is_empty() {
        return None;
    }
    let mut frames = Vec::new();
    for commits in [open.clone(), [open.clone(), denied.clone()].concat()] {
        let scene = template.again(seeded.clone());
        let work = scene.real(role, "ann", selection, Duration::ZERO);
        frames.push(frames_of(&scene, work, &commits).await);
    }
    let [without, with] = <[_; 2]>::try_from(frames).unwrap();
    Some((with != without).then(|| {
        format!("seed {seed}, {role}: {selection}\n  open {open:?}\n  denied {denied:?}\n  ticks {ticks:?}\n  with {with:?}\n  without {without:?}")
    }))
}

async fn late_histories(long: u64, default: usize) -> (usize, Vec<String>) {
    let first = seed();
    let (mut compared, mut told) = (0, Vec::new());
    for round in 0..rounds(default) as u64 {
        if let Some(differs) = told_by_late_commits(first.wrapping_add(round), long).await {
            compared += 1;
            told.extend(differs);
        }
    }
    println!(
        "denied for {long} ms: {compared} compared, {} tell",
        told.len()
    );
    for told in told.iter().take(3) {
        println!("{told}");
    }
    (compared, told)
}

/// Rows that her claim has denied for longer than it takes to hear of a commit.
#[tokio::test(start_paused = true)]
async fn no_random_row_that_a_claim_denies_shows_when_commits_are_heard_of_late() {
    let (compared, told) = late_histories(60, 60).await;
    assert!(told.is_empty(), "{} of {compared}", told.len());
}

/// And those that it denies since a moment ago, of which the engine may not have
/// heard.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_often_a_row_shows_that_a_claim_denies_since_a_moment_ago() {
    late_histories(0, 400).await;
}
