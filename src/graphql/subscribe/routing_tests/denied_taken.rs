//! A row that was taken from its reader is denied to them from then on, and not
//! only once their next frame has told them so.

use super::*;

/// What takes a post from Ann, and what its owner does with it next, whether or
/// not her read executes for the first at once.
#[tokio::test(start_paused = true)]
async fn what_happens_to_a_row_that_was_just_taken_from_ann_does_not_move_her_frame() {
    let seeded = vec![
        post("a1", "ann", "first"),
        post("a2", "ann", "public, second"),
        post("a3", "ann", "public, third"),
        reading("r1", "a1", "ann"),
        reading("r2", "a2", "ann"),
        reading("r3", "a3", "ann"),
        member("m1", "a1", "ann"),
        member("m2", "a2", "ann"),
        member("m3", "a3", "ann"),
        comment("c3", "a3", "public, first"),
    ];
    let given = || post("a3", "ben", "public, third");
    let edited = || post("a3", "ben", "secret");
    let commented = || comment("c3", "a3", "secret");
    let joined = || member("m9", "a3", "cat");
    for (role, selection, taken, next) in [
        (
            "blogger",
            "{ posts(offset: 1) { title comments { body } } }",
            given(),
            vec![edited(), commented(), comment("c4", "a3", "secret")],
        ),
        (
            "blogger",
            "{ posts(offset: 1) { comments_aggregate { aggregate { count } } } }",
            given(),
            vec![edited(), comment("c4", "a3", "secret")],
        ),
        (
            "owner",
            "{ posts(offset: 1) { title members { user_id } } }",
            delete_row::<Post>(&[("post_id", "a3")]),
            vec![joined(), edited()],
        ),
        (
            "public",
            "{ posts { title members { user_id } } }",
            post("a3", "ann", "draft"),
            vec![post("a3", "ann", "draft, edited"), joined()],
        ),
        (
            "reader",
            "{ posts { title members { user_id } } }",
            delete_row::<Reading>(&[("reading_id", "r3")]),
            vec![edited(), joined()],
        ),
        (
            "reader",
            "{ posts(offset: 1) { title members { user_id } } }",
            reading("r3", "a3", "cat"),
            vec![edited(), joined()],
        ),
        (
            "member",
            "{ posts(offset: 1) { title members { user_id } } }",
            delete_row::<Member>(&[("member_id", "m3")]),
            vec![edited(), joined()],
        ),
    ] {
        let template = Scene::new(Vec::new());
        let work = template.real(role, "ann", selection, Duration::ZERO);
        let at = just_after_a_tick(&template, &work, 1_000);
        let frames = async |commits: &[(u64, Vec<TableMutation>)]| {
            let scene = template.again(seeded.clone());
            let work = scene.real(role, "ann", selection, Duration::ZERO);
            scene.frames(work, commits).await
        };
        let without = frames(&[(at, vec![taken.clone()])]).await;
        assert_eq!(without.len(), 1, "{role}: {selection}");
        for next in next {
            for after in [3, 20, 45, 80] {
                let commits = [(at, vec![taken.clone()]), (at + after, vec![next.clone()])];
                let with = frames(&commits).await;
                let times = (with[0].0, without[0].0);
                assert_eq!(with, without, "{times:?}, {role}: {selection}, {next:?}");
            }
            // As another process is heard of, which may have made both.
            if key_of(&next) != key_of(&taken) {
                let with = frames(&[(at, vec![taken.clone(), next.clone()])]).await;
                assert_eq!(with, without, "{role}: {selection}, {next:?}");
            }
        }
    }
}

/// A row by whose key no other can be told to be tied to it.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("shelves")]
#[readmodel(primary_key = ["upper"])]
struct Shelf {
    upper: bool,
    owner_id: String,
    #[readmodel(has_many = "Book", foreign_key = "upper")]
    books: Vec<Book>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("books")]
struct Book {
    #[id("book_id")]
    book_id: String,
    upper: bool,
    reader_id: String,
    title: String,
}

/// Ann follows her shelves with their books. What she reads below a shelf is not
/// sure once that may have gone, and the engine cannot tell which ones it holds.
#[tokio::test(start_paused = true)]
async fn what_is_below_a_row_that_cannot_be_told_does_not_move_her_frame() {
    fn on<M: RelationalReadModel>(mutation: TableMutation) -> TableMutation {
        let TableMutation::UpsertRow(mut row) = mutation else {
            unreachable!("a row is put");
        };
        row.values.insert("upper", RowValue::Bool(true));
        if row.key.values.is_empty() {
            row.key = RowKey::new([("upper", RowValue::Bool(true))]);
        }
        TableMutation::UpsertRow(row)
    }
    let shelf = |owner| on::<Shelf>(put::<Shelf>(0, &[("owner_id", owner)]));
    let book = |title| {
        on::<Book>(put::<Book>(
            1,
            &[("book_id", "b"), ("reader_id", "ann"), ("title", title)],
        ))
    };

    let template = Scene::new(Vec::new());
    let frames = async |commits: &dyn Fn(u64) -> Vec<(u64, Vec<TableMutation>)>| {
        let mut scene = template.again(Vec::new());
        let database = &scene.database;
        let (silent, changes) = broadcast::channel(1);
        let engine = run(database.runtime, async {
            let mut registry = TableSchemaRegistry::new();
            registry.register_schema(Shelf::schema().clone()).unwrap();
            registry.register_schema(Book::schema().clone()).unwrap();
            let store = &database.store;
            store
                .bootstrap_table_schema_for_dev(&registry)
                .await
                .unwrap();
            let of = |owner| {
                let own = col(owner).eq(claim("x-user-id"));
                read().all_columns().rows(own)
            };
            GraphqlEngine::builder(GraphqlPool::from(store.pool().clone()))
                .identity(IdentityConfig::dev_headers())
                .roles(&["owner"])
                .model::<Shelf>(ModelPermissions::new().grant("owner", of("owner_id")))
                .model::<Book>(ModelPermissions::new().grant("owner", of("reader_id")))
                .statement_timeout(PATIENCE)
                .change_stream(changes)
                .build()
                .unwrap()
        });
        let changes = Mutex::new(database.store.read_model_changes());
        scene.database = Arc::new(Database {
            runtime: database.runtime,
            store: database.store.clone(),
            engine,
            changes,
            _silent: silent,
        });
        scene.commit(vec![shelf("ann"), book("first")]);
        let selection = "{ shelves { books { title } } }";
        let work = scene.real("owner", "ann", selection, Duration::ZERO);
        let at = just_after_a_tick(&scene, &work, 1_000);
        scene.frames(work, &commits(at)).await
    };
    let without = frames(&|at| vec![(at, vec![shelf("ben")])]).await;
    assert_eq!(without.len(), 1);
    let both = |at| vec![(at, vec![shelf("ben")]), (at + 20, vec![book("secret")])];
    assert_eq!(frames(&both).await, without);
    let as_one = |at| vec![(at, vec![shelf("ben"), book("secret")])];
    assert_eq!(frames(&as_one).await, without);
}

/// What a kind of change costs that keeps coming, every 10 ms: how often the read
/// executes, and how long a change waits for that.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_often_a_read_executes_while_changes_keep_coming() {
    const FOR: u64 = 6;
    for (name, role, selection, commits) in kinds() {
        let scene = Scene::new(seeded());
        let log = Log::default();
        let work = match scene.real(role, "ann", selection, Duration::ZERO) {
            Work::Real(read) => Work::Real(Real {
                log: Arc::clone(&log),
                ..read
            }),
            Work::Busy(..) => unreachable!("it is a real one"),
        };
        let mut ann = scene.follow("ann", work);
        ann.next().await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        lock(&log).clear();
        let mut made = Vec::new();
        for number in 0..FOR as usize * 100 {
            made.push(scene.opened.elapsed().as_millis());
            scene.commit(vec![commits[number % 2](number)]);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let executed: Vec<_> = lock(&log).iter().map(|(at, _)| *at).collect();
        let waits = made.iter().map(|made| {
            let next = executed.iter().find(|at| *at >= made);
            next.expect("no change is missed") - made
        });
        println!(
            "{name:50} {:5.1} a second, {:4} ms on average, {:4} at most",
            executed.len() as f64 / FOR as f64,
            waits.clone().sum::<u128>() / made.len() as u128,
            waits.max().unwrap()
        );
    }
}
