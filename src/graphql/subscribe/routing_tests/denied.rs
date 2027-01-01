//! When a change is answered says nothing of the commits before it that its
//! reader may not see.
//!
//! Each read is compiled for a real query. Then it executes in no time, on a
//! clock that stands still while anything runs, so the frames of two
//! histories can be compared to the millisecond: one with the denied commits
//! and one without.

use std::hash::RandomState;
use std::sync::atomic::AtomicU64;

use super::*;
use crate::graphql::rel;

#[path = "denied_review.rs"]
mod review;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("posts")]
struct Post {
    #[id("post_id")]
    post_id: String,
    #[index]
    owner_id: String,
    title: String,
    #[readmodel(has_many = "Comment", foreign_key = "post_id")]
    comments: Vec<Comment>,
    #[readmodel(has_many = "Reading", foreign_key = "post_id")]
    readings: Vec<Reading>,
    #[readmodel(has_many = "Member", foreign_key = "post_id")]
    members: Vec<Member>,
    #[readmodel(
        many_to_many = "Tag",
        through = "post_tags",
        foreign_key = "post_id",
        target_foreign_key = "tag_id"
    )]
    tags: Vec<Tag>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("comments")]
struct Comment {
    #[id("comment_id")]
    comment_id: String,
    #[index]
    post_id: String,
    body: String,
}

/// Who may read a post. No index finds the posts of a user.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("readings")]
struct Reading {
    #[id("reading_id")]
    reading_id: String,
    post_id: String,
    user_id: String,
}

/// Who may read a post. An index finds the posts of a user.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("members")]
struct Member {
    #[id("member_id")]
    member_id: String,
    post_id: String,
    #[index]
    user_id: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("tags")]
struct Tag {
    #[id("tag_id")]
    tag_id: String,
    #[index]
    owner_id: String,
    label: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("post_tags")]
#[readmodel(primary_key = ["post_id", "tag_id"])]
struct PostTag {
    post_id: String,
    #[index]
    tag_id: String,
}

/// `cells` of a row that `M` has. Those of its key are the first `keys`.
fn put<M: RelationalReadModel>(keys: usize, cells: &[(&'static str, &str)]) -> TableMutation {
    let cells = || {
        let cells = cells.iter();
        cells.map(|(column, value)| (*column, RowValue::String(value.to_string())))
    };
    let mut values = RowValues::new();
    for (column, value) in cells() {
        values.insert(column, value);
    }
    TableMutation::UpsertRow(TableRowMutation {
        schema: M::schema(),
        key: RowKey::new(cells().take(keys)),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

fn post(id: &str, owner: &str, title: &str) -> TableMutation {
    put::<Post>(1, &[("post_id", id), ("owner_id", owner), ("title", title)])
}

fn comment(id: &str, post: &str, body: &str) -> TableMutation {
    put::<Comment>(1, &[("comment_id", id), ("post_id", post), ("body", body)])
}

fn reading(id: &str, post: &str, user: &str) -> TableMutation {
    put::<Reading>(
        1,
        &[("reading_id", id), ("post_id", post), ("user_id", user)],
    )
}

fn member(id: &str, post: &str, user: &str) -> TableMutation {
    put::<Member>(
        1,
        &[("member_id", id), ("post_id", post), ("user_id", user)],
    )
}

fn tag(id: &str, owner: &str, label: &str) -> TableMutation {
    put::<Tag>(1, &[("tag_id", id), ("owner_id", owner), ("label", label)])
}

fn tagged(post: &str, tag: &str) -> TableMutation {
    put::<PostTag>(2, &[("post_id", post), ("tag_id", tag)])
}

/// What Ann reads, with commits that change it and commits that she may not
/// see.
struct Form {
    name: &'static str,
    role: &'static str,
    selection: &'static str,
    own: Vec<TableMutation>,
    denied: Vec<TableMutation>,
}

fn forms() -> Vec<Form> {
    vec![
        Form {
            name: "offset",
            role: "owner",
            selection: "{ posts(offset: 1) { title } }",
            own: vec![post("a2", "ann", "public, edited")],
            denied: vec![post("b1", "ben", "edited")],
        },
        Form {
            name: "relationship without an index",
            role: "reader",
            selection: "{ posts { title } }",
            own: vec![post("a1", "ann", "edited"), reading("r1", "a1", "ben")],
            denied: vec![post("b1", "ben", "edited"), reading("r9", "b1", "cat")],
        },
        Form {
            name: "like",
            role: "public",
            selection: "{ posts { title } }",
            own: vec![post("a1", "ann", "public, edited")],
            denied: vec![post("b1", "ben", "edited")],
        },
        Form {
            name: "its own rows",
            role: "owner",
            selection: "{ posts { title } }",
            own: vec![post("a1", "ann", "edited")],
            denied: vec![post("b1", "ben", "edited")],
        },
        Form {
            name: "offset, and rows of its own below",
            role: "owner",
            selection: "{ posts(offset: 1) { title comments { body } } }",
            own: vec![
                post("a2", "ann", "public, edited"),
                comment("c1", "a2", "public, edited"),
            ],
            denied: vec![post("b1", "ben", "edited")],
        },
        // Here a row that Ann may not see wakes her read and no other.
        Form {
            name: "like, beside her claim",
            role: "author",
            selection: "{ posts { title } }",
            own: vec![
                post("a1", "ann", "public, edited"),
                post("a3", "ann", "public, new"),
            ],
            denied: vec![post("a4", "ann", "draft")],
        },
        Form {
            name: "like, on the comments of her posts",
            role: "owner",
            selection: "{ posts { comments { body } } }",
            own: vec![comment("c1", "a2", "public, edited")],
            denied: vec![comment("c2", "a1", "draft")],
        },
        Form {
            name: "relationship with an index",
            role: "member",
            selection: "{ posts { title } }",
            own: vec![post("a1", "ann", "edited")],
            denied: vec![post("b1", "ben", "edited"), member("m9", "b9", "ann")],
        },
        Form {
            name: "many to many",
            role: "owner",
            selection: "{ posts { title tags { label } } }",
            own: vec![
                post("a1", "ann", "edited"),
                tag("t1", "ann", "edited"),
                tagged("a2", "t1"),
            ],
            denied: vec![tagged("a1", "t2"), tag("t2", "ben", "edited")],
        },
    ]
}

fn registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    for schema in [
        Post::schema(),
        Comment::schema(),
        Reading::schema(),
        Member::schema(),
        Tag::schema(),
        PostTag::schema(),
    ] {
        registry.register_schema(schema.clone()).unwrap();
    }
    registry
}

fn engine(store: &crate::SqliteRepository) -> GraphqlEngine {
    const ROLES: [&str; 5] = ["owner", "reader", "public", "author", "member"];
    let all = || read().all_columns();
    fn open<M>() -> ModelPermissions<M> {
        ROLES.iter().fold(ModelPermissions::new(), |granted, role| {
            granted.grant(role, read().all_columns())
        })
    }
    let user = |column: &str| col(column).eq(claim("x-user-id"));
    let public = |column: &str| col(column).like("public%");
    GraphqlEngine::builder(GraphqlPool::from(store.pool().clone()))
        .identity(IdentityConfig::dev_headers())
        .roles(&ROLES)
        .model::<Post>(
            ModelPermissions::new()
                .grant("owner", all().rows(user("owner_id")))
                .grant("reader", all().rows(rel("readings", user("user_id"))))
                .grant("public", all().rows(public("title")))
                .grant("author", all().rows(user("owner_id").and(public("title"))))
                .grant("member", all().rows(rel("members", user("user_id")))),
        )
        .model::<Comment>(ModelPermissions::new().grant("owner", all().rows(public("body"))))
        .model::<Tag>(ModelPermissions::new().grant("owner", all().rows(user("owner_id"))))
        .model::<Reading>(open())
        .model::<Member>(open())
        .model::<PostTag>(open())
        .statement_timeout(PATIENCE)
        .change_stream(store.read_model_changes())
        .build()
        .unwrap()
}

/// A read that answers how many of the commits that change it it has seen.
struct Answers {
    read: Arc<Shared<PlanRead>>,
    held: Arc<Option<HeldRows>>,
    committed: Arc<AtomicU64>,
    takes: Duration,
}

impl LiveRead for Answers {
    type Meta = ();
    type Issued = ();
    type Held = Arc<Option<HeldRows>>;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<Answer<Self>>, Duration)> {
        let [(read, _)] = reads else {
            unreachable!("it executes alone");
        };
        let committed = read.committed.load(Ordering::SeqCst);
        tokio::time::sleep(read.takes).await;
        let frame = LiveFrame {
            value: Value::from(committed),
            hash: committed,
            next: RequestedLiveResume::Absent,
            meta: (),
        };
        Ok((vec![(frame, Arc::clone(&read.held))], read.takes))
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        (self.read.read.statement(resume).0, 1)
    }

    fn touched_by(&self, held: &Self::Held, change: &ReadModelChange) -> bool {
        self.read.read.touched_by(held, change)
    }

    fn interest(&self, held: &Self::Held) -> Interest {
        self.read.read.interest(held)
    }

    fn at_once(&self, held: &Self::Held, interest: &Interest, offer: &Offer) -> bool {
        self.read.read.at_once(held, interest, offer)
    }
}

/// A commit, and when it is published, in milliseconds after [`QUIET`]: one of
/// the [`Form`]'s that Ann sees, one that she may not see, or both in one.
#[derive(Clone, Copy, Debug)]
struct Commit {
    at: u64,
    own: Option<usize>,
    denied: Option<usize>,
}

fn own(at: u64, number: usize) -> Commit {
    Commit {
        at,
        own: Some(number),
        denied: None,
    }
}

fn denied(at: u64, number: usize) -> Commit {
    Commit {
        at,
        own: None,
        denied: Some(number),
    }
}

/// How long a read is open before the first commit.
const QUIET: Duration = Duration::from_secs(1);

/// A live read of Ann's, compiled.
struct Compiled {
    form: Form,
    engine: GraphqlEngine,
    read: Arc<Shared<PlanRead>>,
    held: Arc<Option<HeldRows>>,
    /// Each time the read is followed, its ticks come at the same times.
    ticks: RandomState,
}

fn published<'m>(mutations: impl Iterator<Item = &'m TableMutation>) -> ReadModelChange {
    let mut change = ReadModelChange::default();
    for mutation in mutations {
        let TableMutation::UpsertRow(write) = mutation else {
            unreachable!("every commit upserts");
        };
        let table = write.schema.table_name.clone();
        change.tables.insert(table.clone());
        change.rows.entry(table).or_default().push(RowChange {
            key: write.key.clone(),
            row: Some(write.values.clone()),
        });
    }
    change
}

impl Compiled {
    async fn new(form: Form) -> Self {
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let commit = async |mutations: &[TableMutation]| {
            let plan = TableWritePlan::new(mutations.to_vec());
            store.commit_write_plan(plan).await.unwrap();
        };
        commit(&[
            post("a1", "ann", "public, first"),
            post("a2", "ann", "public, second"),
            post("b1", "ben", "draft"),
            comment("c1", "a2", "public, first"),
            reading("r1", "a1", "ann"),
            reading("r2", "a2", "ann"),
            member("m1", "a1", "ann"),
            tag("t1", "ann", "first"),
            tag("t2", "ben", "first"),
            tagged("a1", "t1"),
        ])
        .await;
        let engine = engine(&store);
        let ann = session(form.role, "ann", 0);
        let reader = Reader::open(&engine, ann, form.selection).await;
        let [read] = <[_; 1]>::try_from(open_reads(&engine)).ok().unwrap();
        let reads = [(&read.read, RequestedLiveResume::Absent)];
        let (_, held) = PlanRead::execute(&reads).await.unwrap().0.remove(0);

        // What the forms say of the commits is so.
        let mut shows = reader.query(&engine).await;
        for denied in &form.denied {
            commit(std::slice::from_ref(denied)).await;
            assert_eq!(reader.query(&engine).await, shows, "{}", form.name);
        }
        for own in &form.own {
            commit(std::slice::from_ref(own)).await;
            let now = reader.query(&engine).await;
            assert_ne!(now, shows, "{}", form.name);
            shows = now;
        }
        drop(reader);
        while engine.live_producer_count() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        Self {
            form,
            engine,
            read,
            held: Arc::new(held),
            ticks: RandomState::new(),
        }
    }

    async fn all() -> Vec<Self> {
        let mut all = Vec::new();
        for form in forms() {
            all.push(Self::new(form).await);
        }
        tokio::time::pause();
        all
    }

    fn registry(&self) -> LiveRegistry<(), Answers> {
        let mut registry = LiveRegistry::new(Arc::new(Semaphore::new(1)));
        Arc::get_mut(&mut registry.queue).unwrap().ticks = self.ticks.clone();
        registry
    }

    fn answers(&self, takes: Duration) -> Answers {
        Answers {
            read: Arc::clone(&self.read),
            held: Arc::clone(&self.held),
            committed: Arc::default(),
            takes,
        }
    }

    /// The first ticks after [`QUIET`], in milliseconds.
    fn ticks(&self) -> Vec<u64> {
        let (queue, read) = (self.registry().queue, self.answers(Duration::ZERO));
        let quiet = queue.opened + QUIET;
        let next = |tick: &Instant| Some(queue.tick(&read, *tick));
        let ticks = std::iter::successors(Some(queue.tick(&read, quiet)), next);
        let ticks = ticks.map(|tick| (tick - quiet).as_millis() as u64);
        ticks.take(10).collect()
    }

    /// Publish `commits`, which are in order. The frames that Ann is sent
    /// while the read `takes` so long to execute: when each comes, in
    /// milliseconds after [`QUIET`], and how many commits it shows.
    async fn frames(&self, commits: &[Commit], takes: Duration) -> Vec<(u128, u64)> {
        let registry = self.registry();
        let read = self.answers(takes);
        let committed = Arc::clone(&read.committed);
        let record = Box::new(|_: &(), _| Ok(()));
        let hub = self.engine.change_hub();
        let mut stream =
            registry.subscribe(hub, (), None, RequestedLiveResume::Absent, || read, record);
        stream.next().await.unwrap().unwrap();
        let quiet = registry.queue.opened + QUIET;
        sleep_until(quiet).await;

        let publish = async {
            for commit in commits {
                sleep_until(quiet + Duration::from_millis(commit.at)).await;
                let own = commit.own.map(|number| &self.form.own[number]);
                let denied = commit.denied.map(|number| &self.form.denied[number]);
                if own.is_some() {
                    committed.fetch_add(1, Ordering::SeqCst);
                }
                hub.publish(published(own.into_iter().chain(denied)));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        };
        let mut frames = Vec::new();
        let receive = async {
            while let Some(frame) = stream.next().await {
                let Value::Number(shows) = frame.unwrap() else {
                    unreachable!("it answers a number");
                };
                frames.push((quiet.elapsed().as_millis(), shows.as_u64().unwrap()));
            }
        };
        tokio::select! {
            () = publish => {}
            () = receive => unreachable!("the subscription goes on"),
        }
        let own = commits.iter().filter_map(|commit| commit.own).count();
        let last = frames.last().map_or(0, |(_, shows)| *shows);
        assert_eq!(last, own as u64, "a commit is missed: {commits:?}");
        frames
    }

    /// The same frames come at the same times as if nothing in `commits` were
    /// denied to Ann.
    async fn hides(&self, commits: &[Commit]) {
        let seen = commits
            .iter()
            .filter_map(|commit| Some(own(commit.at, commit.own?)));
        let without = self.frames(&seen.collect::<Vec<_>>(), Duration::ZERO).await;
        let with = self.frames(commits, Duration::ZERO).await;
        assert_eq!(with, without, "{}: {commits:?}", self.form.name);
    }
}

/// Whether a commit at `at` is not just after one of `ticks`. The clock is late
/// by up to a millisecond, and an execution shows what is committed until then.
fn clear(ticks: &[u64], at: u64) -> bool {
    !ticks.iter().any(|tick| (*tick..tick + 3).contains(&at))
}

/// A read executes at most once every [`DEBOUNCE`] for changes that wait for
/// its ticks, and no such change waits for long.
#[tokio::test]
async fn ticks_are_a_debounce_apart_or_more() {
    let read = Compiled::new(forms().remove(0)).await;
    let (queue, read) = (read.registry().queue, read.answers(Duration::ZERO));
    let mut last = queue.tick(&read, queue.opened);
    let mut distances = BTreeSet::new();
    for _ in 0..10_000 {
        let next = queue.tick(&read, last);
        assert!((DEBOUNCE..=DEBOUNCE + SPREAD * 2).contains(&(next - last)));
        // It is the next one until it has come.
        assert_eq!(queue.tick(&read, next - Duration::from_nanos(1)), next);
        distances.insert(next - last);
        last = next;
    }
    // Who knows the last one does not know the next.
    assert!(distances.len() > 9_000);
}

/// Whoever knows when the reads of one statement execute, or those of another
/// server, does not know it of others.
#[tokio::test]
async fn ticks_are_those_of_a_statement_on_a_server() {
    let [read, other] = [0, 1].map(|form| Compiled::new(forms().remove(form)));
    let [read, other] = [read.await, other.await].map(|read| read.answers(Duration::ZERO));
    let servers: [LiveRegistry<(), Answers>; 2] =
        std::array::from_fn(|_| LiveRegistry::new(Arc::new(Semaphore::new(1))));
    let ticks = |server: &LiveRegistry<(), Answers>, read: &Answers| {
        let opened = server.queue.opened;
        let next = |tick: &Duration| Some(server.queue.tick(read, opened + *tick) - opened);
        let ticks = std::iter::successors(next(&Duration::ZERO), next);
        ticks.take(10).collect::<Vec<_>>()
    };
    let [one, two] = &servers;
    let known = ticks(one, &read);
    assert_eq!(ticks(one, &read), known);
    for others in [ticks(one, &other), ticks(two, &read)] {
        let same = known
            .iter()
            .zip(&others)
            .filter(|(tick, other)| tick == other);
        assert_eq!(same.count(), 0);
    }
}

/// How long before Ann's commit the other one is. The end of
/// [`ROUTED_INTERVAL`] can be between the two, and so can a tick.
const GAPS: [u64; 8] = [0, 10, 24, 26, 40, 90, 110, 130];

#[tokio::test]
async fn a_change_is_answered_as_if_no_denied_commit_came_before_it() {
    for read in Compiled::all().await {
        let ticks = read.ticks();
        for seen in 0..read.form.own.len() {
            for unseen in 0..read.form.denied.len() {
                for gap in GAPS {
                    for after_a_tick in [3, 12, 31, 57, 88, 97, 140] {
                        let at = ticks[1] + after_a_tick;
                        if clear(&ticks, at) {
                            read.hides(&[denied(at - gap, unseen), own(at, seen)]).await;
                        }
                    }
                }
            }
        }
    }
}

/// Any number of commits, at any times.
#[tokio::test]
async fn no_history_of_denied_commits_shows_in_when_the_others_are_answered() {
    let mut dice = Dice {
        state: 0x9e37_79b9_7f4a_7c15,
        rows: BTreeSet::new(),
    };
    for read in Compiled::all().await {
        let ticks = read.ticks();
        for _ in 0..300 {
            // No commit comes a number of intervals after another: which of two
            // things that happen at one instant is first would be chance.
            let mut after = (3..24).step_by(3).collect::<Vec<u64>>();
            let mut commits = Vec::new();
            for _ in 0..2 + dice.below(6) {
                let after = after.swap_remove(dice.below(after.len() as u64) as usize);
                let mut at = || after + 25 * dice.below(16);
                let at = std::iter::repeat_with(&mut at).find(|at| clear(&ticks, *at));
                let at = at.unwrap();
                commits.push(match dice.below(2) {
                    0 => denied(at, dice.below(read.form.denied.len() as u64) as usize),
                    _ => own(at, dice.below(read.form.own.len() as u64) as usize),
                });
            }
            commits.sort_by_key(|commit| commit.at);
            read.hides(&commits).await;
        }
    }
}

/// What is left: an execution for a denied commit takes its time, and a
/// change that comes meanwhile waits for it to end. If that is after the tick
/// at which it would be answered, it waits for the next one.
#[tokio::test]
async fn a_denied_commit_delays_a_change_by_its_execution_and_a_tick_at_most() {
    for read in Compiled::all().await {
        let ticks = read.ticks();
        let first = denied(ticks[1] - 40, 0);
        for takes in [10, 70, 130, 250].map(Duration::from_millis) {
            for seen in 0..read.form.own.len() {
                for after in (4..400).step_by(13) {
                    let own = own(first.at + after, seen);
                    if !clear(&ticks, own.at) {
                        continue;
                    }
                    let [with] = read.frames(&[first, own], takes).await[..] else {
                        unreachable!("one commit is for Ann");
                    };
                    let [without] = read.frames(&[own], takes).await[..] else {
                        unreachable!("one commit is for Ann");
                    };
                    let most = without.0 + (takes + SPREAD * 2).as_millis();
                    assert!(
                        (without.0..=most).contains(&with.0),
                        "{}: {} and not {}, {takes:?} each",
                        read.form.name,
                        with.0,
                        without.0,
                    );
                }
            }
        }
    }
}
