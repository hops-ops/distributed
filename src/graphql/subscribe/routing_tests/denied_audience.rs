//! Whom a commit concerns, when the changed row does not tell: for each kind of row
//! policy, that whoever it concerns wakes and nobody else does, what the database is
//! asked for that, and what happens when it does not answer.

use super::*;

#[path = "denied_review_asked.rs"]
mod asked;

/// Who may see a talk hangs on the club that gives it and on its labels.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("clubs")]
struct Club {
    #[id("club_id")]
    club_id: String,
    name: String,
    level: i64,
    open: bool,
    #[readmodel(has_many = "Place", foreign_key = "club_id")]
    places: Vec<Place>,
    #[readmodel(has_many = "Talk", foreign_key = "club_id")]
    talks: Vec<Talk>,
}

/// A user of a club. Two columns are its key, and no index finds the clubs of a
/// user.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("places")]
#[readmodel(primary_key = ["club_id", "user_id"])]
struct Place {
    club_id: String,
    user_id: String,
    rank: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("talks")]
struct Talk {
    #[id("talk_id")]
    talk_id: String,
    club_id: Option<String>,
    #[index]
    author_id: Option<String>,
    title: String,
    /// The talk before this one.
    before_id: Option<String>,
    #[readmodel(belongs_to = "Club", foreign_key = "club_id")]
    club: Option<Box<Club>>,
    #[readmodel(belongs_to = "Talk", foreign_key = "before_id")]
    before: Option<Box<Talk>>,
    #[readmodel(
        many_to_many = "Label",
        through = "talk_labels",
        foreign_key = "talk_id",
        target_foreign_key = "label_id"
    )]
    labels: Vec<Label>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("labels")]
struct Label {
    #[id("label_id")]
    label_id: String,
    owner_id: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("talk_labels")]
#[readmodel(primary_key = ["talk_id", "label_id"])]
struct TalkLabel {
    talk_id: String,
    label_id: String,
}

fn user() -> crate::graphql::filter::Operand {
    claim("x-user-id").into()
}

/// A policy on [`Talk`], and how many statements tell whom a commit to one concerns.
struct Policy {
    role: &'static str,
    rows: fn() -> FilterExpr,
    asks: usize,
}

const fn policy(role: &'static str, asks: usize, rows: fn() -> FilterExpr) -> Policy {
    Policy { role, rows, asks }
}

/// For those whom a talk names, if it begins with `ann`, or is their own and meets
/// `last`.
fn in_many_ways(last: FilterExpr) -> FilterExpr {
    let own = || col("author_id").eq(user());
    let hers = || own().or(col("title").eq(user()));
    let all = (1..6).fold(hers(), |all, _| all.and(hers()));
    all.and(col("title").like("ann%").or(own().and(last)))
}

/// What only the database can tell of a row, and for comparison what the row does.
const POLICIES: [Policy; 18] = [
    policy("author", 0, || col("author_id").eq(user())),
    policy("like", 1, || col("title").like("open%")),
    policy("author_like", 1, || {
        col("author_id").eq(user()).and(col("title").like("open%"))
    }),
    policy("open_club", 1, || rel("club", col("open").eq(true))),
    policy("level", 1, || rel("club", col("level").eq(claim("x-org")))),
    policy("below", 1, || rel("club", col("level").lt(claim("x-org")))),
    policy("place", 1, || {
        rel("club", rel("places", col("user_id").eq(user())))
    }),
    policy("chair", 1, || {
        let chairs = col("user_id")
            .eq(user())
            .and(col("rank").is_in(["chair", "host"]));
        rel("club", rel("places", chairs).and(col("name").like("a%")))
    }),
    policy("author_or_place", 1, || {
        let place = rel("club", rel("places", col("user_id").eq(user())));
        col("author_id").eq(user()).or(place)
    }),
    policy("label", 1, || rel("labels", col("owner_id").eq(user()))),
    policy("label_and_place", 1, || {
        let place = rel("club", rel("places", col("user_id").eq(user())));
        rel("labels", col("owner_id").eq(user())).and(place)
    }),
    policy("two_users", 1, || {
        rel(
            "club",
            rel(
                "places",
                col("user_id").is_in([user(), claim("x-org").into()]),
            ),
        )
    }),
    policy("like_claim", 0, || col("title").like(user())),
    // A row can come to meet these by one that goes, which no change says anything
    // of. Any change to the tables wakes their reads.
    policy("no_place", 0, || {
        rel("club", rel("places", col("user_id").eq(user()))).not()
    }),
    policy("author_no_label", 0, || {
        col("author_id")
            .eq(user())
            .and(rel("labels", col("owner_id").eq(user())).not())
    }),
    // Talks twice, and not the same ones.
    policy("not_after", 0, || {
        let own = col("author_id").eq(user());
        let labelled = rel("labels", col("owner_id").eq(user()));
        rel("before", own.and(labelled)).not()
    }),
    // 128 ways to meet each. Those who read are not looked up by so many.
    policy("many_ways", 0, || {
        in_many_ways(rel("labels", col("owner_id").eq(user())))
    }),
    policy("many_likes", 0, || {
        in_many_ways(col("title").like("open 1%"))
    }),
];

/// Those of which a commit that is not for a reader never wakes them.
fn is_exact(role: &str) -> bool {
    const LISTED: [&str; 7] = [
        "like_claim",
        "no_place",
        "author_no_label",
        "not_after",
        "many_ways",
        "many_likes",
        "below",
    ];
    !LISTED.contains(&role)
}

fn with(mut of: TableMutation, cells: &[(&'static str, RowValue)]) -> TableMutation {
    let TableMutation::UpsertRow(row) = &mut of else {
        unreachable!("it puts a row");
    };
    for (column, value) in cells {
        row.values.insert(*column, value.clone());
    }
    of
}

fn club(id: &str, name: &str, level: i64, open: bool) -> TableMutation {
    let cells = [
        ("level", RowValue::I64(level)),
        ("open", RowValue::Bool(open)),
    ];
    with(put::<Club>(1, &[("club_id", id), ("name", name)]), &cells)
}

fn place(club: &str, user: &str, rank: &str) -> TableMutation {
    put::<Place>(2, &[("club_id", club), ("user_id", user), ("rank", rank)])
}

/// `-` is NULL.
fn talk(id: &str, club: &str, author: &str, title: &str) -> TableMutation {
    let cell = |value: &str| match value {
        "-" => RowValue::Null,
        value => RowValue::String(value.into()),
    };
    let cells = [("club_id", cell(club)), ("author_id", cell(author))];
    with(put::<Talk>(1, &[("talk_id", id), ("title", title)]), &cells)
}

fn label(id: &str, owner: &str) -> TableMutation {
    put::<Label>(1, &[("label_id", id), ("owner_id", owner)])
}

fn labelled(talk: &str, label: &str) -> TableMutation {
    put::<TalkLabel>(2, &[("talk_id", talk), ("label_id", label)])
}

fn clubs_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    for schema in [
        Club::schema(),
        Place::schema(),
        Talk::schema(),
        Label::schema(),
        TalkLabel::schema(),
    ] {
        registry.register_schema(schema.clone()).unwrap();
    }
    registry
}

fn clubs_builder(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngineBuilder {
    let roles = POLICIES.map(|policy| policy.role);
    fn open<M>() -> ModelPermissions<M> {
        POLICIES
            .iter()
            .fold(ModelPermissions::new(), |granted, of| {
                granted.grant(of.role, read().all_columns())
            })
    }
    let talks = POLICIES
        .iter()
        .fold(ModelPermissions::new(), |granted, of| {
            granted.grant(of.role, read().all_columns().rows((of.rows)()))
        });
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Talk>(talks)
        .model::<Club>(open())
        .model::<Place>(open())
        .model::<Label>(open())
        .model::<TalkLabel>(open())
        .statement_timeout(PATIENCE)
        .change_stream(changes)
}

async fn clubs_on_sqlite() -> (crate::SqliteRepository, GraphqlEngineBuilder) {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&clubs_registry())
        .await
        .unwrap();
    // It hears of nothing but what a test publishes.
    let (_, silent) = broadcast::channel(1);
    let builder = clubs_builder(store.pool().clone(), silent);
    (store, builder)
}

#[cfg(feature = "postgres")]
async fn clubs_on_postgres(
    name: &str,
) -> Option<(impl Drop, crate::PostgresRepository, GraphqlEngineBuilder)> {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let schema = postgres_test_schema("DISTRIBUTED_TEST_POSTGRES_URL", "an audience", name);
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
        .bootstrap_table_schema_for_dev(&clubs_registry())
        .await
        .unwrap();
    let (_, silent) = broadcast::channel(1);
    Some((schema, store, clubs_builder(pool, silent)))
}

/// Commit, and return what the store publishes of it.
async fn heard_of(
    store: &impl ReadModelWritePlanStore,
    heard: &mut broadcast::Receiver<ReadModelChange>,
    mutations: Vec<TableMutation>,
) -> ReadModelChange {
    write_to(store, mutations).await;
    loop {
        let change = heard.recv().await.unwrap();
        if !change.rows.is_empty() {
            return change;
        }
    }
}

// ---- Whom it wakes --------------------------------------------------------------

/// What there is, as the test knows it.
#[derive(Clone, Debug, Default, PartialEq)]
struct World {
    clubs: BTreeMap<String, (String, i64, bool)>,
    places: BTreeMap<(String, String), String>,
    talks: BTreeMap<String, [String; 3]>,
    labels: BTreeMap<String, String>,
    labelled: BTreeSet<(String, String)>,
}

impl World {
    /// Any write to any table.
    fn write(&mut self, dice: &mut Dice) -> TableMutation {
        let mut pick = |from: &[&str]| from[dice.below(from.len() as u64) as usize].to_string();
        const USERS: [&str; 3] = ["ann", "ben", "7"];
        let of_club = pick(&["c0", "c1", "c2", "c3"]);
        let of_talk = pick(&["t0", "t1", "t2", "t3", "t4", "t5"]);
        let of_label = pick(&["l0", "l1", "l2"]);
        let who = pick(&USERS);
        let goes = pick(&["stays", "stays", "goes"]) == "goes";
        match (
            pick(&["club", "place", "place", "talk", "talk", "label", "on"]),
            goes,
        ) {
            (of, false) if of == "club" => {
                let (name, level) = (pick(&["a", "a1", "b"]), pick(&["5", "6", "7", "8"]));
                let (level, open) = (level.parse().unwrap(), pick(&["yes", "no"]) == "yes");
                let write = club(&of_club, &name, level, open);
                self.clubs.insert(of_club, (name, level, open));
                write
            }
            (of, true) if of == "club" => {
                let write = delete_row::<Club>(&[("club_id", &of_club)]);
                self.clubs.remove(&of_club);
                write
            }
            (of, false) if of == "place" => {
                let rank = pick(&["chair", "host", "guest"]);
                let write = place(&of_club, &who, &rank);
                self.places.insert((of_club, who), rank);
                write
            }
            (of, true) if of == "place" => {
                let write = delete_row::<Place>(&[("club_id", &of_club), ("user_id", &who)]);
                self.places.remove(&(of_club, who));
                write
            }
            (of, false) if of == "talk" => {
                let in_club = pick(&["c0", "c1", "c2", "c3", "-"]);
                let author = pick(&["ann", "ben", "7", "-"]);
                let title = pick(&["open 1", "open 2", "ann", "closed"]);
                let before = match pick(&["t0", "t1", "-", "-"]) {
                    none if none == "-" => RowValue::Null,
                    talk => RowValue::String(talk),
                };
                let write = talk(&of_talk, &in_club, &author, &title);
                let write = with(write, &[("before_id", before)]);
                self.talks.insert(of_talk, [in_club, author, title]);
                write
            }
            (of, true) if of == "talk" => {
                let write = delete_row::<Talk>(&[("talk_id", &of_talk)]);
                self.talks.remove(&of_talk);
                write
            }
            (of, false) if of == "label" => {
                let write = label(&of_label, &who);
                self.labels.insert(of_label, who);
                write
            }
            (of, true) if of == "label" => {
                let write = delete_row::<Label>(&[("label_id", &of_label)]);
                self.labels.remove(&of_label);
                write
            }
            (_, false) => {
                let write = labelled(&of_talk, &of_label);
                self.labelled.insert((of_talk, of_label));
                write
            }
            (_, true) => {
                let keys = [("talk_id", &*of_talk), ("label_id", &*of_label)];
                let write = delete_row::<TalkLabel>(&keys);
                self.labelled.remove(&(of_talk, of_label));
                write
            }
        }
    }

    /// Whether the row that `write` is of has to do with a talk that `user` sees,
    /// of which `seen` are all.
    fn has_to_do_with(&self, write: &TableMutation, user: &str, seen: &BTreeSet<String>) -> bool {
        let (table, key) = key_of(write);
        let cell = |column: &str| match key.get(column) {
            Some(RowValue::String(text)) => text.clone(),
            other => panic!("{other:?}"),
        };
        let in_club = |club: &String| {
            let mut talks = self.talks.iter();
            talks.any(|(id, [of, ..])| of == club && seen.contains(id))
        };
        match table.as_str() {
            "talks" => seen.contains(&cell("talk_id")),
            "clubs" => in_club(&cell("club_id")),
            "places" => [user, "7"].contains(&&*cell("user_id")) && in_club(&cell("club_id")),
            "labels" => {
                let label = cell("label_id");
                let mut on = self.labelled.iter();
                let owner = self.labels.get(&label);
                owner.is_some_and(|owner| owner == user)
                    && on.any(|(talk, of)| *of == label && seen.contains(talk))
            }
            _ => {
                let owner = self.labels.get(&cell("label_id"));
                owner.is_some_and(|owner| owner == user) && seen.contains(&cell("talk_id"))
            }
        }
    }
}

/// The talks in an answer.
fn talks_in(answer: &async_graphql::Value) -> BTreeSet<String> {
    let answer = answer.clone().into_json().unwrap();
    let talks = answer.as_array().unwrap().iter();
    let id = |talk: &Json| talk["talk_id"].as_str().unwrap().to_string();
    talks.map(id).collect()
}

/// All that one who reads talks can ask for.
const TALKS: [&str; 6] = [
    "{ talks { talk_id title } }",
    "{ talks(offset: 1, limit: 2, order_by: [{ title: desc }]) { talk_id title } }",
    "{ talks(limit: 1) { talk_id club { name } labels { owner_id } } }",
    r#"{ talks(where: { _or: [{ club: { name: { _eq: "b" } } }, { title: { _eq: "open 1" } }] }) { talk_id } }"#,
    r#"{ talks(where: { labels: { owner_id: { _eq: "ben" } } }) { talk_id } }"#,
    "{ clubs { club_id talks { talk_id } } }",
];

/// After each of many random `writes`: whoever's answer it altered is woken by it. It
/// wakes nobody else, unless it has to do with what they see.
async fn whom_a_change_wakes(
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: GraphqlEngine,
    writes: usize,
) {
    let mut dice = dice(seed());
    let mut world = World::default();
    let mut reads = Vec::new();
    for policy in &POLICIES {
        for user in ["ann", "ben"] {
            let mut ways = Vec::new();
            for selection in TALKS {
                let reader = Reader::open(&engine, session(policy.role, user, 7), selection);
                ways.push(compiled(&engine, reader.await));
            }
            reads.push((policy.role, user, ways));
        }
    }
    let (mut moved, mut woken, mut extra) = (0, 0, BTreeMap::<_, usize>::new());
    for _ in 0..writes {
        let of = dice.below(reads.len() as u64) as usize;
        let some: Vec<_> = (0..6).map(|next| (of + next * 5) % reads.len()).collect();
        let mut before = Vec::new();
        for of in &some {
            let (_, _, ways) = &reads[*of];
            let mut answers = Vec::new();
            for read in ways {
                let (shown, held) = routed(&read.read).await;
                assert_eq!(
                    shown,
                    plainly(&read.read).await,
                    "what is routed shows the same"
                );
                assert!(
                    held.is_some(),
                    "the database refuses\n{}",
                    read.read.plan.sql
                );
                answers.push((shown, held));
            }
            before.push(answers);
        }
        let was = world.clone();
        let write = world.write(&mut dice);
        let change = heard_of(store, &mut heard, vec![write.clone()]).await;
        let mut sleeping = Vec::new();
        for (of, before) in some.iter().zip(&before) {
            let reads = reads[*of].2.iter().zip(before);
            sleeping.extend(reads.map(|(read, (_, held))| waits(&read.read, held)));
        }
        let mut sleeping = sleeping.into_iter();
        publish(engine.change_hub(), change).await;
        for (of, before) in some.iter().zip(before) {
            let (role, user, ways) = &reads[*of];
            let now = talks_in(&plainly(&ways[0].read).await);
            let then = talks_in(&before[0].0);
            let theirs = now != then || was.has_to_do_with(&write, user, &then);
            let is_now = world.has_to_do_with(&write, user, &now);
            for ((read, (shown, held)), selection) in ways.iter().zip(before).zip(TALKS) {
                // One more reason to see a talk is nothing to whoever has it. A page
                // does not have those after it.
                let may_be_new = key_of(&write).0 == "talks" || selection != TALKS[0];
                let theirs = theirs || is_now && may_be_new;
                let wakes = wakes(&read.read, &held, &sleeping.next().unwrap());
                let moves = plainly(&read.read).await != shown;
                assert!(
                    wakes || !moves,
                    "{user}, {role} misses {write:?}: {selection}\n{was:#?}\n{}",
                    read.read.plan.sql
                );
                moved += usize::from(moves);
                woken += usize::from(wakes);
                if wakes && !moves && !theirs {
                    let (table, _) = key_of(&write);
                    *extra.entry((*role, table, selection)).or_default() += 1;
                }
            }
        }
    }
    println!("{moved} moved, {woken} woken");
    // The others ask for rows of tables that everybody sees.
    extra.retain(|(.., selection), _| TALKS[..2].contains(selection));
    for (what, times) in &extra {
        println!("{times} woken for nothing of theirs: {what:?}");
    }
    assert!(moved > writes / 8, "{moved}");
    extra.retain(|(role, ..), _| is_exact(role));
    assert!(extra.is_empty(), "{extra:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_wakes_whom_it_concerns_and_nobody_else() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    whom_a_change_wakes(&store, store.read_model_changes(), engine, rounds(150)).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_wakes_whom_it_concerns_and_nobody_else_on_postgres() {
    let Some((_schema, store, builder)) = clubs_on_postgres("live_audience").await else {
        return;
    };
    let engine = builder.build().unwrap();
    let heard = from_here(store.read_model_changes()).await;
    // Each takes some 330 round trips.
    whom_a_change_wakes(&store, heard, engine, rounds(30)).await;
}

// ---- What it costs --------------------------------------------------------------

/// Whether a statement asks whom a change concerns.
fn is_question(sql: &str) -> bool {
    sql.contains(") asked, ")
}

/// 40 users watch the talks that each policy gives them. However many they are, a
/// commit to one of its tables takes one statement at most to tell whom it concerns,
/// and the executions of these.
async fn what_a_commit_costs<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    builder: impl Fn() -> GraphqlEngineBuilder,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    const USERS: usize = 40;
    let name = |user: usize| format!("user-{user}");
    for user in 0..USERS {
        let (id, who) = (format!("c{user}"), name(user));
        let own = vec![
            club(&id, "a", user as i64, false),
            place(&id, &who, "chair"),
            talk(&format!("t{user}"), &id, &who, "open"),
            label(&format!("l{user}"), &who),
            labelled(&format!("t{user}"), &format!("l{user}")),
        ];
        heard_of(store, &mut heard, own).await;
    }
    for policy in POLICIES.iter().filter(|policy| is_exact(policy.role)) {
        let engine = builder().build().unwrap();
        let mut readers = Vec::new();
        for user in 0..USERS {
            let session = session(policy.role, &name(user), user as i64);
            readers.push(Reader::open(&engine, session, TALKS[0]).await);
        }
        let mut told = Vec::new();
        let title = format!("open, for {}", policy.role);
        let see = match policy.role {
            "like" => USERS,
            "open_club" => 0,
            _ => 1,
        };
        for (what, write, asks, see) in [
            (
                "a talk of one",
                talk("t7", "c7", "user-7", &title),
                policy.asks,
                see,
            ),
            (
                "a talk of none",
                talk("x", "none", "-", "closed"),
                policy.asks,
                0,
            ),
            ("a place of none", place("none", "nobody", "chair"), 1, 0),
            (
                "it goes",
                delete_row::<Place>(&[("club_id", "none"), ("user_id", "nobody")]),
                0,
                0,
            ),
            ("a label of none", label("none", "nobody"), 1, 0),
        ] {
            let change = heard_of(store, &mut heard, vec![write]).await;
            let published = async { engine.change_hub().publish(change) };
            let ((), mut ran) = statements(pool, settle(&engine, 1, published)).await;
            // The store cleans up when it likes.
            ran.retain(|sql| sql.contains("\"talks\""));
            let questions = ran.iter().filter(|sql| is_question(sql)).count();
            let executions = ran.len() - questions;
            assert!(questions <= asks, "{}, {what}: {ran:#?}", policy.role);
            assert!(executions <= see, "{}, {what}: {ran:#?}", policy.role);
            let framed = frames(&mut readers).len();
            assert_eq!(framed, see, "{}, {what}", policy.role);
            told.push(format!("{what} {questions} + {executions}"));
        }
        println!("{:16} {}", policy.role, told.join(", "));
    }
}

#[tokio::test]
async fn a_commit_asks_the_database_once_however_many_read() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    let registry = clubs_registry();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    let builder = || clubs_builder(pool.clone(), broadcast::channel(1).1);
    what_a_commit_costs(&pool, &store, store.read_model_changes(), builder).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn a_commit_asks_the_database_once_however_many_read_on_postgres() {
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_postgres_pool(&counting, "DISTRIBUTED_TEST_POSTGRES_URL", "live_asked");
    let Some((_schema, pool)) = pool.await else {
        return;
    };
    let store = crate::PostgresRepository::new(pool.clone());
    let registry = clubs_registry();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    let builder = || clubs_builder(pool.clone(), broadcast::channel(1).1);
    let heard = from_here(store.read_model_changes()).await;
    what_a_commit_costs(&pool, &store, heard, builder).await;
}

/// How long the database takes to tell whom one row concerns, by how many that are
/// and with and without an index on `talks.club_id`. 1,000 clubs have 100 talks each.
async fn how_long_a_question_takes<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    builder: GraphqlEngineBuilder,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    const USERS: [usize; 4] = [1, 100, 10_000, 60_000];
    let rows = |table: &str, columns: &str, most: usize| {
        format!(
            "WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < {most}) \
             INSERT INTO {table} SELECT {columns} FROM n"
        )
    };
    let clubs = "'c' || n, 'a', 1, true";
    run(
        pool,
        rows("clubs (club_id, name, level, open)", clubs, 1_000),
    )
    .await;
    let talks = "'t' || n, 'c' || (n % 1000 + 1), 'open'";
    run(
        pool,
        rows("talks (talk_id, club_id, title)", talks, 100_000),
    )
    .await;
    for (at, users) in USERS.into_iter().enumerate() {
        run(pool, many_places(&format!("c{}", at + 1), users)).await;
    }
    let engine = builder.build().unwrap();
    let ann = Reader::open(&engine, session("place", "ann", 0), TALKS[1]).await;
    for index in ["", "CREATE INDEX by_club ON talks (club_id);"] {
        run(pool, format!("{index} ANALYZE")).await;
        for (at, users) in USERS.into_iter().enumerate() {
            let id = format!("c{}", at + 1);
            let mut took = [Vec::new(), Vec::new()];
            for number in 0..rounds(30) {
                let guest = format!("guest {number}");
                let writes = [talk("new", &id, "-", "x"), place(&id, &guest, "guest")];
                for (write, took) in writes.into_iter().zip(&mut took) {
                    let change = heard_of(store, &mut heard, vec![write]).await;
                    let begun = std::time::Instant::now();
                    publish(engine.change_hub(), change).await;
                    took.push(begun.elapsed().as_micros() as f64 / 1_000.0);
                }
            }
            let [of_talk, of_place] = took.map(|mut took| {
                took.sort_by(f64::total_cmp);
                format!(
                    "{:.1} ({:.1})",
                    took[took.len() / 2],
                    took[took.len() * 9 / 10]
                )
            });
            println!(
                "{users:6} users, {}: a talk {of_talk} ms, a place {of_place} ms",
                if index.is_empty() {
                    "no index"
                } else {
                    "index"
                }
            );
        }
    }
    drop(ann);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_a_question_takes_on_sqlite() {
    let (store, builder) = clubs_on_sqlite().await;
    let heard = store.read_model_changes();
    how_long_a_question_takes(store.pool(), &store, heard, builder).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_a_question_takes_on_postgres() {
    if let Some((_schema, store, builder)) = clubs_on_postgres("live_question").await {
        let heard = from_here(store.read_model_changes()).await;
        how_long_a_question_takes(store.pool(), &store, heard, builder).await;
    }
}

// ---- When the database does not tell --------------------------------------------

/// Ann, who has a place in the club of one talk of two, and a commit that gives her a
/// place in the other. The engine has yet to hear of it.
struct Joins {
    store: crate::SqliteRepository,
    engine: GraphqlEngine,
    ann: Reader,
    joins: ReadModelChange,
}

impl Joins {
    async fn new() -> Self {
        let (store, builder) = clubs_on_sqlite().await;
        let engine = builder.build().unwrap();
        let mut heard = store.read_model_changes();
        let seeded = vec![
            club("c1", "a", 1, false),
            club("c2", "a", 1, false),
            place("c1", "ann", "guest"),
            talk("t1", "c1", "-", "first"),
            talk("t2", "c2", "-", "second"),
        ];
        heard_of(&store, &mut heard, seeded).await;
        let ann = Reader::open(&engine, session("place", "ann", 0), TALKS[0]).await;
        let joins = vec![place("c2", "ann", "guest")];
        let joins = heard_of(&store, &mut heard, joins).await;
        Self {
            store,
            engine,
            ann,
            joins,
        }
    }

    /// She sees the other talk, however the engine came to know.
    async fn she_sees_it(mut self) {
        let next = tokio::time::timeout(PATIENCE, self.ann.stream.next()).await;
        let shows = data(next.expect("a change is missed").unwrap());
        assert_eq!(shows.to_string().matches("talk_id").count(), 2, "{shows}");
    }
}

#[tokio::test]
async fn a_question_that_takes_too_long_wakes_all_whom_it_may_concern() {
    let of = Joins::new().await;
    // The one connection is taken for longer than a statement may take.
    let taken = of.store.pool().acquire().await.unwrap();
    tokio::time::pause();
    let hub = of.engine.change_hub();
    hub.publish(of.joins.clone());
    assert!(lock(&hub.engine).is_asking());
    tokio::time::sleep(PATIENCE).await;
    assert!(!lock(&hub.engine).is_asking());
    tokio::time::resume();
    drop(taken);
    of.she_sees_it().await;
}

#[tokio::test]
async fn a_change_that_is_published_without_a_runtime_wakes_all_whom_it_may_concern() {
    let of = Joins::new().await;
    let (hub, joins) = (of.engine.change_hub().clone(), of.joins.clone());
    std::thread::spawn(move || hub.publish(joins))
        .join()
        .unwrap();
    assert!(!lock(&of.engine.change_hub().engine).is_asking());
    of.she_sees_it().await;
}

#[tokio::test]
async fn a_question_whose_runtime_ends_wakes_all_whom_it_may_concern() {
    let of = Joins::new().await;
    let taken = of.store.pool().acquire().await.unwrap();
    let (hub, joins) = (of.engine.change_hub().clone(), of.joins.clone());
    let ends = move || {
        let runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = { runtime }.enable_all().build().unwrap();
        runtime.block_on(async {
            hub.publish(joins);
            tokio::task::yield_now().await;
        });
        assert!(lock(&hub.engine).is_asking());
        drop(runtime);
        assert!(!lock(&hub.engine).is_asking());
    };
    std::thread::spawn(ends).join().unwrap();
    drop(taken);
    of.she_sees_it().await;
}

async fn run<DB>(pool: &sqlx::Pool<DB>, sql: String)
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let sql = sqlx::raw_sql(sqlx::AssertSqlSafe(sql));
    sqlx::Executor::execute(pool, sql).await.unwrap();
}

/// Places of so many users more in a club.
fn many_places(club: &str, users: usize) -> String {
    format!(
        "WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < {users}) \
         INSERT INTO places (club_id, user_id, rank) SELECT '{club}', \
         'user ' || (n + (SELECT count(*) FROM places WHERE club_id = '{club}')), 'guest' FROM n"
    )
}

/// More rows than are asked about, more that one leads to than are named, and more
/// readers of a row than are told.
#[tokio::test]
async fn too_much_to_ask_wakes_all_whom_it_may_concern() {
    let of = Joins::new().await;
    let hub = of.engine.change_hub();
    let mut heard = of.store.read_model_changes();
    let [read] = <[_; 1]>::try_from(open_reads(&of.engine)).ok().unwrap();
    let (_, held) = routed(&read.read).await;
    let talks = |from: usize, count: usize, club: &'static str| {
        let talks = (from..from + count).map(move |at| talk(&format!("n{at}"), club, "-", "x"));
        talks.collect::<Vec<_>>()
    };
    for (what, write, concerns) in [
        ("a club of nobody's", vec![club("c3", "a", 1, false)], false),
        ("1,024 rows of nobody's", talks(0, 1_024, "none"), false),
        ("1,025 rows of nobody's", talks(0, 1_025, "none"), true),
        ("4,097 talks of a club", talks(0, 4_097, "c3"), true),
        (
            "a place of Ben's there",
            vec![place("c3", "ben", "guest")],
            false,
        ),
        ("one of hers", vec![place("c3", "ann", "guest")], true),
        ("another big club", vec![club("c4", "a", 1, false)], false),
    ] {
        let change = heard_of(&of.store, &mut heard, write).await;
        // A read that is awake looks at every change.
        let awake = hub.changes();
        assert_eq!(
            touches(&read.read, &held, &change).await,
            concerns,
            "{what}"
        );
        assert_eq!(wakes(&read.read, &held, &awake), concerns, "{what}");
    }
    for (users, concerns) in [(65_536, false), (1, true)] {
        // Nobody asks about these.
        run(of.store.pool(), many_places("c4", users)).await;
        let change = heard_of(&of.store, &mut heard, talks(0, 1, "c4")).await;
        let woken = touches(&read.read, &held, &change).await;
        assert_eq!(woken, concerns, "{users} more users of a talk");
    }
    assert!(!lock(&hub.engine).is_asking());
}

/// 5,000 talks are more than a read holds. It does not know what goes with them, and
/// is told of each talk that the reader comes to see.
#[tokio::test]
async fn a_read_of_more_than_it_holds_hears_of_what_comes() {
    let (store, builder) = clubs_on_sqlite().await;
    let many = "WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 5000) \
                INSERT INTO talks (talk_id, club_id, author_id, title, before_id) \
                SELECT 't' || n, 'c' || (n % 5), 'ann', 'x', 'hidden' FROM n";
    run(store.pool(), many.into()).await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let clubs = ["c0", "c1", "c2", "c3", "c4", "other"].into_iter();
    let mut seeded: Vec<_> = clubs.map(|id| club(id, "a", 1, false)).collect();
    seeded.push(talk("hidden", "other", "-", "x"));
    heard_of(&store, &mut heard, seeded).await;
    for selection in [
        "{ talks(offset: 4000, limit: 1000) { talk_id } }",
        "{ clubs(limit: 5) { talks(limit: 1000) { talk_id before { talk_id } } } }",
    ] {
        let reader = Reader::open(&engine, session("author_or_place", "ann", 0), selection);
        let read = compiled(&engine, reader.await);
        let (_, held) = routed(&read.read).await;
        assert!(held.is_some(), "{selection}");
        for (user, wakes) in [("ben", false), ("ann", true)] {
            let joins = vec![place("other", user, "guest")];
            let change = heard_of(&store, &mut heard, joins).await;
            let woken = touches(&read.read, &held, &change).await;
            assert_eq!(woken, wakes, "{selection}, {user}");
            let goes = delete_row::<Place>(&[("club_id", "other"), ("user_id", user)]);
            heard_of(&store, &mut heard, vec![goes]).await;
        }
    }
}

/// A talk wakes a read at its tick if every reader under the policy sees it, or if
/// its reader may not see it for all that is known. Else it does at once.
#[tokio::test]
async fn what_many_see_or_one_may_not_see_is_shown_at_a_tick() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let seeded = vec![
        club("c1", "a", 1, true),
        place("c1", "ann", "guest"),
        talk("t1", "c1", "ann", "open"),
    ];
    heard_of(&store, &mut heard, seeded).await;
    for (role, id, author, at_once) in [
        ("like", "t1", "ann", false),
        ("like", "t2", "ann", false),
        ("open_club", "t2", "ann", false),
        ("author_like", "t1", "ann", true),
        ("author_like", "t2", "ann", true),
        ("place", "t2", "ben", true),
        ("many_ways", "t2", "ann", false),
        ("many_likes", "t2", "ann", false),
    ] {
        let reader = Reader::open(&engine, session(role, "ann", 0), TALKS[0]);
        let read = compiled(&engine, reader.await);
        let (_, held) = routed(&read.read).await;
        let write = vec![talk(id, "c1", author, &format!("open to {role}"))];
        let change = heard_of(&store, &mut heard, write).await;
        let offers = offers(engine.change_hub(), change).await;
        let touches = |offer: &Arc<Offer>| read.read.touched_by(&held, offer);
        assert!(offers.iter().any(touches), "{role}, {id}");
        let interest = read.read.interest(&held);
        let shows = |offer: &Arc<Offer>| read.read.at_once(&held, &interest, offer);
        assert_eq!(offers.iter().any(shows), at_once, "{role}, {id}");
        let goes = delete_row::<Talk>(&[("talk_id", "t2")]);
        if id == "t2" {
            heard_of(&store, &mut heard, vec![goes]).await;
        }
    }
}

/// The same of a talk that they come to see by a related row.
#[tokio::test]
async fn what_a_related_row_leads_to_is_shown_at_once_unless_many_see_it() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let seeded = vec![
        club("c1", "a", 1, false),
        talk("t1", "c1", "-", "x"),
        label("l1", "ann"),
    ];
    heard_of(&store, &mut heard, seeded.clone()).await;
    for (role, write, at_once) in [
        ("place", place("c1", "ann", "guest"), true),
        ("author_or_place", place("c1", "ann", "guest"), true),
        ("label", labelled("t1", "l1"), true),
        ("level", club("c1", "a", 7, false), true),
        ("open_club", club("c1", "a", 1, true), false),
    ] {
        let reader = Reader::open(&engine, session(role, "ann", 7), TALKS[0]);
        let read = compiled(&engine, reader.await);
        let (_, held) = routed(&read.read).await;
        let change = heard_of(&store, &mut heard, vec![write]).await;
        let offers = offers(engine.change_hub(), change).await;
        let touches = |offer: &Arc<Offer>| read.read.touched_by(&held, offer);
        assert!(offers.iter().any(touches), "{role}");
        let interest = read.read.interest(&held);
        let shows = |offer: &Arc<Offer>| read.read.at_once(&held, &interest, offer);
        assert_eq!(offers.iter().any(shows), at_once, "{role}");
        let goes = delete_row::<Place>(&[("club_id", "c1"), ("user_id", "ann")]);
        heard_of(&store, &mut heard, [&seeded[..], &[goes]].concat()).await;
    }
}

/// Clients do not add to what the database is asked.
#[tokio::test]
async fn what_a_client_asks_is_in_no_question() {
    let (_store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let ann = || session("place", "ann", 0);
    let _plain = Reader::open(&engine, ann(), TALKS[0]).await;
    let lookups = || lock(&engine.change_hub().engine).lookups("talks");
    let before = lookups();
    let by_title = r#"{ talks(where: { title: { _eq: "x" } }) { talk_id } }"#;
    let _by_title = Reader::open(&engine, ann(), by_title).await;
    let by_author = r#"{ talks(where: { author_id: { _eq: "x" } }) { talk_id } }"#;
    let _by_author = Reader::open(&engine, ann(), by_author).await;
    assert_eq!(lookups(), before);
}

/// Commits that together have more rows than are asked about.
#[tokio::test]
async fn commits_that_are_too_much_together_wake_all_whom_they_may_concern() {
    for (rows, woken) in [(512, false), (513, true)] {
        let of = Joins::new().await;
        let hub = of.engine.change_hub();
        let mut heard = of.store.read_model_changes();
        let [read] = <[_; 1]>::try_from(open_reads(&of.engine)).ok().unwrap();
        let (_, held) = routed(&read.read).await;
        let mut commits = Vec::new();
        for (commit, rows) in [1, 1, 1, 1, rows, rows].into_iter().enumerate() {
            let talks = (0..rows).map(|at| talk(&format!("{commit}-{at}"), "none", "-", "x"));
            commits.push(heard_of(&of.store, &mut heard, talks.collect()).await);
        }
        let changes = waits(&read.read, &held);
        let taken = of.store.pool().acquire().await.unwrap();
        for commit in commits {
            hub.publish(commit);
        }
        assert_eq!(lock(&hub.engine).asking(), (4, 1));
        drop(taken);
        while lock(&hub.engine).is_asking() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(wakes(&read.read, &held, &changes), woken, "{rows} rows");
    }
}

/// While the database is slow, the commits that come share a statement, and each is
/// answered by itself: what it says of one would else tell those of the others that
/// have seen theirs.
#[tokio::test]
async fn commits_that_come_together_are_asked_about_together_and_answered_apart() {
    let of = Joins::new().await;
    let hub = of.engine.change_hub();
    let mut heard = of.store.read_model_changes();
    let mut commits = Vec::new();
    for commit in 0..50 {
        let new = vec![talk(&format!("n{commit}"), "c1", "-", "x")];
        commits.push(heard_of(&of.store, &mut heard, new).await);
    }
    let taken = of.store.pool().acquire().await.unwrap();
    let changes = hub.changes();
    for commit in &commits {
        hub.publish(commit.clone());
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Four statements are on their way, and the next one has one question.
    assert_eq!(lock(&hub.engine).asking(), (4, 1));
    drop(taken);
    while lock(&hub.engine).is_asking() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let offers = std::iter::from_fn(|| lock(&hub.engine).next(changes.read));
    let keys = |change: &ReadModelChange| {
        let rows = change.rows["talks"].iter();
        rows.map(|row| row.key.clone()).collect::<Vec<_>>()
    };
    let mut offered: Vec<_> = offers.map(|offer| keys(&offer.change)).collect();
    let mut answers = offered.split_off(commits.len());
    let commits: Vec<_> = commits.iter().map(keys).collect();
    assert_eq!(offered, commits);
    // The first statements end in any order.
    answers[..4].sort_by_key(|answer| commits.iter().position(|commit| commit == answer));
    assert_eq!(answers, commits);
}

/// Whoever has a talk of a club sees the next one of it at once, whatever the
/// database is at. What else the policy asks for has to be known as well: of a talk
/// that they may not see, they learn nothing.
#[tokio::test]
async fn another_row_by_the_same_related_one_is_not_asked_about() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let seeded = vec![
        club("c1", "a", 1, false),
        club("c2", "a", 1, false),
        place("c1", "ann", "guest"),
        talk("t1", "c1", "-", "first"),
        talk("t2", "c2", "-", "second"),
        label("l1", "ann"),
        labelled("t1", "l1"),
    ];
    heard_of(&store, &mut heard, seeded).await;
    for (role, at, by_itself, in_all) in [
        ("place", "c1", true, true),
        // She joins it after her last result.
        ("place", "c2", false, true),
        ("place", "none", false, false),
        ("author_or_place", "c1", true, true),
        // No label of hers is on it.
        ("label_and_place", "c1", false, false),
    ] {
        let reader = Reader::open(&engine, session(role, "ann", 0), TALKS[0]);
        let read = compiled(&engine, reader.await);
        let (_, held) = routed(&read.read).await;
        let joins = vec![place("c2", "ann", "guest")];
        heard_of(&store, &mut heard, joins).await;
        let new = vec![talk("t3", at, "-", "third")];
        let change = heard_of(&store, &mut heard, new).await;
        let offers = offers(engine.change_hub(), change).await;
        let interest = read.read.interest(&held);
        let wakes = |offer: &Arc<Offer>| read.read.touched_by(&held, offer);
        let shows = |offer: &Arc<Offer>| read.read.at_once(&held, &interest, offer);
        assert_eq!(wakes(&offers[0]), by_itself, "{role}, {at}");
        assert_eq!(shows(&offers[0]), by_itself, "{role}, {at}");
        assert_eq!(offers.iter().any(wakes), in_all, "{role}, {at}");
        assert_eq!(offers.iter().any(shows), in_all, "{role}, {at}");
        let as_it_was = vec![
            delete_row::<Talk>(&[("talk_id", "t3")]),
            delete_row::<Place>(&[("club_id", "c2"), ("user_id", "ann")]),
        ];
        heard_of(&store, &mut heard, as_it_was).await;
    }
}

/// One more reason to see a talk is nothing to whoever has it in their result. It is
/// something if it comes after their page, and if it is why they see it no more.
#[tokio::test]
async fn one_more_reason_to_see_a_row_wakes_whoever_does_not_have_it() {
    let (store, builder) = clubs_on_sqlite().await;
    let engine = builder.build().unwrap();
    let mut heard = store.read_model_changes();
    let mut seeded = vec![label("l1", "ann")];
    for at in 1..=5 {
        let (id, place) = (format!("t{at}"), format!("c{at}"));
        seeded.push(club(&place, "a", 1, false));
        let talk = talk(&id, &place, "ann", &format!("open {}", 6 - at));
        let before = RowValue::String("t1".into());
        seeded.push(with(talk, &[("before_id", before)]));
    }
    heard_of(&store, &mut heard, seeded).await;
    let joins = |club: &str| place(club, "ann", "guest");
    let [all, page, ..] = TALKS;
    for (role, selection, write, wakes) in [
        ("author_or_place", page, joins("c1"), false),
        ("author_or_place", page, joins("c3"), false),
        ("author_or_place", page, joins("c5"), true),
        ("author_or_place", all, joins("c4"), false),
        ("not_after", all, labelled("t1", "l1"), true),
    ] {
        let reader = Reader::open(&engine, session(role, "ann", 0), selection);
        let read = compiled(&engine, reader.await);
        let (_, held) = routed(&read.read).await;
        let change = heard_of(&store, &mut heard, vec![write.clone()]).await;
        let woken = touches(&read.read, &held, &change).await;
        assert_eq!(woken, wakes, "{role}: {selection}, {write:?}");
    }
}

/// A read that begins to execute after a commit is published has seen it. What the
/// database then says of it does not execute the read again.
#[tokio::test]
async fn an_answer_does_not_wake_a_read_that_has_seen_the_change() {
    let of = Joins::new().await;
    let hub = of.engine.change_hub();
    let taken = of.store.pool().acquire().await.unwrap();
    let (before, during) = (hub.changes(), hub.changes());
    hub.publish(of.joins.clone());
    lock(&hub.engine).skip(during.read);
    let after = hub.changes();
    drop(taken);
    while lock(&hub.engine).is_asking() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    for (changes, comes) in [(before, 2), (during, 0), (after, 0)] {
        let offers = std::iter::from_fn(|| lock(&hub.engine).next(changes.read));
        assert_eq!(offers.count(), comes);
    }
}
