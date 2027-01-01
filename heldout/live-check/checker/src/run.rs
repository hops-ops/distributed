//! One seed: the same application, data, users, queries and commits on the old
//! version and on the new one, judged after each commit.

use crate::client::{Arrival, Connection, Failure, Held};
use crate::generate::{Generator, Size, User, MARK, ODD_NUMBERS};
use crate::query::{document, Document};
use crate::system::{database, drop_database, fresh, whole, Issuer, Process, ISSUER, WORKER_FRAME};
use crate::world::{same_json, Dialect, Page, Sight, Stop, Viewer, World};
use rand::{rngs::StdRng, Rng, SeedableRng};
use serde_json::{json, Value};
use spec::{App, Commit, Grant};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Clone, Debug)]
pub struct Options {
    pub seed: u64,
    pub size: Size,
    pub dialect: Dialect,
    pub commits: usize,
    pub old: Option<String>,
    pub new: String,
    pub container: String,
    pub folder: PathBuf,
    /// How long nothing may arrive before a commit counts as settled.
    pub quiet: Duration,
    /// How long a subscriber may take to hold what it should.
    pub patience: Duration,
    /// Stop at the first finding.
    pub strict: bool,
    /// Let the old version have a second process as well. Nothing tells its
    /// live reads of what that commits.
    pub old_writer: bool,
    /// A projector writes the tables, so rows have revisions.
    pub projected: bool,
    /// The first role may see every row of every table. With a projector its
    /// live reads are `resumable`.
    pub open: bool,
    /// The folder of the Worker gateway, if one is to be there as well.
    pub worker: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Old,
    Direct,
    Gateway,
    /// The Worker gateway, in workerd. It holds few reads, so one user of each
    /// role is there.
    Worker,
}

struct Subscriber {
    user: usize,
    query: usize,
    place: Place,
    differences: bool,
    held: Held,
    /// Which state of the current window it has reached.
    state: usize,
    ended: Option<String>,
    /// It did not get there in time once, and is not waited for again.
    late: bool,
    /// Its connection was closed.
    gone: bool,
    /// At some moment its answer was too large for a frame of the Worker.
    outgrown: bool,
}

type Answer = Result<Value, Stop>;

/// What a user should be answered.
struct Expected {
    new: Answer,
    /// The same with the spelling of the old version.
    old: Answer,
    /// The rows that it is made of.
    shown: BTreeSet<(usize, String)>,
    /// Whether it comes with an error, in the new version and in any query.
    erred: bool,
}

impl Expected {
    fn of(&self, place: Place) -> &Answer {
        match place {
            Place::Old => &self.old,
            _ => &self.new,
        }
    }
}

/// One moment of the data, with what follows for everybody.
struct State {
    /// By user and query.
    answers: BTreeMap<(usize, usize), Expected>,
    /// By user.
    sights: Vec<Result<Sight, Stop>>,
    marks: Vec<BTreeSet<String>>,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Counts {
    pub commits: u64,
    pub other_process: u64,
    pub bursts: u64,
    pub rejoined: u64,
    pub subscribers: BTreeMap<String, u64>,
    pub frames: BTreeMap<String, u64>,
    pub differences: u64,
    /// Rows of a list that a difference changed in place.
    pub patched: u64,
    /// Complete frames by their live mode.
    pub modes: BTreeMap<String, u64>,
    /// Settled states compared, per subscriber and commit.
    pub compared: u64,
    /// Those of the old version whose answer has a value that it spells
    /// otherwise (`World::output`).
    pub respelled: u64,
    /// Frames with data and an error.
    pub erred: u64,
    pub unknown: u64,
    pub refused: u64,
    /// States that no place answered, all for the same reason: a claim that
    /// another policy of the role compares, or the row budget.
    pub refused_alike: u64,
    /// Whole answers (status, headers and body) asked for before and after a
    /// commit to rows that the user may not see.
    pub still: u64,
    /// Settled states that the old version could not answer (`Stop::OldFails`).
    pub old_fails: u64,
    /// Those of reads that the Worker gateway ended for the size of an answer.
    pub outgrown: u64,
    pub fresh: u64,
    /// Queries that both versions refuse for the rows they could answer.
    pub over_budget: u64,
    /// Pairs of a commit and a user who may see nothing of it.
    pub denied_only: u64,
    /// Subscribers of those pairs, each of which was sent nothing.
    pub denied_only_subscribers: u64,
    /// Frames after a write that changed only hidden columns of a visible row.
    pub hidden_column_frames: BTreeMap<String, u64>,
    pub hidden_column_pairs: u64,
    /// Frames with the answer that was already held.
    pub repeats: BTreeMap<String, u64>,
    /// Those of them for which no row of the answer was written either.
    pub needless: BTreeMap<String, u64>,
    pub marks_checked: u64,
    /// Answers whose envelope names a user, which is the one who asked.
    pub named: u64,
    pub shared: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Finding {
    pub kind: String,
    pub place: String,
    pub commit: usize,
    pub detail: Value,
}

pub struct Report {
    pub counts: Counts,
    pub findings: Vec<Finding>,
}

struct Run {
    options: Options,
    /// Whether the application has the causal protocol.
    protocol: bool,
    /// By user: whether they lack a claim of their role.
    short: Vec<bool>,
    users: Vec<User>,
    tokens: Vec<String>,
    /// Each query with the role that asks it.
    queries: Vec<(String, Page, Document)>,
    subscribers: Vec<Subscriber>,
    window: Vec<State>,
    /// The rows each commit of the window wrote.
    touched: Vec<BTreeSet<(usize, String)>>,
    began: Instant,
    step: usize,
    counts: Counts,
    findings: Vec<Finding>,
}

pub async fn run(options: Options) -> Result<Report, Failure> {
    // What an interrupted run of the same seed left.
    let _ = std::fs::remove_dir_all(&options.folder);
    std::fs::create_dir_all(&options.folder)?;
    let name = format!("s{}", options.seed);
    let report = drive(&options, &name).await;
    drop_database(options.dialect, &options.container, &format!("{name}_old")).await;
    drop_database(options.dialect, &options.container, &format!("{name}_new")).await;
    report
}

async fn drive(options: &Options, name: &str) -> Result<Report, Failure> {
    let folder = &options.folder;
    let mut make = Generator::new(StdRng::seed_from_u64(options.seed), options.size);
    make.text_keys = options.projected && options.seed % 4 != 0;
    let issuer = Issuer::new()?;
    let protocol = StdRng::seed_from_u64(!options.seed).gen_bool(0.85);
    // Revisions are shown by the protocol, so rows that have them need it.
    let protocol = protocol || options.projected;
    let mut app = make.app("livecheck", ISSUER, issuer.jwks.clone(), protocol);
    app.projected = options.projected;
    if options.open {
        open(&mut app);
    }
    let app = Arc::new(app);
    let users = make.users(&app);
    let app_file = folder.join("app.json");
    std::fs::write(&app_file, serde_json::to_vec_pretty(&*app)?)?;
    let app_file = app_file.display().to_string();
    let mut world = World::new(app.clone(), options.dialect);
    let first = make.first(&mut world);

    // The processes.
    let new_database = database(
        options.dialect,
        &options.container,
        folder,
        &format!("{name}_new"),
    )
    .await?;
    let local = "127.0.0.1:0";
    let mut origin = Process::start(
        &options.new,
        &["origin", &app_file, &new_database, local, "versions"],
        &folder.join("new.log"),
    )
    .await?;
    let mut writer = Process::start(
        &options.new,
        &["writer", &app_file, &new_database],
        &folder.join("writer.log"),
    )
    .await?;
    let mut gateway = Process::start(
        &options.new,
        &["gateway", &app_file, &origin.address.clone(), local],
        &folder.join("gateway.log"),
    )
    .await?;
    let mut old_url = None;
    let mut old = match &options.old {
        None => None,
        Some(binary) => {
            let url = database(
                options.dialect,
                &options.container,
                folder,
                &format!("{name}_old"),
            )
            .await?;
            let args = ["origin", &app_file, &url, local];
            old_url = Some(url.clone());
            Some(Process::start(binary, &args, &folder.join("old.log")).await?)
        }
    };
    let mut old_writer = None;
    if let (true, Some(binary), Some(url)) = (options.old_writer, &options.old, old_url) {
        let args = ["writer", app_file.as_str(), url.as_str()];
        let log = folder.join("old-writer.log");
        old_writer = Some(Process::start(binary, &args, &log).await?);
    }
    if !first.writes.is_empty() {
        origin.commit(&first).await?;
        if let Some(old) = &mut old {
            old.commit(&first).await?;
        }
    }
    let mut history = vec![first];

    // The queries of each role, which all of its users ask. One that could
    // answer more rows than an engine allows is refused, by both versions, and
    // another is made in its place.
    let tokens = users.iter().map(|user| issuer.token(user));
    let tokens: Vec<String> = tokens.collect::<Result<_, _>>()?;
    let http = reqwest::Client::new();
    let mut counts = Counts::default();
    let mut findings = Vec::new();
    let mut queries = Vec::new();
    for role in &app.roles {
        // Somebody who has the claims, since without them nobody is told.
        let of_role = |user: &&User| user.role == *role;
        let whole = |user: &User| !Viewer::new(&world, role, &user.claims).lacks_a_claim();
        let asker = users.iter().position(|user| of_role(&user) && whole(user));
        let asker = asker.or_else(|| users.iter().position(|user| of_role(&user)));
        let token = &tokens[asker.expect("each role has users")];
        let mut wanted = make.queries(&world, role);
        while let Some(page) = wanted.pop() {
            let text = document(&app, &page);
            let mut over = Vec::new();
            for process in [Some(&origin), old.as_ref()].into_iter().flatten() {
                let (query, variables) = (&text.query, &text.variables);
                let answer = fresh(&http, &process.address, token, query, variables).await?;
                over.push(answer["errors"].to_string().contains("row budget exceeded"));
            }
            if over.iter().any(|one| *one != over_first(&over)) {
                findings.push(json!({ "query": text.query, "over the budget": over }));
            }
            if over_first(&over) {
                counts.over_budget += 1;
                if counts.over_budget > 200 {
                    return Err(format!("no query fits the budget: {}", text.query).into());
                }
                wanted.extend(make.queries(&world, role).pop());
                continue;
            }
            queries.push((role.clone(), page, text));
        }
    }
    let mut run = Run {
        options: options.clone(),
        protocol,
        short: Vec::new(),
        tokens,
        users,
        queries,
        subscribers: Vec::new(),
        window: Vec::new(),
        touched: Vec::new(),
        began: Instant::now(),
        step: 0,
        counts,
        findings: Vec::new(),
    };
    for finding in findings {
        run.find("only one version refuses", "", finding);
    }
    let state = run.state(&world);
    run.window = vec![state];
    run.short = run
        .users
        .iter()
        .map(|user| {
            let odd = |claim: &String| ODD_NUMBERS.contains(&claim.as_str());
            protocol && user.claims.values().any(odd)
                || Viewer::new(&world, &user.role, &user.claims).lacks_a_claim()
        })
        .collect();

    // The clients: each user has a connection to each place.
    let (sender, mut arrivals) = mpsc::unbounded_channel();
    let mut connections = Vec::new();
    let mut places = vec![
        (Place::Direct, origin.address.clone()),
        (Place::Gateway, gateway.address.clone()),
    ];
    if let Some(old) = &old {
        places.push((Place::Old, old.address.clone()));
    }
    let worker = match &options.worker {
        None => None,
        Some(tree) => {
            let log = folder.join("worker.log");
            Some(Process::worker(tree, &origin.address, &log).await?)
        }
    };
    if let Some(worker) = &worker {
        places.push((Place::Worker, worker.address.clone()));
    }
    let at_the_worker: BTreeSet<usize> = app
        .roles
        .iter()
        .filter_map(|role| {
            let users = (0..run.users.len()).filter(|user| run.users[*user].role == *role);
            let users: Vec<usize> = users.collect();
            users
                .get(options.seed as usize % users.len().max(1))
                .copied()
        })
        .collect();
    for user in 0..run.users.len() {
        for (place, address) in &places {
            if *place == Place::Worker && !at_the_worker.contains(&user) {
                continue;
            }
            let connection = run.join(user, *place, address, &sender).await?;
            connections.push((user, *place, address.clone(), connection));
        }
    }
    run.settle(&mut arrivals).await;
    run.ask_all(&http, &places).await;

    while run.step < options.commits && !(options.strict && !run.findings.is_empty()) {
        // One commit, or some without waiting in between.
        let burst = if make.rng.gen_bool(0.12) {
            make.rng.gen_range(2..7)
        } else {
            1
        };
        run.counts.bursts += u64::from(burst > 1);
        run.window.drain(..run.window.len() - 1);
        run.touched.clear();
        for subscriber in &mut run.subscribers {
            subscriber.state = 0;
        }
        // What somebody is answered now, to be asked again should the commit
        // touch nothing of theirs.
        let keys: Vec<(usize, usize)> = run.window[0].answers.keys().copied().collect();
        let (user, query) = keys[make.rng.gen_range(0..keys.len())];
        let before = run.whole(&http, &places, user, query).await?;
        run.began = Instant::now();
        // Somebody leaves, or loses the connection, and is back at once with
        // new subscriptions, while the next commits come.
        if make.rng.gen_bool(0.2) {
            let at = make.rng.gen_range(0..connections.len());
            let (user, place, address, connection) = connections.swap_remove(at);
            drop(connection);
            run.counts.rejoined += 1;
            for subscriber in &mut run.subscribers {
                subscriber.gone |= subscriber.user == user && subscriber.place == place;
            }
            let connection = run.join(user, place, &address, &sender).await?;
            connections.push((user, place, address, connection));
        }
        for _ in 0..burst {
            let commit = make.commit(&world);
            if commit.writes.is_empty() {
                continue;
            }
            run.touched.push(world.apply(&commit));
            let state = run.state(&world);
            run.window.push(state);
            run.step += 1;
            run.counts.commits += 1;
            let other = make.rng.gen_bool(0.25);
            run.counts.other_process += u64::from(other);
            let process = if other { &mut writer } else { &mut origin };
            let new = process.commit(&commit);
            let old = match &mut old_writer {
                Some(writer) if other => Some(writer),
                _ => old.as_mut(),
            };
            let refused = match old {
                Some(old) => tokio::try_join!(new, old.commit(&commit)).err(),
                None => new.await.err(),
            };
            history.push(commit);
            if let Some(error) = refused {
                run.find("commit", "", json!(error.to_string()));
                return Ok(run.finish(&history, &app_file));
            }
        }
        run.settle(&mut arrivals).await;
        if !run.touched.is_empty() && run.denied(user) == Some(true) {
            let after = run.whole(&http, &places, user, query).await?;
            run.counts.still += 1;
            for ((place, before), (_, after)) in before.iter().zip(&after) {
                if before != after {
                    let detail = json!({ "user": run.users[user].name, "before": before,
                        "text": run.queries[query].2.query, "after": after });
                    run.find(
                        "another answer after a denied commit",
                        &label(*place, false),
                        detail,
                    );
                }
            }
        }
        if run.step % 5 == 0 {
            run.ask_all(&http, &places).await;
        }
    }
    // What is still to come would be late by now.
    let quiet = std::mem::replace(&mut run.options.quiet, Duration::from_millis(1500));
    run.settle(&mut arrivals).await;
    run.options.quiet = quiet;
    run.ask_all(&http, &places).await;
    if let Ok(spec::Reply::Ready(counts)) = gateway.ask(String::new()).await {
        run.counts.shared = counts;
    }
    if let Some(worker) = worker {
        drop(connections);
        worker.stop().await;
    }
    Ok(run.finish(&history, &app_file))
}

/// The two refusals that my evaluation does not foretell exactly. Each is
/// accepted where it can be right and all places refuse alike.
fn refusal(errors: Option<&str>) -> Option<&'static str> {
    ["required session input", "row budget exceeded"]
        .into_iter()
        .find(|refusal| errors.is_some_and(|errors| errors.contains(refusal)))
}

fn over_first(over: &[bool]) -> bool {
    over.first().copied().unwrap_or(false)
}

/// Let the first role read every row of every table.
fn open(app: &mut App) {
    let role = app.roles[0].clone();
    for table in 0..app.tables.len() {
        app.tables[table].exposed = true;
        let mut grants = app.grants.iter_mut();
        match grants.find(|grant| grant.role == role && grant.table == table) {
            Some(grant) => grant.rows = None,
            None => app.grants.push(Grant {
                role: role.clone(),
                table,
                columns: None,
                rows: None,
                limit: None,
                aggregations: true,
            }),
        }
    }
}

pub fn label(place: Place, differences: bool) -> String {
    let differences = if differences { "+differences" } else { "" };
    format!("{place:?}{differences}").to_lowercase()
}

impl Run {
    /// Connect `user` to `place` and ask all the queries of their role there.
    async fn join(
        &mut self,
        user: usize,
        place: Place,
        address: &str,
        sender: &mpsc::UnboundedSender<Arrival>,
    ) -> Result<Connection, Failure> {
        let connection = Connection::open(address, &self.tokens[user], sender.clone()).await?;
        for (query, (role, _, text)) in self.queries.iter().enumerate() {
            if *role != self.users[user].role {
                continue;
            }
            let kinds: &[bool] = match place {
                Place::Old => &[false],
                _ => &[false, true],
            };
            for differences in kinds {
                let id = self.subscribers.len();
                connection.subscribe(id, &text.subscription, &text.variables, *differences);
                self.subscribers.push(Subscriber {
                    user,
                    query,
                    place,
                    differences: *differences,
                    held: Held::default(),
                    state: 0,
                    ended: None,
                    late: false,
                    gone: false,
                    outgrown: false,
                });
                let label = label(place, *differences);
                *self.counts.subscribers.entry(label).or_default() += 1;
            }
        }
        Ok(connection)
    }

    fn state(&self, world: &World) -> State {
        let mut answers = BTreeMap::new();
        let mut sights = Vec::new();
        let mut marks = Vec::new();
        for (place, user) in self.users.iter().enumerate() {
            for (query, (role, page, _)) in self.queries.iter().enumerate() {
                if *role == user.role {
                    let mut viewer = Viewer::new(world, role, &user.claims);
                    let new = viewer.answer(page);
                    viewer.old = true;
                    let old = viewer.answer(page);
                    let shown = viewer.shown.into_inner();
                    let erred = viewer.erred.get();
                    let expected = Expected {
                        new,
                        old,
                        shown,
                        erred,
                    };
                    answers.insert((place, query), expected);
                }
            }
            let sight = Viewer::new(world, &user.role, &user.claims).sight();
            let mut seen = BTreeSet::new();
            if let Ok(sight) = &sight {
                for row in sight.rows.values() {
                    let text = serde_json::to_string(row).expect("JSON");
                    seen.extend(marks_of(&text).map(str::to_owned));
                }
            }
            sights.push(sight);
            marks.push(seen);
        }
        State {
            answers,
            sights,
            marks,
        }
    }

    fn find(&mut self, kind: &str, place: &str, detail: Value) {
        let finding = Finding {
            kind: kind.to_owned(),
            place: place.to_owned(),
            commit: self.step,
            detail,
        };
        if self.findings.len() < 50 {
            let who = &finding.detail["who"];
            let short = |value: &Value| value.to_string().chars().take(300).collect::<String>();
            println!(
                "FINDING seed={} commit={} {place} {kind}: {} {} {} ms={}",
                self.options.seed,
                self.step,
                short(&who["user"]),
                short(&who["text"]),
                short(&finding.detail["marks"]),
                finding.detail["ms"],
            );
            self.findings.push(finding);
        }
    }

    /// Who a subscriber is and what it asks, for a finding.
    fn name(&self, subscriber: &Subscriber) -> Value {
        let user = &self.users[subscriber.user];
        json!({ "user": user.name, "claims": user.claims, "query": subscriber.query,
            "text": self.queries[subscriber.query].2.subscription,
            "variables": self.queries[subscriber.query].2.variables })
    }

    /// Whether `user` may see nothing at all of what the window wrote:
    /// `Some(true)`, or only that a row of theirs was written: `Some(false)`.
    fn denied(&self, user: usize) -> Option<bool> {
        let mut nothing = true;
        for (place, touched) in self.touched.iter().enumerate() {
            let (Ok(before), Ok(after)) = (
                &self.window[place].sights[user],
                &self.window[place + 1].sights[user],
            ) else {
                return None;
            };
            if before != after {
                return None;
            }
            nothing &= touched
                .iter()
                .all(|row| !before.rows.contains_key(row) && !before.edges.contains(row));
        }
        Some(nothing)
    }

    /// Wait until everybody holds what they should and nothing more arrives.
    async fn settle(&mut self, arrivals: &mut mpsc::UnboundedReceiver<Arrival>) {
        let last = self.window.len() - 1;
        let deadline = Instant::now() + self.options.patience;
        // A new subscriber's first frame does not come from a commit.
        let frames: Vec<u64> = self
            .subscribers
            .iter()
            .map(|subscriber| subscriber.held.frames.max(1))
            .collect();
        let mut quiet = Instant::now() + self.options.quiet;
        loop {
            let waiting = (0..self.subscribers.len()).any(|s| {
                let subscriber = &self.subscribers[s];
                !subscriber.gone && !subscriber.late && !self.arrived(s, last)
            });
            let now = Instant::now();
            if (!waiting && now >= quiet) || now >= deadline {
                break;
            }
            let until = if waiting { deadline } else { quiet };
            match tokio::time::timeout(until - now, arrivals.recv()).await {
                Ok(Some(arrival)) => {
                    quiet = Instant::now() + self.options.quiet;
                    self.take(arrival);
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        for place in 0..self.subscribers.len() {
            if self.subscribers[place].gone {
                continue;
            }
            if self.subscribers[place].place == Place::Worker {
                let of = (self.subscribers[place].user, self.subscribers[place].query);
                let large = |state: &State| {
                    let answer = state.answers[&of].new.as_ref();
                    answer.is_ok_and(|answer| answer.to_string().len() > WORKER_FRAME)
                };
                self.subscribers[place].outgrown |= self.window.iter().any(large);
            }
            self.subscribers[place].late = !self.arrived(place, last);
            self.judge(
                place,
                last,
                self.subscribers[place]
                    .held
                    .frames
                    .saturating_sub(frames[place]),
            );
        }
        let users = (0..self.users.len()).map(|user| self.denied(user));
        for denied in users.collect::<Vec<_>>() {
            if !self.touched.is_empty() {
                self.counts.denied_only += u64::from(denied == Some(true));
                self.counts.hidden_column_pairs += u64::from(denied == Some(false));
            }
        }
    }

    fn arrived(&self, place: usize, last: usize) -> bool {
        let subscriber = &self.subscribers[place];
        match self.window[last].answers[&(subscriber.user, subscriber.query)].of(subscriber.place) {
            Err(Stop::Refused | Stop::OldFails) => subscriber.ended.is_some(),
            Err(Stop::Unknown(_)) => subscriber.held.data.is_some() || subscriber.ended.is_some(),
            Ok(expected) => {
                subscriber.ended.is_some()
                    || subscriber
                        .held
                        .data
                        .as_ref()
                        .is_some_and(|data| same_json(data, expected))
            }
        }
    }

    /// Judge one message as it arrives.
    fn take(&mut self, arrival: Arrival) {
        let since = arrival.at.saturating_duration_since(self.began).as_millis();
        let Some(subscriber) = self.subscribers.get(arrival.subscriber) else {
            self.find("connection", "", json!([arrival.kind, arrival.text]));
            return;
        };
        if subscriber.gone {
            return;
        }
        let first_frame = subscriber.held.frames == 0;
        let (user, query) = (subscriber.user, subscriber.query);
        let place = label(subscriber.place, subscriber.differences);
        let who = self.name(subscriber);
        if arrival.kind != "next" {
            self.subscribers[arrival.subscriber]
                .ended
                .get_or_insert(arrival.text);
            return;
        }
        *self.counts.frames.entry(place.clone()).or_default() += 1;
        // No value of a cell that this user may not see, anywhere in the frame.
        let own = self.queries[query].2.variables.to_string();
        let mut strange = BTreeSet::new();
        for mark in marks_of(&arrival.text) {
            self.counts.marks_checked += 1;
            if !self
                .window
                .iter()
                .any(|state| state.marks[user].contains(mark))
            {
                strange.insert(mark.to_owned());
            }
        }
        if !strange.is_empty() {
            let detail = json!({ "who": who, "marks": strange, "in its own variables":
                strange.iter().all(|mark| own.contains(mark)), "frame": arrival.text });
            self.find("leak", &place, detail);
        }
        self.named(user, &place, &arrival.payload);
        // Without the protocol there are no envelopes, so no differences.
        let asked = self.subscribers[arrival.subscriber].differences && self.protocol;
        let subscriber = &mut self.subscribers[arrival.subscriber];
        let before = subscriber.held.data.clone();
        let erred = arrival.payload.get("errors");
        if let Some(errors) = erred.filter(|_| arrival.payload["data"].is_null()) {
            subscriber.ended.get_or_insert(errors.to_string());
            return;
        }
        let erred = erred.is_some();
        if let Err(error) = subscriber.held.take(&arrival.payload, asked) {
            let detail = json!({ "who": who, "error": error, "frame": arrival.text });
            self.find("protocol", &place, detail);
            return;
        }
        self.counts.differences += subscriber.held.differences;
        subscriber.held.differences = 0;
        self.counts.patched += std::mem::take(&mut subscriber.held.patched);
        if let Some(mode) = subscriber.held.mode.take() {
            *self.counts.modes.entry(mode).or_default() += 1;
        }
        let data = subscriber.held.data.clone().unwrap_or_default();
        // It must be the answer of one moment of this window, not before the
        // one that the subscriber has already seen.
        let first = subscriber.state;
        let at = self.subscribers[arrival.subscriber].place;
        let answers: Vec<&Answer> = self
            .window
            .iter()
            .map(|state| state.answers[&(user, query)].of(at))
            .collect();
        // The live frames of the old version leave the field out and say nothing.
        let errs = |state: &State| at != Place::Old && state.answers[&(user, query)].erred;
        if erred {
            self.counts.erred += 1;
        }
        let known = !matches!(answers[0], Err(Stop::Unknown(_)));
        let errs: Vec<bool> = self.window.iter().map(errs).collect();
        let meets = |(moment, answer): (usize, &&Answer)| {
            let same = |answer| same_json(answer, &data) && erred == errs[moment];
            answer.as_ref().is_ok_and(same)
        };
        if known {
            let found = answers.iter().enumerate().skip(first).find(|at| meets(*at));
            let found = found.map(|(moment, _)| moment);
            let back = answers.iter().enumerate().take(first).any(&meets);
            match found {
                Some(found) => self.subscribers[arrival.subscriber].state = found,
                None => {
                    let detail = json!({ "who": who, "ms": since, "frame": data, "erred": erred,
                        "moments": answers.iter().skip(first).map(|a| a.as_ref().ok()).collect::<Vec<_>>() });
                    self.find(
                        if back { "went back" } else { "wrong frame" },
                        &place,
                        detail,
                    );
                }
            }
        }
        let denied = match self.touched.is_empty() || first_frame {
            true => None,
            false => self.denied(user),
        };
        match denied {
            Some(true) => {
                let detail = json!({ "who": who, "ms": since, "frame": arrival.text });
                self.find(
                    "frame after a commit that the user may not see",
                    &place,
                    detail,
                );
            }
            Some(false) => *self.counts.hidden_column_frames.entry(place).or_default() += 1,
            None => {
                if before.is_some_and(|before| same_json(&before, &data)) {
                    // A row of the answer may have a new revision; otherwise
                    // the frame says nothing.
                    let shown = |row: &(usize, String)| {
                        let mut states = self.window.iter();
                        states.any(|state| state.answers[&(user, query)].shown.contains(row))
                    };
                    let revised = self.touched.iter().flatten().any(shown);
                    let counts = match revised {
                        true => &mut self.counts.repeats,
                        false => &mut self.counts.needless,
                    };
                    *counts.entry(place).or_default() += 1;
                }
            }
        }
    }

    /// Judge what a subscriber holds once the window has settled.
    fn judge(&mut self, place: usize, last: usize, frames: u64) {
        let subscriber = &self.subscribers[place];
        let at = label(subscriber.place, subscriber.differences);
        let expected = &self.window[last].answers[&(subscriber.user, subscriber.query)];
        let respelled = expected.new != expected.old;
        let expected = expected.of(subscriber.place);
        match expected {
            Err(Stop::Refused) => {
                self.counts.refused += 1;
                if subscriber.ended.is_none() || subscriber.held.data.is_some() {
                    let detail =
                        json!({ "who": self.name(subscriber), "held": subscriber.held.data });
                    self.find("answered without a claim", &at, detail);
                }
            }
            Err(Stop::OldFails) if subscriber.ended.is_some() => self.counts.old_fails += 1,
            Err(Stop::OldFails) => {
                let detail = json!({ "who": self.name(subscriber), "held": subscriber.held.data });
                self.find("the old version does not fail", &at, detail);
            }
            Err(Stop::Unknown(_)) => self.counts.unknown += 1,
            Ok(_) if self.arrived(place, last) && subscriber.ended.is_none() => {
                self.counts.compared += 1;
                self.counts.respelled += u64::from(respelled && subscriber.place == Place::Old);
                if !self.touched.is_empty() && self.denied(subscriber.user) == Some(true) {
                    self.counts.denied_only_subscribers += u64::from(frames == 0);
                }
            }
            Ok(_) if subscriber.outgrown && subscriber.ended.is_some() => {
                self.counts.outgrown += 1;
            }
            Ok(_) if self.may_refuse(subscriber.user, refusal(subscriber.ended.as_deref())) => {
                self.counts.refused_alike += 1;
            }
            Ok(expected) => {
                let detail = json!({ "who": self.name(subscriber), "held": subscriber.held.data,
                    "expected": expected, "ended": subscriber.ended, "frames": frames });
                self.find("not what it should hold", &at, detail);
            }
        }
    }

    fn may_refuse(&self, user: usize, refusal: Option<&str>) -> bool {
        match refusal {
            Some("required session input") => self.short[user],
            refusal => refusal.is_some(),
        }
    }

    /// All that each place answers `user` now, with the headers.
    async fn whole(
        &self,
        http: &reqwest::Client,
        places: &[(Place, String)],
        user: usize,
        query: usize,
    ) -> Result<Vec<(Place, String)>, Failure> {
        let text = &self.queries[query].2;
        let mut answers = Vec::new();
        for (place, address) in places {
            let token = &self.tokens[user];
            let answer = whole(http, address, token, &text.query, &text.variables).await?;
            answers.push((*place, answer));
        }
        Ok(answers)
    }

    /// Ask every query anew, and compare it with the evaluation.
    async fn ask_all(&mut self, http: &reqwest::Client, places: &[(Place, String)]) {
        let last = self.window.len() - 1;
        let keys: Vec<(usize, usize)> = self.window[last].answers.keys().copied().collect();
        for (user, query) in keys {
            let mut wanting = Vec::new();
            for (place, address) in places {
                let text = &self.queries[query].2;
                let token = &self.tokens[user];
                let answer = fresh(http, address, token, &text.query, &text.variables).await;
                self.counts.fresh += 1;
                let at = *place;
                let place = format!("fresh {}", label(at, false));
                let who = json!({ "user": self.users[user].name, "claims": self.users[user].claims,
                    "text": text.query, "variables": text.variables });
                let answer = match answer {
                    Ok(answer) => answer,
                    Err(error) => {
                        self.find("no answer", &place, json!([who, error.to_string()]));
                        continue;
                    }
                };
                self.named(user, &place, &answer);
                let seen = &self.window[last].marks[user];
                let body = answer.to_string();
                let strange: Vec<&str> = marks_of(&body).filter(|m| !seen.contains(*m)).collect();
                if !strange.is_empty() {
                    let detail = json!({ "who": who, "marks": strange, "answer": answer });
                    self.find("leak", &place, detail);
                }
                let errors = answer.get("errors").map(Value::to_string);
                wanting.push(refusal(errors.as_deref()));
                match self.window[last].answers[&(user, query)].of(at) {
                    Ok(_) if self.may_refuse(user, wanting.last().copied().flatten()) => {}
                    Ok(expected)
                        if !same_json(&answer["data"], expected)
                            || errors.is_some()
                                != self.window[last].answers[&(user, query)].erred =>
                    {
                        let detail = json!({ "who": who, "answer": answer, "expected": expected });
                        self.find("fresh answer", &place, detail);
                    }
                    Err(Stop::Refused) if answer.get("errors").is_none() => {
                        let detail = json!({ "who": who, "answer": answer });
                        self.find("answered without a claim", &place, detail);
                    }
                    _ => {}
                }
            }
            if wanting.iter().any(|refusal| *refusal != wanting[0]) {
                let detail = json!([self.users[user].name, self.queries[query].2.query, wanting]);
                self.find("only some refuse", "", detail);
            }
        }
    }

    /// An envelope may name its user, and never another one.
    fn named(&mut self, user: usize, place: &str, answer: &Value) {
        let Some(named) = answer["extensions"]["distributed"].get("user") else {
            return;
        };
        self.counts.named += 1;
        let own = self.users[user].claims.get("x-user-id");
        if named.as_str() != own.map(String::as_str) {
            let detail = json!({ "own": own, "named": named, "answer": answer });
            self.find("names another user", place, detail);
        }
    }

    fn finish(self, history: &[Commit], app_file: &str) -> Report {
        if !self.findings.is_empty() {
            let queries = self.queries.iter().map(|(role, _, text)| {
                json!({ "role": role, "query": text.query, "variables": text.variables })
            });
            let users = self
                .users
                .iter()
                .map(|user| json!([user.name, user.role, user.claims]));
            let story = json!({
                "seed": self.options.seed,
                "app": app_file,
                "users": users.collect::<Vec<_>>(),
                "queries": queries.collect::<Vec<_>>(),
                "findings": self.findings,
                "commits": history,
            });
            let file = self.options.folder.join("story.json");
            let _ = std::fs::write(file, serde_json::to_vec_pretty(&story).expect("JSON"));
        }
        Report {
            counts: self.counts,
            findings: self.findings,
        }
    }
}

/// The unique values that `text` shows.
pub fn marks_of(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(MARK).filter_map(|(at, _)| {
        let mark = text.get(at..at + MARK.len() + 7)?;
        mark.ends_with('q').then_some(mark)
    })
}
