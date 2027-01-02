//! A review of when live reads execute (#668): what a commit that its reader may
//! not see still tells them, and whether a change can be missed.
//!
//! Every read here is compiled for a real query and answered by a real database,
//! on the paused clock: who asks the database blocks the one thread, so the
//! clock stands still until the answer is there.

use super::*;
use crate::graphql::live_engine::{Condition, RowRead, Scan};

#[path = "denied_taken.rs"]
mod taken;
#[path = "denied_review_two.rs"]
mod two;
#[path = "denied_unwoken.rs"]
mod unwoken;

type Log = Arc<Mutex<Vec<(u128, Value)>>>;

/// A database and its engine, on a runtime of their own.
struct Database {
    /// Never dropped: that is not allowed where a test runs.
    runtime: &'static tokio::runtime::Runtime,
    store: crate::SqliteRepository,
    engine: GraphqlEngine,
    changes: Mutex<broadcast::Receiver<ReadModelChange>>,
    _silent: broadcast::Sender<ReadModelChange>,
}

fn run<T: Send>(runtime: &tokio::runtime::Runtime, work: impl Future<Output = T> + Send) -> T {
    std::thread::scope(|scope| scope.spawn(|| runtime.block_on(work)).join().unwrap())
}

impl Database {
    fn new(seeded: Vec<TableMutation>) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let runtime: &'static _ = Box::leak(Box::new(runtime));
        // What the store publishes reaches no read by itself.
        let (silent, changes) = broadcast::channel(1);
        let (store, engine) = run(runtime, async move {
            let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
                .await
                .unwrap();
            store
                .bootstrap_table_schema_for_dev(&registry())
                .await
                .unwrap();
            if !seeded.is_empty() {
                let plan = TableWritePlan::new(seeded);
                store.commit_write_plan(plan).await.unwrap();
            }
            let engine = quiet_engine(store.pool().clone(), changes);
            (store, engine)
        });
        let changes = Mutex::new(store.read_model_changes());
        Arc::new(Self {
            runtime,
            store,
            engine,
            changes,
            _silent: silent,
        })
    }

    /// Commit, and return what the store publishes of it.
    fn commit(&self, mutations: Vec<TableMutation>) -> ReadModelChange {
        let mut guard = lock(&self.changes);
        let changes = &mut *guard;
        run(self.runtime, async {
            let plan = TableWritePlan::new(mutations);
            self.store.commit_write_plan(plan).await.unwrap();
            loop {
                let change = changes.recv().await.unwrap();
                if !change.is_empty() {
                    return change;
                }
            }
        })
    }

    fn compile(&self, role: &str, user: &str, selection: &'static str) -> Arc<Shared<PlanRead>> {
        run(self.runtime, async {
            let reader = Reader::open(&self.engine, session(role, user, 0), selection).await;
            let [read] = <[_; 1]>::try_from(open_reads(&self.engine)).ok().unwrap();
            drop(reader);
            while self.engine.inner.live.plans.len() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            read
        })
    }

    fn answer(&self, read: &PlanRead) -> Value {
        let reads = [(read, RequestedLiveResume::Absent)];
        let (mut answers, _) = run(self.runtime, PlanRead::execute(&reads)).unwrap();
        answers.remove(0).0.value
    }
}

/// As [`engine`], with counts, and it hears of `changes` alone.
fn quiet_engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    const ROLES: [&str; 6] = ["owner", "reader", "public", "author", "member", "blogger"];
    let all = || read().all_columns().aggregations();
    fn open<M>() -> ModelPermissions<M> {
        ROLES.iter().fold(ModelPermissions::new(), |granted, role| {
            granted.grant(role, read().all_columns().aggregations())
        })
    }
    let user = |column: &str| col(column).eq(claim("x-user-id"));
    let public = |column: &str| col(column).like("public%");
    // A blogger reads every comment on a post that they see.
    let comments = ROLES[..5]
        .iter()
        .fold(ModelPermissions::new(), |granted, role| {
            granted.grant(role, all().rows(public("body")))
        })
        .grant("blogger", all());
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&ROLES)
        .model::<Post>(
            ModelPermissions::new()
                .grant("owner", all().rows(user("owner_id")))
                .grant("blogger", all().rows(user("owner_id")))
                .grant("reader", all().rows(rel("readings", user("user_id"))))
                .grant("public", all().rows(public("title")))
                .grant("author", all().rows(user("owner_id").and(public("title"))))
                .grant("member", all().rows(rel("members", user("user_id")))),
        )
        .model::<Comment>(comments)
        .model::<Tag>(ModelPermissions::new().grant("owner", all().rows(user("owner_id"))))
        .model::<Reading>(open())
        .model::<Member>(open())
        .model::<PostTag>(open())
        .statement_timeout(PATIENCE)
        .change_stream(changes)
        .build()
        .unwrap()
}

/// A compiled read that the database answers, in `takes` of the paused clock
/// after it looked.
struct Real {
    read: Arc<Shared<PlanRead>>,
    database: Arc<Database>,
    takes: Duration,
    /// When each execution looked at the database, and what it saw.
    log: Log,
    opened: Instant,
}

impl LiveRead for Real {
    type Meta = ();
    type Issued = ();
    type Held = Option<HeldRows>;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<Answer<Self>>, Duration)> {
        let (first, _) = &reads[0];
        let plans = reads.iter();
        let plans: Vec<_> = plans
            .map(|(read, _)| (&read.read.read, RequestedLiveResume::Absent))
            .collect();
        let (answers, _) = run(first.database.runtime, PlanRead::execute(&plans))?;
        let at = first.opened.elapsed().as_millis();
        tokio::time::sleep(first.takes).await;
        let answers = answers
            .into_iter()
            .zip(reads)
            .map(|((frame, held), (read, _))| {
                lock(&read.log).push((at, frame.value.clone()));
                let frame = LiveFrame {
                    value: frame.value,
                    hash: frame.hash,
                    next: RequestedLiveResume::Absent,
                    meta: (),
                };
                (frame, held)
            });
        Ok((answers.collect(), first.takes))
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        self.read.read.statement(resume)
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

fn delete_row<M: RelationalReadModel>(keys: &[(&'static str, &str)]) -> TableMutation {
    let keys = keys.iter();
    let keys = keys.map(|(column, value)| (*column, RowValue::String(value.to_string())));
    TableMutation::DeleteRow(DeleteTableRowMutation {
        schema: M::schema(),
        key: RowKey::new(keys),
        expected_version: ExpectedVersion::Any,
    })
}

/// A seed of its own for each run, printed, or the one that is asked for.
fn seed() -> u64 {
    let seed = match std::env::var("REVIEW_SEED") {
        Ok(seed) => seed.parse().unwrap(),
        Err(_) => {
            let now = std::time::SystemTime::now();
            let since = now.duration_since(std::time::UNIX_EPOCH).unwrap();
            since.as_nanos() as u64 | 1
        }
    };
    println!("REVIEW_SEED={seed}");
    seed
}

fn rounds(default: usize) -> usize {
    let rounds = std::env::var("REVIEW_ROUNDS");
    rounds.map_or(default, |rounds| rounds.parse().unwrap())
}

fn dice(seed: u64) -> Dice {
    Dice {
        state: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
        rows: BTreeSet::new(),
    }
}

// ---- 1. Missed changes -----------------------------------------------------

/// What Ann, Ben and Cat each read, in the forms that routing tells apart.
const READ: [(&str, &str); 23] = [
    ("blogger", "{ posts { title comments { body } } }"),
    ("blogger", "{ posts(offset: 1) { title comments { body } } }"),
    ("blogger", "{ posts { comments(offset: 1) { body } } }"),
    (
        "blogger",
        "{ posts(offset: 1, limit: 1, order_by: [{ title: desc }]) { title comments(offset: 1, limit: 1) { body } } }",
    ),
    (
        "owner",
        r#"{ posts(offset: 1, where: { title: { _neq: "draft 0" } }) { title } }"#,
    ),
    ("owner", "{ posts { title tags(offset: 1) { label } } }"),
    ("blogger", "{ posts(limit: 1) { comments(limit: 1) { body } } }"),
    ("owner", "{ posts(offset: 1) { title } }"),
    ("owner", "{ posts(offset: 1) { title comments { body } } }"),
    ("owner", "{ posts { post_id title tags { label } } }"),
    (
        "owner",
        "{ posts(limit: 2, order_by: [{ title: desc }]) { title comments(limit: 1, order_by: [{ body: asc }]) { body } } }",
    ),
    (
        "owner",
        "{ posts { title comments_aggregate { aggregate { count } } } }",
    ),
    (
        "owner",
        r#"{ posts(where: { comments: { body: { _eq: "public 1" } } }) { title } }"#,
    ),
    (
        "owner",
        r#"{ posts(where: { title: { _like: "public%" } }) { title comments { body } } }"#,
    ),
    ("reader", "{ posts { title } }"),
    ("reader", "{ posts(offset: 1) { title comments { body } } }"),
    ("public", "{ posts { title } }"),
    ("public", "{ posts(limit: 2, offset: 1) { title comments { body } } }"),
    ("author", "{ posts { title } }"),
    ("author", "{ posts(limit: 1) { title comments { body } } }"),
    ("member", "{ posts { title } }"),
    ("member", "{ posts { title members { user_id } comments { body } } }"),
    ("member", "{ posts(limit: 1, offset: 1) { title } }"),
];

/// Any write to any table of a small world.
fn any_mutation(dice: &mut Dice) -> TableMutation {
    let mut pick = |from: &[&'static str]| from[dice.below(from.len() as u64) as usize];
    const USERS: [&str; 3] = ["ann", "ben", "cat"];
    let post_id = pick(&["p0", "p1", "p2", "p3", "p4"]);
    let user = pick(&USERS);
    let text = pick(&["public 0", "public 1", "public 2", "draft 0", "draft 1"]);
    let id = pick(&["i0", "i1", "i2", "i3", "i4", "i5"]);
    let gone = pick(&["stays", "stays", "stays", "goes"]) == "goes";
    match (
        pick(&[
            "post", "post", "comment", "comment", "reading", "member", "tag", "tagged",
        ]),
        gone,
    ) {
        ("post", false) => post(post_id, user, text),
        ("post", true) => delete_row::<Post>(&[("post_id", post_id)]),
        ("comment", false) => comment(id, post_id, text),
        ("comment", true) => delete_row::<Comment>(&[("comment_id", id)]),
        ("reading", false) => reading(id, post_id, user),
        ("reading", true) => delete_row::<Reading>(&[("reading_id", id)]),
        ("member", false) => member(id, post_id, user),
        ("member", true) => delete_row::<Member>(&[("member_id", id)]),
        ("tag", false) => tag(id, user, text),
        ("tag", true) => delete_row::<Tag>(&[("tag_id", id)]),
        (_, false) => tagged(post_id, id),
        (_, true) => delete_row::<PostTag>(&[("post_id", post_id), ("tag_id", id)]),
    }
}

/// Something that happens to the engine at an instant.
enum Event {
    Commit(Vec<TableMutation>),
    /// The engine hears of the commits with these numbers, as one change.
    Hears(Vec<usize>),
}

/// How much of a change the engine is told.
fn told(dice: &mut Dice, mut change: ReadModelChange) -> ReadModelChange {
    match dice.below(24) {
        // A rebuild names its tables.
        0 => change.rows.clear(),
        // A receiver that lagged knows nothing.
        1 => change = ReadModelChange::default(),
        _ => {}
    }
    change
}

/// Whoever holds a live read is shown what the database has soon after the
/// engine hears of each commit: nothing is dropped, and no execution is on a
/// snapshot older than what woke it.
async fn nothing_is_missed(seed: u64) -> usize {
    let mut dice = dice(seed);
    let seeded = (0..12).map(|_| any_mutation(&mut dice));
    let mut rows = BTreeSet::new();
    // One write to a row in a commit.
    let seeded = seeded.filter(|mutation| rows.insert(format!("{:?}", key_of(mutation))));
    let database = Database::new(seeded.collect());
    let takes = [0, 0, 3, 40, 160][dice.below(5) as usize];
    let takes = Duration::from_millis(takes);
    let permits = [1, 2, 8][dice.below(3) as usize];
    let registry: LiveRegistry<usize, Real> = LiveRegistry::new(Arc::new(Semaphore::new(permits)));
    let opened = Instant::now();
    let hub = database.engine.change_hub();

    let mut reads = Vec::new();
    for number in 0..6 {
        let (role, selection) = READ[dice.below(READ.len() as u64) as usize];
        let user = ["ann", "ben", "cat"][dice.below(3) as usize];
        let read = database.compile(role, user, selection);
        let log = Log::default();
        let real = Real {
            read: Arc::clone(&read),
            database: Arc::clone(&database),
            takes,
            log: Arc::clone(&log),
            opened,
        };
        let record = Box::new(|_: &(), _| Ok(()));
        let stream = registry.subscribe(
            hub,
            number,
            None,
            RequestedLiveResume::Absent,
            || real,
            record,
        );
        reads.push((format!("{user}, {role}: {selection}"), read, log, stream));
    }
    for (_, _, _, stream) in &mut reads {
        stream.next().await.unwrap().unwrap();
    }

    // Other processes commit too: their commits are heard of later, several at
    // once.
    let start = opened.elapsed().as_millis() as u64 + 20;
    let mut events = Vec::new();
    let commits = 4 + dice.below(24) as usize;
    let mut at = start;
    for number in 0..commits {
        at += [0, 1, 7, 20, 30, 90, 160][dice.below(7) as usize] + dice.below(5);
        let mut rows = BTreeSet::new();
        let mutations = (0..=dice.below(2)).map(|_| any_mutation(&mut dice));
        let mutations = mutations.filter(|mutation| rows.insert(format!("{:?}", key_of(mutation))));
        events.push((at, Event::Commit(mutations.collect())));
        let late = [0, 0, dice.below(26)][dice.below(3) as usize];
        events.push((at + late, Event::Hears(vec![number])));
    }
    events.sort_by_key(|(at, _)| *at);

    // The answers after each commit, and the changes the store publishes.
    let answers = |reads: &[(String, Arc<Shared<PlanRead>>, Log, LiveQueryStream)]| {
        let reads = reads.iter();
        reads
            .map(|(_, read, _, _)| database.answer(&read.read))
            .collect::<Vec<_>>()
    };
    let mut truth = vec![answers(&reads)];
    let mut changes = Vec::new();
    // When the engine heard of something, and how many commits there were then.
    let mut heard = Vec::new();
    let mut story = Vec::new();
    for (at, event) in events {
        sleep_until(opened + Duration::from_millis(at)).await;
        match event {
            Event::Commit(mutations) => {
                story.push(format!("{at}: commit {mutations:?}"));
                changes.push(Some(database.commit(mutations)));
                truth.push(answers(&reads));
            }
            Event::Hears(numbers) => {
                for number in numbers {
                    story.push(format!("{at}: hears of {number}"));
                    let change = changes[number].take().unwrap();
                    hub.publish(told(&mut dice, change));
                    heard.push((opened.elapsed().as_millis(), number, truth.len() - 1));
                }
            }
        }
    }
    // A tick, and the turn of each other read and of the refreshes before it.
    let most = (DEBOUNCE * 2 + ROUTED_INTERVAL + takes * 50).as_millis() + 5;
    tokio::time::sleep(Duration::from_millis(most as u64 * 4)).await;

    let mut checked = 0;
    for (index, (name, _, log, stream)) in reads.iter_mut().enumerate() {
        let log = lock(log).clone();
        let mut last = log.first().unwrap().1.clone();
        while let Some(frame) = stream.next().now_or_never() {
            last = frame.unwrap().unwrap();
        }
        let now = &truth.last().unwrap()[index];
        assert_eq!(
            &last,
            now,
            "seed {seed}, {name}: the last frame\n{}",
            story.join("\n")
        );
        for (at, number, _) in &heard {
            // What this commit alone did to the answer.
            let (before, after) = (&truth[*number][index], &truth[number + 1][index]);
            if before == after {
                continue;
            }
            // Did an execution that looked before the engine heard of it show it
            // already, that is, after the commit?
            checked += 1;
            let next = log.iter().find(|(looked, _)| looked >= at);
            let soon = next.is_some_and(|(looked, _)| looked - at <= most);
            // Else the last look before must have seen the commit, and maybe later
            // ones: they are heard of in any order.
            let seen = log.iter().rfind(|(looked, _)| looked < at);
            let since = &truth[*number + 1..];
            let seen =
                seen.is_some_and(|(_, saw)| since.iter().any(|answers| answers[index] == *saw));
            assert!(
                soon || seen,
                "seed {seed}, {name}: commit {number}, heard of at {at}, in {most} ms\n{log:?}\n{}",
                story.join("\n")
            );
        }
    }
    checked
}

fn key_of(mutation: &TableMutation) -> (String, RowKey) {
    match mutation {
        TableMutation::UpsertRow(row) => (row.schema.table_name.clone(), row.key.clone()),
        TableMutation::DeleteRow(row) => (row.schema.table_name.clone(), row.key.clone()),
        _ => unreachable!("rows are put and deleted"),
    }
}

#[tokio::test(start_paused = true)]
async fn no_change_is_missed_in_random_histories() {
    let first = seed();
    let (rounds, mut checked) = (rounds(40), 0);
    for round in 0..rounds as u64 {
        checked += nothing_is_missed(first.wrapping_add(round)).await;
    }
    println!("{rounds} histories, {checked} changes of an answer");
    assert!(checked > rounds, "{checked}");
}

// ---- 2. The signal ---------------------------------------------------------

/// An engine that Ann follows one read on, and everybody else what they like.
struct Scene {
    database: Arc<Database>,
    registry: LiveRegistry<String, Work>,
    opened: Instant,
}

/// A frame: when it comes, in milliseconds after the scene opened, and what it
/// shows.
type Frames = Vec<(u128, Value)>;

/// A read of the scene: a real one, or one that only takes its time.
enum Work {
    Real(Real),
    Busy(String, Duration),
}

impl LiveRead for Work {
    type Meta = ();
    type Issued = ();
    type Held = Option<HeldRows>;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<Answer<Self>>, Duration)> {
        match reads[0].0 {
            Self::Busy(_, takes) => {
                tokio::time::sleep(*takes).await;
                let frame = LiveFrame {
                    value: Value::Null,
                    hash: 0,
                    next: RequestedLiveResume::Absent,
                    meta: (),
                };
                Ok((vec![(frame, None)], *takes))
            }
            Self::Real(_) => {
                let reads = reads.iter().filter_map(|(read, resume)| match read {
                    Self::Real(read) => Some((read, resume.clone())),
                    Self::Busy(..) => None,
                });
                Real::execute(&reads.collect::<Vec<_>>()).await
            }
        }
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        match self {
            Self::Real(read) => read.statement(resume),
            Self::Busy(name, _) => (name, 1),
        }
    }

    fn touched_by(&self, held: &Self::Held, change: &ReadModelChange) -> bool {
        matches!(self, Self::Real(read) if read.touched_by(held, change))
    }

    fn interest(&self, held: &Self::Held) -> Interest {
        match self {
            Self::Real(read) => read.interest(held),
            Self::Busy(..) => Interest::default(),
        }
    }

    fn at_once(&self, held: &Self::Held, interest: &Interest, offer: &Offer) -> bool {
        matches!(self, Self::Real(read) if read.at_once(held, interest, offer))
    }
}

impl Scene {
    fn new(seeded: Vec<TableMutation>) -> Self {
        let database = Database::new(seeded);
        Self {
            database,
            registry: LiveRegistry::new(Arc::new(Semaphore::new(DEFAULT_LIVE_CONCURRENCY))),
            opened: Instant::now(),
        }
    }

    /// A scene like this one, from now on, whose ticks come as long after its
    /// start.
    fn again(&self, seeded: Vec<TableMutation>) -> Self {
        let mut scene = Self::new(seeded);
        let queue = Arc::get_mut(&mut scene.registry.queue).unwrap();
        queue.ticks = self.registry.queue.ticks.clone();
        let _ = queue;
        scene
    }

    /// The ticks of `work` from `from` to `to`, in milliseconds after the start.
    fn ticks(&self, work: &Work, from: u64, to: u64) -> Vec<u64> {
        let mut ticks = Vec::new();
        let _ = (work, from, to);
        let mut at = self.opened + Duration::from_millis(from);
        while at < self.opened + Duration::from_millis(to) {
            at = self.registry.queue.tick(work, at);
            ticks.push((at - self.opened).as_millis() as u64);
        }
        ticks.sort_unstable();
        ticks
    }

    fn real(&self, role: &str, user: &str, selection: &'static str, takes: Duration) -> Work {
        Work::Real(Real {
            read: self.database.compile(role, user, selection),
            database: Arc::clone(&self.database),
            takes,
            log: Log::default(),
            opened: self.opened,
        })
    }

    /// Ann follows `work` while `commits` are made, each so many milliseconds
    /// after the start: the frames she is sent after the first.
    async fn frames(&self, work: Work, commits: &[(u64, Vec<TableMutation>)]) -> Frames {
        let mut stream = self.follow("ann", work);
        stream.next().await.unwrap().unwrap();
        let commit = async {
            for (at, mutations) in commits {
                sleep_until(self.opened + Duration::from_millis(*at)).await;
                self.commit(mutations.clone());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        };
        let mut frames = Vec::new();
        let receive = async {
            while let Some(frame) = stream.next().await {
                frames.push((self.opened.elapsed().as_millis(), frame.unwrap()));
            }
        };
        tokio::select! {
            () = commit => {}
            () = receive => unreachable!("the subscription goes on"),
        }
        frames
    }

    fn follow(&self, key: impl Into<String>, work: Work) -> LiveQueryStream {
        let record = Box::new(|_: &(), _| Ok(()));
        let hub = self.database.engine.change_hub();
        let resume = RequestedLiveResume::Absent;
        self.registry
            .subscribe(hub, key.into(), None, resume, || work, record)
    }

    /// `user` opens a live query, and has its first frame.
    async fn open(
        &self,
        key: &str,
        role: &str,
        user: &str,
        selection: &'static str,
        takes: Duration,
    ) -> LiveQueryStream {
        let mut stream = self.follow(key, self.real(role, user, selection, takes));
        stream.next().await.unwrap().unwrap();
        stream
    }

    fn commit(&self, mutations: Vec<TableMutation>) {
        let change = self.database.commit(mutations);
        self.database.engine.change_hub().publish(change);
    }
}

fn micros(since: Instant) -> u64 {
    since.elapsed().as_micros() as u64
}

/// A subscriber learns when ticks come from nothing but the times of their own
/// frames. If a denied commit wakes their read, all that hides it after the tick
/// is that the read has executed, and whoever keeps the engine busy for that
/// long, by reads that they open, holds it back.
///
/// On the paused clock, and with reads that only take their time:
/// `a_busy_engine_on_postgres_does_not_tell_a_denied_commit` tries it with real
/// ones, where it told nothing.
#[tokio::test(start_paused = true)]
async fn who_keeps_the_engine_busy_cannot_tell_a_denied_commit_from_none() {
    let mut dice = dice(seed());
    let seeded = vec![
        post("a1", "ann", "public, first"),
        post("a2", "ann", "public, second"),
        post("b1", "ben", "draft"),
    ];
    let scene = Scene::new(seeded);
    let none = Duration::ZERO;
    let offset = "{ posts(offset: 1) { title } }";
    let mut ann = scene.open("ann", "owner", "ann", offset, none).await;
    let epoch = Instant::now();
    let mut edits = 0;
    let mut edit = || {
        edits += 1;
        post("a2", "ann", &format!("public, {edits}"))
    };

    // She edits her own post at any time, and notes when the frame comes.
    let period = TICK_INTERVAL.as_micros() as u64;
    let mut phases = Vec::new();
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_micros(200_000 + dice.below(300_000))).await;
        scene.commit(vec![edit()]);
        ann.next().await.unwrap().unwrap();
        phases.push(micros(epoch) % period);
    }
    // The longest time without a frame ends where ticks come.
    phases.sort_unstable();
    let gaps = (0..phases.len()).map(|index| {
        let next = phases[(index + 1) % phases.len()];
        ((next + period - phases[index]) % period, next)
    });
    let (_, start) = gaps.max().unwrap();

    // A round: perhaps Ben writes a row of his own. Then Ann opens some reads
    // that take 10ms each, edits her post once the tick must be over, and
    // notes when the frame comes.
    let mut told = [[0; 2]; 2];
    for round in 0..rounds(200) {
        let now = micros(epoch);
        let slot = (now / period + 4) * period + start;
        let bens = dice.below(2) == 1;
        // At any time since the last tick.
        let when = slot - 100_000 + dice.below(100_000);
        sleep_until(epoch + Duration::from_micros(when)).await;
        if bens {
            scene.commit(vec![post("b1", "ben", &format!("draft {round}"))]);
        }
        sleep_until(epoch + Duration::from_micros(slot - 2_000)).await;
        let busy = (0..56).map(|number| {
            let name = format!("{round}, {number}");
            let work = Work::Busy(name.clone(), Duration::from_millis(10));
            let mut stream = scene.follow(name, work);
            tokio::spawn(async move { stream.next().await })
        });
        let busy: Vec<_> = busy.collect();
        sleep_until(epoch + Duration::from_micros(slot + 5_000)).await;
        scene.commit(vec![edit()]);
        let edited = Instant::now();
        ann.next().await.unwrap().unwrap();
        // The next tick is 97 ms after the edit.
        let guess = edited.elapsed() < Duration::from_millis(90);
        told[usize::from(bens)][usize::from(guess)] += 1;
        for busy in busy {
            busy.await.unwrap();
        }
    }
    let [[silent, wrong], [missed, caught]] = told;
    println!("none: {silent} taken for none, {wrong} for one; one: {missed} taken for none, {caught} for one");
    let right = silent + caught;
    let of = silent + wrong + missed + caught;
    assert!(right * 100 < of * 65, "{right} of {of} guesses are right");
}

/// The first millisecond after `from` that no tick of the read comes in for a
/// while.
fn just_after_a_tick(scene: &Scene, work: &Work, from: u64) -> u64 {
    let ticks = scene.ticks(work, from, from + 2_000);
    ticks.first().map_or(from, |tick| tick + 5)
}

/// Ann is no longer a member of Ben's post. That decides only what she sees, so
/// it waits for a tick. Meanwhile Ben writes to the post, which she may not see
/// any more. The time of the frame that takes the post from her must not say so.
#[tokio::test(start_paused = true)]
async fn a_write_to_a_post_that_ann_was_just_removed_from_does_not_move_her_frame() {
    let seeded = vec![
        post("b1", "ben", "draft"),
        member("m1", "b1", "ann"),
        post("b2", "ben", "other"),
        member("m2", "b2", "ann"),
    ];
    let selection = "{ posts { title } }";
    for after in [10, 30, 60, 80] {
        let scene = Scene::new(seeded.clone());
        let work = scene.real("member", "ann", selection, Duration::ZERO);
        let removed = just_after_a_tick(&scene, &work, 1_000);
        let first = scene.again(seeded.clone());
        let commits = vec![(removed, vec![delete_row::<Member>(&[("member_id", "m1")])])];
        let work = first.real("member", "ann", selection, Duration::ZERO);
        let without = first.frames(work, &commits).await;
        let second = scene.again(seeded.clone());
        let bens = (removed + after, vec![post("b1", "ben", "secret")]);
        let work = second.real("member", "ann", selection, Duration::ZERO);
        let with = second.frames(work, &[commits[0].clone(), bens]).await;
        println!("removed at {removed}, {after} ms later Ben writes: {with:?}, else {without:?}");
        assert_eq!(with, without, "Ben writes {after} ms after Ann was removed");
    }
}

/// Ann gives a post away, and soon its new owner comments on it.
#[tokio::test(start_paused = true)]
async fn a_comment_on_a_post_that_ann_just_gave_away_does_not_move_her_frame() {
    let seeded = vec![
        post("a1", "ann", "first"),
        post("a2", "ann", "second"),
        post("a3", "ann", "third"),
    ];
    let selection = "{ posts(offset: 1) { title comments { body } } }";
    let scene = Scene::new(seeded.clone());
    let work = scene.real("blogger", "ann", selection, Duration::ZERO);
    let given = just_after_a_tick(&scene, &work, 1_000);
    let commits = vec![(given, vec![post("a3", "ben", "third")])];
    let first = scene.again(seeded.clone());
    let work = first.real("blogger", "ann", selection, Duration::ZERO);
    let without = first.frames(work, &commits).await;
    let second = scene.again(seeded);
    let bens = (given + 20, vec![comment("c1", "a3", "not for Ann")]);
    let work = second.real("blogger", "ann", selection, Duration::ZERO);
    let with = second.frames(work, &[commits[0].clone(), bens]).await;
    println!("given at {given}: {with:?}, else {without:?}");
    assert_eq!(with, without);
}

/// The rows of the world, by table and key.
#[derive(Clone, Default)]
struct World(std::collections::BTreeMap<(String, String), TableMutation>);

fn cell(mutation: &TableMutation, column: &str) -> String {
    let TableMutation::UpsertRow(row) = mutation else {
        unreachable!("only rows that are there are kept");
    };
    match row.values.get(column) {
        Some(RowValue::String(text)) => text.clone(),
        other => unreachable!("{column} is {other:?}"),
    }
}

impl World {
    fn apply(&mut self, mutation: &TableMutation) {
        let (table, key) = key_of(mutation);
        let key = (table, format!("{key:?}"));
        match mutation {
            TableMutation::DeleteRow(_) => self.0.remove(&key),
            _ => self.0.insert(key, mutation.clone()),
        };
    }

    fn rows<'w>(&'w self, table: &'w str) -> impl Iterator<Item = &'w TableMutation> {
        let rows = self.0.iter().filter(move |((of, _), _)| of == table);
        rows.map(|(_, row)| row)
    }

    /// Whether Ann may see `post` in `role`.
    fn sees_post(&self, role: &str, post: &str) -> bool {
        let named = |table: &'static str| {
            let mut rows = self.rows(table);
            rows.any(|row| cell(row, "post_id") == post && cell(row, "user_id") == "ann")
        };
        let mut posts = self
            .rows("posts")
            .filter(|row| cell(row, "post_id") == post);
        posts.next().is_some_and(|row| {
            let hers = cell(row, "owner_id") == "ann";
            let public = cell(row, "title").starts_with("public");
            match role {
                "owner" | "blogger" => hers,
                "reader" => named("readings"),
                "public" => public,
                "author" => hers && public,
                _ => named("members"),
            }
        })
    }

    /// Whether Ann may see anything of `row`. `None`: the row is none that the
    /// question makes sense for.
    fn sees(&self, role: &str, row: &TableMutation) -> Option<bool> {
        Some(match key_of(row).0.as_str() {
            "posts" => self.sees_post(role, &cell(row, "post_id")),
            "comments" => {
                (role == "blogger" || cell(row, "body").starts_with("public"))
                    && self.sees_post(role, &cell(row, "post_id"))
            }
            "tags" => cell(row, "owner_id") == "ann",
            "members" => self.sees_post(role, &cell(row, "post_id")),
            _ => return None,
        })
    }
}

/// Random commits, and among them some that write a row that Ann may not see
/// just as it is. Without those the database is the same at every moment, so her
/// frames must be the same too, to the millisecond.
#[tokio::test(start_paused = true)]
async fn no_random_denied_commit_shows_in_the_times_of_the_frames() {
    let first_seed = seed();
    let (mut compared, mut told) = (0, Vec::new());
    for round in 0..rounds(60) as u64 {
        let seed = first_seed.wrapping_add(round);
        let mut dice = dice(seed);
        let (role, selection) = READ[dice.below(READ.len() as u64) as usize];
        let mut world = World::default();
        let seeded: Vec<_> = (0..24).map(|_| any_mutation(&mut dice)).collect();
        seeded.iter().for_each(|mutation| world.apply(mutation));
        let seeded: Vec<_> = world.0.values().cloned().collect();

        let template = Scene::new(Vec::new());
        let work = template.real(role, "ann", selection, Duration::ZERO);
        let ticks = template.ticks(&work, 900, 3_000);
        // As in `no_history_of_denied_commits_shows_in_when_the_others_are_answered`.
        let mut after = (3..24).step_by(3).collect::<Vec<u64>>();
        let mut times = Vec::new();
        for _ in 0..3 + dice.below(5) {
            let after = after.swap_remove(dice.below(after.len() as u64) as usize);
            let mut at = || 1_000 + after + 25 * dice.below(16);
            let at = std::iter::repeat_with(&mut at).find(|at| clear(&ticks, *at));
            times.push(at.unwrap());
        }
        times.sort_unstable();
        let (mut open, mut denied) = (Vec::new(), Vec::<(u64, Vec<TableMutation>)>::new());
        for at in times {
            let rows: Vec<_> = world.0.values().cloned().collect();
            let hidden = rows
                .iter()
                .filter(|row| world.sees(role, row) == Some(false))
                .collect::<Vec<_>>();
            if dice.below(2) == 0 && !hidden.is_empty() {
                let row = hidden[dice.below(hidden.len() as u64) as usize].clone();
                denied.push((at, vec![row]));
            } else {
                let mutation = any_mutation(&mut dice);
                world.apply(&mutation);
                open.push((at, vec![mutation]));
            }
        }
        let scene = template.again(seeded.clone());
        let work = scene.real(role, "ann", selection, Duration::ZERO);
        let without = scene.frames(work, &open).await;
        if denied.is_empty() {
            continue;
        }
        let mut all = open.clone();
        all.extend(denied.iter().cloned());
        all.sort_by_key(|(at, _)| *at);
        let scene = template.again(seeded);
        let work = scene.real(role, "ann", selection, Duration::ZERO);
        let with = scene.frames(work, &all).await;
        compared += 1;
        if with != without {
            let times = |frames: &Frames| frames.iter().map(|(at, _)| *at).collect::<Vec<_>>();
            told.push(format!(
                "seed {seed}, {role}: {selection}\n  denied {denied:?}\n  open {open:?}\n  ticks {ticks:?}\n  with {:?}\n  without {:?}",
                times(&with),
                times(&without)
            ));
        }
    }
    println!("{compared} histories compared, {} tell", told.len());
    for told in told.iter().take(5) {
        println!("{told}");
    }
    assert!(told.is_empty(), "{} of {compared}", told.len());
}

// ---- 3. Who waits for whom -------------------------------------------------

/// A read of an engine with thousands.
enum Crowded {
    /// Somebody of an org, whose notes the policy admits by `like` beside the
    /// claim: a commit to one wakes them all, each for a row of its own, and the
    /// row does not say whether they see it.
    OfAnOrg(RowRead),
    /// A list with an offset, an external read, a role without a policy: any
    /// change to its table wakes it.
    OfATable(String),
}

struct Crowd {
    read: Crowded,
    takes: Duration,
    executed: Arc<Mutex<Vec<Instant>>>,
    looks: Arc<AtomicU64>,
}

impl LiveRead for Crowd {
    type Meta = ();
    type Issued = ();
    type Held = HeldRows;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<Answer<Self>>, Duration)> {
        let now = Instant::now();
        let takes = reads[0].0.takes;
        tokio::time::sleep(takes).await;
        let answers = reads.iter().map(|(read, _)| {
            let mut executed = lock(&read.executed);
            executed.push(now);
            let number = executed.len() as u64;
            let frame = LiveFrame {
                value: Value::from(number),
                hash: number,
                next: RequestedLiveResume::Absent,
                meta: (),
            };
            (frame, RowRead::default().hold(&Default::default()))
        });
        Ok((answers.collect(), takes))
    }

    fn statement(&self, _: &RequestedLiveResume) -> (&str, usize) {
        match &self.read {
            Crowded::OfAnOrg(_) => ("org", MOST_TOGETHER),
            Crowded::OfATable(table) => (table, MOST_TOGETHER),
        }
    }

    fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        self.looks.fetch_add(1, Ordering::Relaxed);
        match &self.read {
            Crowded::OfAnOrg(rows) => rows.touched_by(held, change),
            Crowded::OfATable(table) => names_a_table(change, std::slice::from_ref(table)),
        }
    }

    fn interest(&self, held: &HeldRows) -> Interest {
        match &self.read {
            Crowded::OfAnOrg(rows) => rows.interest(held),
            Crowded::OfATable(table) => Interest::tables([table]),
        }
    }

    // As `PlanRead` decides it. (head)
    fn at_once(&self, held: &HeldRows, interest: &Interest, offer: &Offer) -> bool {
        self.looks.fetch_add(1, Ordering::Relaxed);
        match &self.read {
            Crowded::OfAnOrg(rows) => shows(rows, held, interest, offer),
            Crowded::OfATable(_) => false,
        }
    }
}

fn shows(rows: &RowRead, held: &HeldRows, interest: &Interest, offer: &Offer) -> bool {
    rows.shows(held, interest, &offer.change)
}

struct Hall {
    hub: ChangeHub,
    registry: LiveRegistry<String, Crowd>,
    takes: Duration,
    /// How often any of its reads looked at a change.
    looks: Arc<AtomicU64>,
}

impl Hall {
    fn new(takes: Duration) -> Self {
        Self {
            hub: ChangeHub::new(),
            registry: LiveRegistry::new(Arc::new(Semaphore::new(DEFAULT_LIVE_CONCURRENCY))),
            takes,
            looks: Arc::default(),
        }
    }

    fn follow(&self, key: String, read: Crowded) -> (LiveQueryStream, Arc<Mutex<Vec<Instant>>>) {
        let executed = Arc::<Mutex<Vec<_>>>::default();
        let crowd = Crowd {
            read,
            takes: self.takes,
            executed: Arc::clone(&executed),
            looks: Arc::clone(&self.looks),
        };
        let record = Box::new(|_: &(), _| Ok(()));
        let resume = RequestedLiveResume::Absent;
        let stream = self
            .registry
            .subscribe(&self.hub, key, None, resume, || crowd, record);
        (stream, executed)
    }

    /// Who reads the notes of org 1.
    fn of_an_org(&self) -> Crowded {
        let scan = Scan {
            id: 0,
            schema: Arc::new(LiveNotes::schema().clone()),
            condition: Condition {
                policy: col("org")
                    .eq(claim("x-org"))
                    .and(col("body").like("public%")),
                ..Condition::default()
            },
            claims: vec![("x-org".into(), "1".into())],
            within: None,
            related: Vec::new(),
            found_by: Vec::new(),
        };
        let mut read = RowRead {
            scans: vec![scan],
            ..RowRead::default()
        };
        self.hub.watch(&mut read);
        Crowded::OfAnOrg(read)
    }
}

/// A commit of a note of org 1.
fn note_of_the_org(number: usize) -> ReadModelChange {
    let TableMutation::UpsertRow(write) = write("n", None, 1, true, &format!("draft {number}"))
    else {
        unreachable!("a row is written");
    };
    let row = RowChange {
        key: write.key,
        row: Some(write.values),
    };
    ReadModelChange {
        rows: [(TABLE.to_string(), vec![row])].into(),
        ..ReadModelChange::new([TABLE])
    }
}

const FLOOD: Duration = Duration::from_secs(4);

/// How long the one reader of another table waits for a change, while `members`
/// of an org follow its notes and one of them is written every `every`, for
/// [`FLOOD`].
async fn answered_beside(members: usize, every: Duration, takes: Duration) -> Duration {
    let hall = Hall::new(takes);
    let (mut other, executed) = hall.follow("other".into(), Crowded::OfATable("scores".into()));
    let streams: Vec<_> = (0..members)
        .map(|member| hall.follow(member.to_string(), hall.of_an_org()).0)
        .collect();
    other.next().await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let hub = hall.hub.clone();
    let flood = async {
        for number in 0..(FLOOD.as_micros() / every.as_micros()) as usize {
            hub.publish(note_of_the_org(number));
            tokio::time::sleep(every).await;
        }
        // The flood is over.
        tokio::time::sleep(Duration::from_secs(5)).await;
    };
    let waits = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let changed = Instant::now();
        hub.publish(ReadModelChange::new(["scores"]));
        other.next().await.unwrap().unwrap();
        changed.elapsed()
    };
    let ((), waited) = tokio::join!(flood, waits);
    drop(streams);
    assert_eq!(lock(&executed).len(), 2);
    waited
}

/// Thousands of one org wait for their ticks all the time. Reads that a whole
/// table wakes take turns with one another, and must not with those.
#[tokio::test(start_paused = true)]
async fn an_org_that_writes_all_the_time_does_not_shut_out_the_reads_of_other_tables() {
    let takes = Duration::from_millis(5);
    let mut slowest = Duration::ZERO;
    for (members, every) in [
        (1_000, 20),
        (4_000, 20),
        (5_000, 20),
        (6_000, 20),
        (8_000, 50),
    ] {
        let waited = answered_beside(members, Duration::from_millis(every), takes).await;
        println!("{members} members, a note every {every} ms: answered after {waited:?}");
        slowest = slowest.max(waited);
    }
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
}

/// A table that `reads` follow changes once: how long until the first and the
/// last of them are answered.
async fn all_answered(reads: usize, statements: usize, takes: Duration) -> (Duration, Duration) {
    let hall = Hall::new(takes);
    let mut streams: Vec<_> = (0..reads)
        .map(|read| {
            // Each of these tables changes at the same moment.
            let table = format!("table {}", read % statements);
            hall.follow(read.to_string(), Crowded::OfATable(table)).0
        })
        .collect();
    for stream in &mut streams {
        stream.next().await.unwrap().unwrap();
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let changed = Instant::now();
    let tables = (0..statements).map(|table| format!("table {table}"));
    hall.hub
        .publish(ReadModelChange::new(tables.collect::<Vec<_>>()));
    let answers = streams.iter_mut().map(|stream| async move {
        stream.next().await.unwrap().unwrap();
        changed.elapsed()
    });
    let answers = futures_util::future::join_all(answers).await;
    (
        *answers.iter().min().unwrap(),
        *answers.iter().max().unwrap(),
    )
}

#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_long_a_crowd_takes() {
    for (reads, statements) in [
        (1_000, 1),
        (4_000, 1),
        (10_000, 1),
        (10_000, 100),
        (40_000, 1),
        (40_000, 100),
    ] {
        let mut all = Vec::new();
        for _ in 0..5 {
            all.push(all_answered(reads, statements, Duration::from_millis(2)).await);
        }
        let mean = |pick: fn(&(Duration, Duration)) -> Duration| {
            all.iter().map(pick).sum::<Duration>().as_millis() / all.len() as u128
        };
        println!(
            "{reads} reads of {statements} statements: first after {} ms, last after {} ms",
            mean(|all| all.0),
            mean(|all| all.1)
        );
    }
}

/// "However many come, a read executes for them at most once every 100ms." A
/// tick is when the read queues, not when it executes. On a busy engine the one
/// execution is late and the next is not.
#[tokio::test(start_paused = true)]
async fn a_busy_engine_executes_a_read_at_most_once_in_100_ms() {
    let scene = Scene::new(seeded());
    let log = Log::default();
    let read = Real {
        read: scene
            .database
            .compile("public", "ann", "{ posts(offset: 1) { title } }"),
        database: Arc::clone(&scene.database),
        takes: Duration::from_millis(1),
        log: Arc::clone(&log),
        opened: scene.opened,
    };
    let _ann = scene.follow("ann", Work::Real(read));
    let hub = scene.database.engine.change_hub();
    for round in 0..40 {
        // Somebody opens reads for 90 ms of every 400.
        let _first_reads: Vec<_> = (0..72)
            .map(|number| {
                let name = format!("{round}, {number}");
                scene.follow(name.clone(), Work::Busy(name, Duration::from_millis(10)))
            })
            .collect();
        for _ in 0..40 {
            hub.publish(published([&post("b1", "ben", "draft")].into_iter()));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let times: Vec<_> = lock(&log).iter().map(|(at, _)| *at).collect();
    let apart = times.windows(2).skip(1).map(|pair| pair[1] - pair[0]);
    let apart: Vec<_> = apart.collect();
    println!(
        "{} executions in 16 s, {:?} ms apart at least",
        times.len(),
        apart.iter().min()
    );
    assert!(*apart.iter().min().unwrap() >= 99, "{apart:?}");
}

// ---- 4. Two subscriptions, and what a user's own load does ------------------

const ONE_POST: [&str; 2] = [
    r#"{ posts(where: { post_id: { _eq: "a1" } }) { comments { body } } }"#,
    r#"{ posts(where: { post_id: { _eq: "a2" } }) { comments { body } } }"#,
];

/// Ann follows two of her posts with one statement, so both have the same
/// ticks. She comments on both in one commit. Which frame comes first must not
/// say that somebody wrote a comment on one of them that she may not read.
#[tokio::test(start_paused = true)]
async fn the_order_of_two_frames_does_not_tell_which_post_got_a_hidden_comment() {
    let seeded = vec![post("a1", "ann", "first"), post("a2", "ann", "second")];
    let template = Scene::new(seeded.clone());
    let work = template.real("owner", "ann", ONE_POST[0], Duration::ZERO);
    let start = just_after_a_tick(&template, &work, 1_000);
    let mut orders = Vec::new();
    for hidden in [None, Some("a1"), Some("a2")] {
        let scene = template.again(seeded.clone());
        let came = Arc::<Mutex<Vec<&str>>>::default();
        for (name, selection) in ["a1", "a2"].into_iter().zip(ONE_POST) {
            let mut stream = scene
                .open(name, "owner", "ann", selection, Duration::ZERO)
                .await;
            let came = Arc::clone(&came);
            tokio::spawn(async move {
                while let Some(frame) = stream.next().await {
                    frame.unwrap();
                    lock(&came).push(name);
                }
            });
        }
        sleep_until(scene.opened + Duration::from_millis(start)).await;
        if let Some(hidden) = hidden {
            scene.commit(vec![comment("h", hidden, "draft")]);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        scene.commit(vec![
            comment("c1", "a1", "public"),
            comment("c2", "a2", "public"),
        ]);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let came = lock(&came).clone();
        println!("a hidden comment on {hidden:?}: {came:?}");
        orders.push(came);
    }
    assert_eq!(orders[1], orders[0]);
    assert_eq!(orders[2], orders[0]);
}

/// A read of Ann's takes `takes` ms, and she edits a comment of her own every
/// `every` ms. Each is answered at once, but for one that comes while the read executes for
/// a post of Ben's. How many of his commits does she notice?
async fn noticed(takes: u64, every: u64, seed: u64) -> (usize, usize) {
    let mut dice = dice(seed);
    let seeded = vec![
        post("a1", "ann", "first"),
        post("a2", "ann", "second"),
        comment("c1", "a2", "0"),
        post("b1", "ben", "0"),
    ];
    let selection = "{ posts(offset: 1) { title comments { body } } }";
    let scene = Scene::new(seeded);
    let takes = Duration::from_millis(takes);
    let mut ann = scene.open("ann", "blogger", "ann", selection, takes).await;
    let (mut caught, mut commits) = (0, 0);
    for round in 0..rounds(100) {
        // One second, with a commit of Ben's in it or not.
        let start = Instant::now();
        let bens = Duration::from_micros(300_000 + dice.below(200_000));
        commits += 1;
        let edits = async {
            for edit in 0..1_000 / every {
                sleep_until(start + Duration::from_millis(edit * every)).await;
                let body = format!("{round}, {edit}");
                scene.commit(vec![comment("c1", "a2", &body)]);
            }
            sleep_until(start + Duration::from_millis(1_200)).await;
        };
        let ben = async {
            sleep_until(start + bens).await;
            scene.commit(vec![post("b1", "ben", &format!("{round}"))]);
            futures_util::future::pending::<()>().await;
        };
        let mut times = Vec::new();
        let frames = async {
            loop {
                ann.next().await.unwrap().unwrap();
                times.push(start.elapsed().as_millis() as u64);
            }
        };
        tokio::select! {
            () = edits => {}
            () = ben => {}
            () = frames => {}
        }
        // Without Ben each frame comes `takes` after its edit.
        let late = times
            .iter()
            .any(|time| time % every > takes.as_millis() as u64 + 2);
        caught += usize::from(late || times.len() < (1_000 / every) as usize);
    }
    (caught, commits)
}

#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_many_denied_commits_delay_an_own_change() {
    let seed = seed();
    for (takes, every) in [(1, 30), (5, 35), (10, 40), (20, 50), (40, 70)] {
        let (caught, of) = noticed(takes, every, seed).await;
        println!("a read takes {takes} ms, an edit every {every} ms: {caught} of {of} noticed");
    }
}

/// A user's membership changes while `waiting` clients open their first reads,
/// each 10 ms long: how long until the post is there.
async fn membership_beside(waiting: usize) -> Duration {
    let scene = Scene::new(vec![post("b1", "ben", "first")]);
    let mut ann = scene
        .open(
            "ann",
            "member",
            "ann",
            "{ posts { title } }",
            Duration::ZERO,
        )
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let _streams: Vec<_> = (0..waiting)
        .map(|client| {
            let name = format!("client {client}");
            scene.follow(name.clone(), Work::Busy(name, Duration::from_millis(10)))
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let changed = Instant::now();
    scene.commit(vec![member("m1", "b1", "ann")]);
    ann.next().await.unwrap().unwrap();
    changed.elapsed()
}

#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_long_a_new_member_waits_behind_first_reads() {
    for waiting in [0, 100, 1_000, 5_000] {
        let mut waits = Vec::new();
        for _ in 0..5 {
            waits.push(membership_beside(waiting).await);
        }
        let mean = waits.iter().sum::<Duration>() / waits.len() as u32;
        println!(
            "{waiting} first reads: {mean:?} on average, {:?} at most",
            waits.iter().max()
        );
    }
}

/// Ann knows when ticks come (see finding 1). She comments on her post once a
/// period, just after the tick, and Ben commits in some of them. How many of
/// his commits does a late frame tell her, and how many does she imagine?
async fn told_by_one_change_a_period(takes: u64, seed: u64) -> [usize; 3] {
    let mut dice = dice(seed);
    let seeded = vec![
        post("a1", "ann", "first"),
        post("a2", "ann", "second"),
        comment("c1", "a2", "0"),
        post("b1", "ben", "0"),
    ];
    let selection = "{ posts(offset: 1) { title comments { body } } }";
    let scene = Scene::new(seeded);
    let usual = Duration::from_millis(takes);
    let mut ann = scene.open("ann", "blogger", "ann", selection, usual).await;
    let period = TICK_INTERVAL;
    let work = scene.real("blogger", "ann", selection, usual);
    let tick = scene.registry.queue.tick(&work, scene.opened);
    let (mut bens, mut caught, mut wrong) = (0, 0, 0);
    for round in 10..10 + rounds(200) as u32 {
        let probe = tick + period * round + Duration::from_millis(3);
        let ben = dice.below(2) == 1;
        if ben {
            bens += 1;
            // After Ann's last frame, and before the tick.
            let before = Duration::from_micros(51_000 + dice.below(40_000));
            sleep_until(probe - before).await;
            scene.commit(vec![post("b1", "ben", &format!("{round}"))]);
        }
        sleep_until(probe).await;
        scene.commit(vec![comment("c1", "a2", &format!("{round}"))]);
        ann.next().await.unwrap().unwrap();
        if probe.elapsed() > usual + Duration::from_millis(1) {
            match ben {
                true => caught += 1,
                false => wrong += 1,
            }
        }
    }
    [bens, caught, wrong]
}

/// Her comment is on a post that she sees, so it is answered at once. This fails if
/// it waits for the tick, where the execution for Ben's commit would hold it up.
#[tokio::test(start_paused = true)]
async fn a_change_made_when_the_tick_must_be_over_is_not_late_for_a_denied_commit() {
    let seed = seed();
    let mut most = 0;
    for takes in [1, 5, 10, 20, 50] {
        let [bens, caught, wrong] = told_by_one_change_a_period(takes, seed).await;
        println!("a read takes {takes} ms: {caught} of {bens} commits told, {wrong} imagined");
        most = most.max(caught * 100 / bens);
    }
    assert!(most < 20, "{most} of 100 are told");
}

// ---- 5. What it costs -------------------------------------------------------

/// A kind of change, as two commits that undo each other.
type Kind = (
    &'static str,
    &'static str,
    &'static str,
    [fn(usize) -> TableMutation; 2],
);

fn kinds() -> Vec<Kind> {
    fn edited(number: usize) -> TableMutation {
        post("a2", "ann", &format!("public {number}"))
    }
    fn bens(number: usize) -> TableMutation {
        post("b1", "ben", &format!("public {number}"))
    }
    fn commented(number: usize) -> TableMutation {
        comment("c1", "a2", &format!("public {number}"))
    }
    fn labelled(number: usize) -> TableMutation {
        tag("t1", "ann", &format!("{number}"))
    }
    vec![
        (
            "its own row, edited",
            "owner",
            "{ posts { title } }",
            [edited; 2],
        ),
        (
            "its own row enters, leaves",
            "owner",
            "{ posts { title } }",
            [
                |_| post("a9", "ann", "x"),
                |_| delete_row::<Post>(&[("post_id", "a9")]),
            ],
        ),
        (
            "like beside a claim: a shown row edited",
            "author",
            "{ posts { title } }",
            [edited; 2],
        ),
        (
            "like beside a claim: a row enters, and leaves",
            "author",
            "{ posts { title } }",
            [
                |_| post("a9", "ann", "public"),
                |_| post("a9", "ann", "draft"),
            ],
        ),
        (
            "like on comments: a shown one edited",
            "owner",
            "{ posts { comments { body } } }",
            [commented; 2],
        ),
        (
            "like on comments: one enters, and leaves",
            "owner",
            "{ posts { comments { body } } }",
            [
                |_| comment("c9", "a2", "public"),
                |_| delete_row::<Comment>(&[("comment_id", "c9")]),
            ],
        ),
        (
            "like alone: a row edited",
            "public",
            "{ posts { title } }",
            [bens; 2],
        ),
        (
            "offset: a row edited",
            "owner",
            "{ posts(offset: 1) { title } }",
            [edited; 2],
        ),
        (
            "offset: a row below it edited",
            "blogger",
            "{ posts(offset: 1) { comments { body } } }",
            [commented; 2],
        ),
        (
            "relationship without an index: a row edited",
            "reader",
            "{ posts { title } }",
            [bens; 2],
        ),
        (
            "relationship with an index: a shown row edited",
            "member",
            "{ posts { title } }",
            [bens; 2],
        ),
        (
            "membership added, removed",
            "member",
            "{ posts { title } }",
            [
                |_| member("m9", "b2", "ann"),
                |_| delete_row::<Member>(&[("member_id", "m9")]),
            ],
        ),
        (
            "join row added, removed",
            "owner",
            "{ posts { tags { label } } }",
            [
                |_| tagged("a2", "t1"),
                |_| delete_row::<PostTag>(&[("post_id", "a2"), ("tag_id", "t1")]),
            ],
        ),
        (
            "many to many: a shown target edited",
            "owner",
            "{ posts { tags { label } } }",
            [labelled; 2],
        ),
    ]
}

/// How long each change of a kind waits for its frame: first ones after a quiet
/// time of any length, then each as soon as the last one is answered.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn how_long_each_kind_of_change_waits() {
    let mut dice = dice(seed());
    let of = |waits: &[u128]| {
        let mean = waits.iter().sum::<u128>() as f64 / waits.len() as f64 / 1_000.0;
        let most = *waits.iter().max().unwrap() as f64 / 1_000.0;
        format!("{mean:6.1} {most:6.1}")
    };
    println!(
        "{:50} first: quiet, at once after; second the same",
        "ms: mean, most"
    );
    for (name, role, selection, commits) in kinds() {
        let scene = Scene::new(vec![
            post("a1", "ann", "public, first"),
            post("a2", "ann", "public, second"),
            post("b1", "ben", "public, third"),
            post("b2", "ben", "public, fourth"),
            comment("c1", "a2", "public"),
            reading("r1", "b1", "ann"),
            member("m1", "b1", "ann"),
            tag("t1", "ann", "x"),
            tagged("a1", "t1"),
        ]);
        let mut ann = scene
            .open("ann", role, "ann", selection, Duration::ZERO)
            .await;
        let mut waits = [[vec![], vec![]], [vec![], vec![]]];
        for (quiet, waits) in [true, false].into_iter().zip(&mut waits) {
            for number in 0..2 * rounds(200) {
                if quiet {
                    tokio::time::sleep(Duration::from_micros(300_000 + dice.below(300_000))).await;
                }
                let commit = commits[number % 2](number);
                scene.commit(vec![commit]);
                let made = Instant::now();
                let frame = tokio::time::timeout(Duration::from_secs(2), ann.next()).await;
                frame
                    .unwrap_or_else(|_| panic!("{name}: {number}"))
                    .unwrap()
                    .unwrap();
                waits[number % 2].push(made.elapsed().as_micros());
            }
        }
        let [[a, b], [c, d]] = &waits;
        println!("{name:50} {} | {} || {} | {}", of(a), of(c), of(b), of(d));
    }
}

/// An interval bounds how often a read executes. It should also bound how often
/// it wakes: 1,000 commits in a second, none of which its reader may see, must
/// not cost 1,000 wakes for each of those who wait for a tick.
#[tokio::test(start_paused = true)]
async fn a_read_that_waits_for_its_tick_does_not_wake_for_each_commit() {
    let hall = Hall::new(Duration::ZERO);
    let (mut stream, executed) = hall.follow("one".into(), hall.of_an_org());
    stream.next().await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    hall.looks.store(0, Ordering::Relaxed);
    for number in 0..1_000 {
        hall.hub.publish(note_of_the_org(number));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let (looks, executions) = (hall.looks.load(Ordering::Relaxed), lock(&executed).len());
    println!("1000 commits in a second: {looks} looks, {executions} executions");
    assert!(looks < 200, "{looks}");
}

/// What the engine itself does for `members` of an org whose notes change
/// `changes` times, `every` so long: seconds of this thread, beside the paused
/// clock.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement"]
async fn what_a_flood_costs_the_engine() {
    for (members, every) in [(2_000, 50_000), (2_000, 5_000), (2_000, 1_000)] {
        let hall = Hall::new(Duration::from_millis(1));
        let streams: Vec<_> = (0..members)
            .map(|member| hall.follow(member.to_string(), hall.of_an_org()))
            .collect();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let executions = || {
            streams
                .iter()
                .map(|(_, all)| lock(all).len())
                .sum::<usize>()
        };
        let before = executions();
        let started = cpu();
        let every = Duration::from_micros(every);
        let changes = (Duration::from_secs(1).as_micros() / every.as_micros()) as usize;
        for number in 0..changes {
            hall.hub.publish(note_of_the_org(number));
            tokio::time::sleep(every).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!(
            "{members} members, {changes} changes a second: {:.2} s of work, {} executions",
            cpu() - started,
            executions() - before,
        );
    }
}

/// Seconds of a processor that this process has used.
fn cpu() -> f64 {
    let pid = std::process::id().to_string();
    let ps = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid])
        .output()
        .unwrap();
    let time = String::from_utf8(ps.stdout).unwrap();
    let parts = time
        .trim()
        .split(':')
        .map(|part| part.parse::<f64>().unwrap());
    parts.fold(0.0, |all, part| all * 60.0 + part)
}

// ---- 6. On the real clock ---------------------------------------------------

/// A post, and others around it, that Ann reads in every role.
fn seeded() -> Vec<TableMutation> {
    vec![
        post("a1", "ann", "public, first"),
        post("a2", "ann", "public, second"),
        post("b1", "ben", "public, third"),
        post("b2", "ben", "public, fourth"),
        comment("c1", "a2", "public"),
        reading("r1", "b1", "ann"),
        member("m1", "b1", "ann"),
        tag("t1", "ann", "x"),
        tagged("a1", "t1"),
    ]
}

async fn write_to(store: &impl ReadModelWritePlanStore, mutations: Vec<TableMutation>) {
    let plan = TableWritePlan::new(mutations);
    store.commit_write_plan(plan).await.unwrap();
}

/// Whether `change` tells of the commit of `mutation`, and of nothing else. When the
/// follower of the feed starts over, it may tell of a commit again, of several as one, or
/// only that anything may have changed. Who needs the change of one commit then commits
/// again: that never waits for a change that does not come.
fn is_of(change: &ReadModelChange, mutation: &TableMutation) -> bool {
    let (key, written) = match mutation {
        TableMutation::UpsertRow(write) => (&write.key, Some(&write.values)),
        TableMutation::DeleteRow(delete) => (&delete.key, None),
        TableMutation::PatchRow(_) => unreachable!("no test here patches a row"),
    };
    let rows: Vec<_> = change.rows.values().flatten().collect();
    let [told] = rows[..] else { return false };
    let holds = match (&told.row, written) {
        // A value that is too long for the feed is left out.
        (Some(row), Some(written)) => row
            .iter()
            .all(|(name, value)| written.get(name).is_none_or(|it| it == value)),
        (row, written) => row.is_none() && written.is_none(),
    };
    told.key == *key && holds
}

/// The median and the 90th of 100.
fn middle(mut waits: Vec<f64>) -> String {
    waits.sort_by(f64::total_cmp);
    let at = |of: usize| waits[waits.len() * of / 100];
    format!("{:6.1} {:6.1}", at(50), at(90))
}

/// From the start of a commit until its frame.
async fn latencies(store: &impl ReadModelWritePlanStore, engine: &GraphqlEngine) {
    let mut dice = dice(seed());
    let only = std::env::var("REVIEW_KIND").unwrap_or_default();
    let kinds = kinds().into_iter().filter(|kind| kind.0.contains(&only));
    for (name, role, selection, commits) in kinds {
        let mut ann = Reader::open(engine, session(role, "ann", 0), selection).await;
        let mut waits = [vec![], vec![]];
        for number in 0..2 * rounds(30) {
            tokio::time::sleep(Duration::from_micros(210_000 + dice.below(200_000))).await;
            let made = Instant::now();
            write_to(store, vec![commits[number % 2](number)]).await;
            data(ann.stream.next().await.unwrap());
            waits[number % 2].push(made.elapsed().as_secs_f64() * 1_000.0);
        }
        let [first, second] = waits;
        println!("{name:50} {} || {}", middle(first), middle(second));
    }
}

async fn sqlite() -> (crate::SqliteRepository, GraphqlEngine) {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    let engine = quiet_engine(store.pool().clone(), store.read_model_changes());
    (store, engine)
}

/// A database with connections for as many reads as execute at once, and more.
/// `None`: the run has none.
#[cfg(feature = "postgres")]
async fn postgres(name: &str) -> Option<(impl Drop, crate::PostgresRepository, GraphqlEngine)> {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let schema = postgres_test_schema("DISTRIBUTED_TEST_POSTGRES_URL", "a review", name).await;
    let (schema, url) = schema?;
    let store = patient_store(&url, 20).await;
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    let engine = quiet_engine(store.pool().clone(), store.own_changes());
    Some((schema, store, engine))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn real_latencies_on_sqlite() {
    let (store, engine) = sqlite().await;
    write_to(&store, seeded()).await;
    latencies(&store, &engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn real_latencies_on_postgres() {
    let Some((_schema, store, engine)) = postgres("live_review_latencies").await else {
        return;
    };
    write_to(&store, seeded()).await;
    latencies(&store, &engine).await;
}

/// What the paused clock shows of two subscriptions, over a real engine and
/// with real threads: how often each frame is the first. It leans on the hidden
/// comment there. In 530 rounds it was a1's in 54 of 100 with one on a1, and in
/// 65 with one on a2; another measurement found 44 and 64. Both were on a busy
/// machine. So 50 rounds may well find them 20 apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn the_order_of_real_frames_does_not_tell_which_post_got_a_hidden_comment() {
    let (store, engine) = sqlite().await;
    write_to(&store, seeded()).await;
    let (send, mut came) = tokio::sync::mpsc::unbounded_channel();
    for (name, selection) in ["a1", "a2"].into_iter().zip(ONE_POST) {
        let ann = session("owner", "ann", 0);
        let mut ann = Reader::open(&engine, ann, selection).await;
        let send = send.clone();
        tokio::spawn(async move {
            while let Some(frame) = ann.stream.next().await {
                data(frame);
                if send.send(name).is_err() {
                    return;
                }
            }
        });
    }
    let mut firsts = [[0; 2]; 3];
    for round in 0..rounds(50) {
        for (case, hidden) in [None, Some("a1"), Some("a2")].into_iter().enumerate() {
            tokio::time::sleep(Duration::from_millis(210)).await;
            if let Some(hidden) = hidden {
                write_to(
                    &store,
                    vec![comment("h", hidden, &format!("draft {round}"))],
                )
                .await;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            // Neither is shown yet: whether she may read them is the database's to
            // say.
            let both = |body: &str| vec![comment("n1", "a1", body), comment("n2", "a2", body)];
            write_to(&store, both("public")).await;
            let first = came.recv().await.unwrap();
            came.recv().await.unwrap();
            write_to(&store, both("draft")).await;
            came.recv().await.unwrap();
            came.recv().await.unwrap();
            firsts[case][usize::from(first == "a2")] += 1;
        }
    }
    println!(
        "first frames of a1 and a2: none {:?}, on a1 {:?}, on a2 {:?}",
        firsts[0], firsts[1], firsts[2]
    );
    let share = |of: [usize; 2]| of[0] * 100 / (of[0] + of[1]);
    let (one, other) = (share(firsts[1]), share(firsts[2]));
    assert!(
        one.abs_diff(other) < 20,
        "a1 is first in {one} and in {other} of 100"
    );
}

/// A real engine with nothing else to do: Ann learns from the times of her own
/// frames when ticks may come, and then how long her comments take that she
/// makes when the tick must be over. This held: see the busy one below.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "takes two minutes of the real clock"]
async fn a_real_engine_does_not_tell_a_denied_commit_by_the_time_of_a_frame() {
    let mut dice = dice(seed());
    let (store, engine) = sqlite().await;
    write_to(&store, seeded()).await;
    // So that the read takes a while, as any client can have it.
    let many = std::env::var("REVIEW_COMMENTS").map_or(3_000, |many| many.parse().unwrap());
    let long = "x".repeat(900);
    for start in (0..many).step_by(500) {
        let all = (start..many.min(start + 500))
            .map(|number| comment(&format!("m{number}"), "a2", &format!("{long} {number}")));
        write_to(&store, all.collect()).await;
    }
    let selection = "{ posts(offset: 1) { title comments { body } } }";
    let blogger = session("blogger", "ann", 0);
    let mut ann = Reader::open(&engine, blogger, selection).await;
    let epoch = Instant::now();
    let now = || epoch.elapsed().as_micros() as u64;
    let period = TICK_INTERVAL.as_micros() as u64;

    // How long the read takes, by comments, which are answered at once.
    let mut usual = Vec::new();
    for number in 0..40 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        let made = now();
        write_to(&store, vec![comment("c1", "a2", &format!("{number}"))]).await;
        data(ann.stream.next().await.unwrap());
        usual.push(now() - made);
    }
    usual.sort_unstable();
    let usual = usual[usual.len() / 2];
    let (start, inside) = when_ticks_come(&store, &mut ann, epoch, usual, &mut dice).await;
    println!(
        "a read takes {} ms; ticks come {} to {} ms into a period ({} of 150)",
        usual / 1_000,
        start / 1_000,
        start / 1_000 + 10,
        inside
    );

    let mut waits = [vec![], vec![]];
    for round in 0..rounds(300) as u64 {
        let probe = (now() / period + 2) * period + start + 12_000;
        let ben = dice.below(2) == 1;
        sleep_until(epoch + Duration::from_micros(probe - 52_000 - dice.below(40_000))).await;
        // Either is a commit, and only the other table's has nothing to do with
        // Ann's read: what a commit costs the machine tells nothing.
        let bens = match ben {
            true => post("b1", "ben", &format!("{round}")),
            false => reading("r9", "b9", "cat"),
        };
        write_to(&store, vec![bens]).await;
        sleep_until(epoch + Duration::from_micros(probe)).await;
        let made = now();
        write_to(&store, vec![comment("c1", "a2", &format!("{round}"))]).await;
        data(ann.stream.next().await.unwrap());
        waits[usize::from(ben)].push((now() - made) as f64 / 1_000.0);
    }
    println!(
        "ms until her frame: none {}, one {}",
        middle(waits[0].clone()),
        middle(waits[1].clone())
    );
    // The best line between the two, drawn on the first half and used on the
    // other.
    let (learn, judge): (Vec<_>, Vec<_>) = waits
        .iter()
        .map(|waits| waits.split_at(waits.len() / 2))
        .unzip();
    let right = |of: &[&[f64]], line: f64| {
        let none = of[0].iter().filter(|wait| **wait <= line).count();
        let one = of[1].iter().filter(|wait| **wait > line).count();
        none as f64 / of[0].len() as f64 / 2.0 + one as f64 / of[1].len() as f64 / 2.0
    };
    let lines = learn.iter().flat_map(|waits| waits.iter().copied());
    let line = lines
        .max_by(|a, b| right(&learn, *a).total_cmp(&right(&learn, *b)))
        .unwrap();
    let share = right(&judge, line) * 100.0;
    println!("{share:.0} of 100 guesses are right with a line at {line:.1} ms");
    assert!(share < 60.0);
}

/// When in a period ticks come, in microseconds after `epoch`, as Ann learns it
/// from her own edits, if these wait for them: the 10 ms that have the most of 150
/// frames, and how many they have. Her read takes `usual`.
async fn when_ticks_come(
    store: &impl ReadModelWritePlanStore,
    ann: &mut Reader,
    epoch: Instant,
    usual: u64,
    dice: &mut Dice,
) -> (u64, usize) {
    let period = TICK_INTERVAL.as_micros() as u64;
    let mut phases = Vec::new();
    for number in 0..150 {
        tokio::time::sleep(Duration::from_micros(100_000 + dice.below(150_000))).await;
        write_to(store, vec![post("a2", "ann", &format!("{number}"))]).await;
        data(ann.stream.next().await.unwrap());
        phases.push((micros(epoch) - usual) % period);
    }
    let within = |start: u64| {
        let inside = |phase: &&u64| (**phase + period - start) % period < 10_000;
        phases.iter().filter(inside).count()
    };
    let starts = (0..period).step_by(1_000);
    let start = starts.max_by_key(|start| within(*start)).unwrap();
    (start, within(start))
}

/// Ann opens `reads` subscriptions of her own at once: how long until each has
/// its first frame, after which she leaves them. They have sixteen statements,
/// so that they do not all execute together.
async fn open_many(engine: &Arc<GraphqlEngine>, reads: usize) -> Duration {
    let opened = Instant::now();
    let all = (1..=reads).map(|number| {
        let engine = Arc::clone(engine);
        let same = r#"{ title: { _neq: "" } }, "#.repeat(number % 16 + 1);
        let selection = format!(
            "{{ posts(offset: 1, limit: {number}, where: {{ _and: [{same}] }}) {{ comments {{ body }} }} }}"
        );
        let selection: &'static str = Box::leak(selection.into_boxed_str());
        tokio::spawn(async move {
            Reader::open(&engine, session("blogger", "ann", 0), selection).await;
        })
    });
    for read in all.collect::<Vec<_>>() {
        read.await.unwrap();
    }
    opened.elapsed()
}

/// Finding 1 with real reads, a real database and real threads. Ann opens as
/// many subscriptions as take the engine some 100 ms, just before a tick may
/// come, and edits her own post when it must be over. If her read had to execute
/// for a commit of Ben's, it is still to come and shows her edit. Else that
/// waits for the next tick. How many of her guesses are right, of how many.
async fn guesses(store: &impl ReadModelWritePlanStore, engine: GraphqlEngine) -> (usize, usize) {
    let mut dice = dice(seed());
    let engine = Arc::new(engine);
    write_to(store, seeded()).await;
    let many = std::env::var("REVIEW_COMMENTS").map_or(300, |many| many.parse().unwrap());
    let comments = (0..many).map(|number| comment(&format!("m{number}"), "a2", "public"));
    write_to(store, comments.collect()).await;
    let blogger = session("blogger", "ann", 0);
    let title = "{ posts(offset: 1) { title } }";
    let mut ann = Reader::open(&engine, blogger, title).await;
    let epoch = Instant::now();
    let period = TICK_INTERVAL.as_micros() as u64;
    let (start, inside) = when_ticks_come(store, &mut ann, epoch, 1_500, &mut dice).await;

    let mut reads = 8;
    let takes = loop {
        let mut times = Vec::new();
        for _ in 0..7 {
            times.push(open_many(&engine, reads).await);
        }
        times.sort_unstable();
        if times[3] >= Duration::from_millis(95) || reads >= 500 {
            break times[3];
        }
        reads += reads / 4;
    };
    println!(
        "ticks come {} ms into a period ({inside} of 150); {reads} first reads take {takes:?}",
        start / 1_000
    );

    let mut told = [[0; 2]; 2];
    let mut waits = [vec![], vec![]];
    for round in 0..rounds(150) {
        let slot = (micros(epoch) / period + 3) * period + start;
        let ben = dice.below(2) == 1;
        let when = slot - 90_000 + dice.below(80_000);
        sleep_until(epoch + Duration::from_micros(when)).await;
        // Either is a commit, and the other table's has nothing to do with her.
        let bens = match ben {
            true => post("b1", "ben", &format!("{round}")),
            false => reading("r9", "b9", "cat"),
        };
        write_to(store, vec![bens]).await;
        sleep_until(epoch + Duration::from_micros(slot - 5_000)).await;
        let busy = tokio::spawn({
            let engine = Arc::clone(&engine);
            async move { open_many(&engine, reads).await }
        });
        sleep_until(epoch + Duration::from_micros(slot + 15_000)).await;
        let made = Instant::now();
        write_to(store, vec![post("a2", "ann", &format!("edit {round}"))]).await;
        data(ann.stream.next().await.unwrap());
        let wait = made.elapsed();
        waits[usize::from(ben)].push(wait.as_secs_f64() * 1_000.0);
        // The next tick is 87 ms after the edit at the earliest.
        let guess = wait < Duration::from_millis(80);
        told[usize::from(ben)][usize::from(guess)] += 1;
        busy.await.unwrap();
    }
    let [none, one] = waits;
    println!(
        "ms until her frame: none {}, one {}",
        middle(none),
        middle(one)
    );
    let [[silent, wrong], [missed, caught]] = told;
    println!("none: {silent} right, {wrong} wrong; one: {caught} right, {missed} wrong");
    (silent + caught, silent + wrong + missed + caught)
}

/// It held, on SQLite as on PostgreSQL.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "takes two minutes of the real clock"]
async fn a_busy_engine_on_sqlite_does_not_tell_a_denied_commit() {
    let (store, engine) = sqlite().await;
    let (right, of) = guesses(&store, engine).await;
    assert!(right * 100 < of * 65, "{right} of {of} guesses are right");
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "takes three minutes of the real clock"]
async fn a_busy_engine_on_postgres_does_not_tell_a_denied_commit() {
    let Some((_schema, store, engine)) = postgres("live_review_guesses").await else {
        return;
    };
    let (right, of) = guesses(&store, engine).await;
    assert!(right * 100 < of * 65, "{right} of {of} guesses are right");
}

/// Finding 2 with a real database and real threads. Ann loses her membership of
/// a post at any time, and 10 ms later Ben writes to that post, or somebody to a
/// table that her read has nothing to do with. She guesses that it was Ben when
/// the post is gone within 30 ms. How many guesses are right, of how many.
async fn guesses_after_a_removal(
    store: &impl ReadModelWritePlanStore,
    engine: &GraphqlEngine,
) -> (usize, usize) {
    let mut dice = dice(seed());
    write_to(store, seeded()).await;
    let session = session("member", "ann", 0);
    let mut ann = Reader::open(engine, session, "{ posts { title } }").await;
    let frame = async |ann: &mut Reader| {
        let frame = tokio::time::timeout(PATIENCE, ann.stream.next()).await;
        data(frame.expect("the change reaches her").unwrap());
    };
    let mut told = [[0; 2]; 2];
    let mut waits = [vec![], vec![]];
    for round in 0..rounds(150) {
        tokio::time::sleep(Duration::from_micros(210_000 + dice.below(150_000))).await;
        let removed = Instant::now();
        write_to(store, vec![delete_row::<Member>(&[("member_id", "m1")])]).await;
        sleep_until(removed + Duration::from_millis(10)).await;
        let ben = dice.below(2) == 1;
        let write = match ben {
            true => post("b1", "ben", &format!("secret {round}")),
            false => comment("c9", "b9", &format!("{round}")),
        };
        write_to(store, vec![write]).await;
        frame(&mut ann).await;
        let wait = removed.elapsed();
        waits[usize::from(ben)].push(wait.as_secs_f64() * 1_000.0);
        told[usize::from(ben)][usize::from(wait < Duration::from_millis(30))] += 1;
        // She is a member again, for the next round.
        write_to(store, vec![member("m1", "b1", "ann")]).await;
        frame(&mut ann).await;
    }
    let [none, one] = waits;
    println!(
        "ms until the post is gone: not Ben {}, Ben {}",
        middle(none),
        middle(one)
    );
    let [[silent, wrong], [missed, caught]] = told;
    println!("not Ben: {silent} right, {wrong} wrong; Ben: {caught} right, {missed} wrong");
    (silent + caught, silent + wrong + missed + caught)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_member_on_sqlite_cannot_tell_a_later_write_to_the_post() {
    let (store, engine) = sqlite().await;
    let (right, of) = guesses_after_a_removal(&store, &engine).await;
    assert!(right * 100 < of * 65, "{right} of {of} guesses are right");
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_member_on_postgres_cannot_tell_a_later_write_to_the_post() {
    let Some((_schema, store, engine)) = postgres("live_review_removal").await else {
        return;
    };
    let (right, of) = guesses_after_a_removal(&store, &engine).await;
    assert!(right * 100 < of * 65, "{right} of {of} guesses are right");
}
