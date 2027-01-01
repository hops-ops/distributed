//! Review of the shared live coordinator without a socket or a clock: origins
//! whose frames are harmed on the way, clients of both kinds that come, leave,
//! read slowly and expire at any point between `read` and `hear`, and after each
//! step what every one of them holds, next to what the origin answers.
//!
//! `LIVE_MODEL_SEED` runs one seed, `LIVE_MODEL_RUNS` says how many.
use distributed::gateway::delivery::*;
use distributed::graphql::follow;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Weak};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

const SCOPES: [&str; 2] = ["alice", "bob"];
const DOCUMENTS: [&str; 2] = [
    "subscription { rows { id title } }",
    "subscription { rows(limit: 2) { id title } }",
];
/// Who may see the positions of what it reads.
fn resumable(scope: &str) -> bool {
    scope == "alice"
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: usize,
    revision: u64,
    title: String,
}
/// What one scope's read answered at each position.
type Answers = Vec<Vec<Row>>;
type What = (&'static str, usize);

fn record(what: What, row: &Row, path: Value) -> Value {
    json!({"path": path, "model": "Row", "scopeToken": format!("row-{}-{}", what.0, row.id),
        "incarnation": "1", "revision": row.revision.to_string(), "tombstone": false})
}
fn value(row: &Row) -> Value {
    json!({"id": row.id, "title": row.title})
}
fn indexes(what: What, position: usize) -> Value {
    if !resumable(what.0) {
        return json!([]);
    }
    let position = position.to_string();
    json!([{"projection": "rows", "scopeToken": format!("index-{}", what.0), "position": position,
        "resume": {"projection": "rows", "position": position,
            "token": format!("{}-{}-{position}", what.0, what.1)}}])
}
fn complete(what: What, position: usize, rows: &[Row], number: Option<u64>, turn: usize) -> Value {
    let paths = rows.iter().enumerate();
    let mut records: Vec<_> = paths
        .map(|(at, row)| record(what, row, json!(["rows", at.to_string()])))
        .collect();
    // An origin that answers again may list them in another order.
    if !records.is_empty() {
        let turn = turn % records.len();
        records.rotate_left(turn);
    }
    let indexes = indexes(what, position);
    let all = indexes.as_array().unwrap().iter();
    let cursors: Vec<_> = all.map(|index| index["resume"].clone()).collect();
    let mode = ["snapshot", "resumable"][usize::from(resumable(what.0))];
    let mut live = json!({"mode": mode, "reset": !resumable(what.0), "cursors": cursors});
    if let Some(number) = number {
        live["frame"] = number.into();
    }
    json!({"data": {"rows": rows.iter().map(value).collect::<Vec<_>>()},
        "extensions": {"distributed": {
            "protocolVersion": 1, "schemaHash": "schema", "authorizationGeneration": "policy",
            "cacheScope": what.0, "operation": format!("operation-{}", what.1),
            "snapshot": {"scopeToken": format!("read-{}-{}", what.0, what.1), "recordsComplete": true,
                "indexesComparable": resumable(what.0), "records": records, "indexes": indexes,
                "observations": []},
            "live": live}}})
}
fn difference(what: What, old: &[Row], new: (usize, &[Row]), number: u64) -> Value {
    let mut items: Vec<Value> = Vec::new();
    for row in new.1 {
        let was = old.iter().position(|old| old.id == row.id);
        let item = match was {
            Some(at) if old[at] == *row => {
                let last = items.last().and_then(Value::as_array).cloned();
                let run = last.and_then(|last| Some((last[0].as_u64()?, last[1].as_u64()?)));
                match run {
                    Some((from, count)) if (from + count) as usize == at => {
                        items.pop();
                        json!([from, count + 1])
                    }
                    _ => json!([at, 1]),
                }
            }
            Some(at) => json!([at, {"fields": {"title": {"value": row.title}},
                "revision": ["1", row.revision.to_string()]}]),
            None => json!({"value": value(row), "records": [record(what, row, json!([]))]}),
        };
        items.push(item);
    }
    let mut difference = json!({"frame": number, "indexes": indexes(what, new.0)});
    if old != new.1 {
        difference["change"] = json!({ "items": items });
    }
    json!({"data": null, "extensions": {"distributed": {"protocolVersion": 1, "difference": difference}}})
}
/// `answer` where a field of row `which` failed: that row lacks it. Past the
/// rows it is a field that may be null, and was, so that the data is as it was.
fn failed(what: What, mut answer: Value, which: usize) -> Value {
    if let Some(row) = answer["data"]["rows"].get_mut(which) {
        row.as_object_mut().unwrap().remove("title");
    }
    let message = format!("{} has no value here", what.0);
    answer["errors"] = json!([{"message": message, "path": ["rows", which, "title"]}]);
    answer
}
/// An answer without its number and the order of its records.
fn says(frame: &Value) -> Value {
    let mut frame = frame.clone();
    let protocol = &mut frame["extensions"]["distributed"];
    protocol["live"].as_object_mut().unwrap().remove("frame");
    let records = protocol["snapshot"]["records"].as_array_mut().unwrap();
    records.sort_by_key(ToString::to_string);
    frame
}

#[derive(Default)]
struct Queue {
    frames: VecDeque<Arc<LiveFrame>>,
    end: Option<LiveEnd>,
}
struct Outlet {
    queue: Rc<RefCell<Queue>>,
    capacity: usize,
    all: Rc<RefCell<Vec<Weak<LiveFrame>>>>,
}
impl LiveOutlet for Outlet {
    fn offer(&mut self, frame: Arc<LiveFrame>) -> bool {
        self.all.borrow_mut().push(Arc::downgrade(&frame));
        let mut queue = self.queue.borrow_mut();
        let room = queue.frames.len() < self.capacity;
        if room {
            queue.frames.push_back(frame);
        }
        room
    }
    fn close(self, end: LiveEnd) {
        let was = self.queue.borrow_mut().end.replace(end);
        assert!(was.is_none());
    }
}
struct Driver(Rc<Cell<bool>>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.set(true);
    }
}
struct Model;
impl LiveRuntime for Model {
    type Outlet = Outlet;
    /// Whose credential it is.
    type Source = u64;
    type Driver = Driver;
}

/// An open upstream: the origin's end of it, and what is on the way.
struct Open {
    upstream: LiveUpstream<u64>,
    what: What,
    asked: bool,
    frames: u64,
    at: Option<usize>,
    /// Its last answer had errors. What comes after that is complete.
    failed: bool,
    way: VecDeque<Option<Result<Value, String>>>,
    /// Read, and not yet heard.
    said: Option<LiveSaid>,
}
struct Task {
    cancelled: Rc<Cell<bool>>,
    open: Option<Open>,
}
struct Client {
    name: u64,
    id: u64,
    what: What,
    expires_at: u64,
    queue: Rc<RefCell<Queue>>,
    sent: LiveSent,
    asked: bool,
    frames: u64,
    shown: Option<Value>,
    at: usize,
}

#[derive(Debug, Default)]
struct Seen {
    frames: usize,
    differences: usize,
    alone: usize,
    resets: usize,
    expired: usize,
    misfits: usize,
    upstreams: usize,
    handoffs: u64,
    deduplicated: u64,
    failed: usize,
}

struct World {
    rng: Rng,
    live: LiveCoordinator<Model>,
    limits: LiveLimits,
    bytes: usize,
    now: u64,
    answers: BTreeMap<What, Answers>,
    tasks: BTreeMap<u64, Task>,
    clients: Vec<Client>,
    all: Rc<RefCell<Vec<Weak<LiveFrame>>>>,
    names: u64,
    harm: usize,
    /// How many of a hundred answers have errors. An upstream's next one may say
    /// the same without them, and another upstream's never had them.
    fails: usize,
    seen: Seen,
    log: Log,
}
/// What happened, said when a run fails.
#[derive(Clone)]
struct Log(Rc<RefCell<Vec<String>>>, u64);
impl Log {
    fn push(&self, line: String) {
        self.0.borrow_mut().push(line);
    }
}
impl Drop for Log {
    fn drop(&mut self) {
        let lines = std::mem::take(&mut *self.0.borrow_mut());
        if std::thread::panicking() && !lines.is_empty() {
            let last = lines.len().saturating_sub(60);
            eprintln!("LIVE_MODEL_SEED={}\n{}", self.1, lines[last..].join("\n"));
        }
    }
}

impl World {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let queue_frames = 2 + rng.below(6);
        let limits = LiveLimits {
            groups: 2 + rng.below(7),
            consumers: 1 + rng.below(6),
            queue_frames,
            history_frames: 1 + rng.below(queue_frames),
            frame_bytes: if rng.chance(30) { 1500 } else { 1 << 20 },
            ..Default::default()
        };
        let bytes = if rng.chance(25) { 20_000 } else { usize::MAX };
        let mut answers = BTreeMap::new();
        for scope in SCOPES {
            for document in 0..DOCUMENTS.len() {
                answers.insert((scope, document), vec![Vec::new()]);
            }
        }
        Self {
            harm: [0, 10, 30][rng.below(3)],
            fails: [0, 15, 50][rng.below(3)],
            rng,
            live: LiveCoordinator::new(limits, bytes).unwrap(),
            limits,
            bytes,
            now: 1_000_000,
            answers,
            tasks: BTreeMap::new(),
            clients: Vec::new(),
            all: Rc::default(),
            names: 0,
            seen: Seen::default(),
            log: Log(Rc::default(), seed),
        }
    }
    fn commit(&mut self) {
        let position = self.answers[&("alice", 0)].len() as u64;
        for (what, answers) in &mut self.answers {
            let mut rows = answers.last().unwrap().clone();
            for _ in 0..1 + self.rng.below(2) {
                match self.rng.below(5) {
                    0 if !rows.is_empty() => {
                        rows.remove(self.rng.below(rows.len()));
                    }
                    1 if !rows.is_empty() => {
                        let row = rows.remove(self.rng.below(rows.len()));
                        rows.insert(self.rng.below(rows.len() + 1), row);
                    }
                    2 => {}
                    _ => {
                        let id = self.rng.below(6);
                        let text = "x".repeat(self.rng.below(200));
                        let title = format!("{}'s {position} {text}", what.0);
                        let row = Row {
                            id,
                            revision: position,
                            title,
                        };
                        match rows.iter().position(|row| row.id == id) {
                            Some(at) => rows[at] = row,
                            None => rows.push(row),
                        }
                    }
                }
            }
            answers.push(rows);
        }
    }
    fn join(&mut self, what: What, asks: bool, resume: Option<Value>) {
        self.names += 1;
        let name = self.names;
        let mut request = json!({"query": DOCUMENTS[what.1]});
        if asks || self.rng.chance(20) {
            request["extensions"]["distributed"]["differences"] = asks.into();
        }
        if let Some(cursors) = resume {
            request["extensions"]["distributed"]["resume"] = json!({ "cursors": cursors });
        }
        let differences = take_differences(&mut request);
        assert_eq!(differences, asks);
        let identity = OriginIdentity {
            application: "app".into(),
            endpoint: "origin".into(),
            schema_hash: "schema".into(),
            protocol_hash: "protocol".into(),
            authorization_generation: "policy".into(),
            cache_scope: what.0.into(),
        };
        let lasts = [2, 5, 40][self.rng.below(3)];
        let expires_at = self.now + 1 + self.rng.below(lasts) as u64;
        // As an origin's, it is another one after each commit.
        let validator = match self.rng.chance(50) {
            true => "same".into(),
            false => self.answers[&what].len().to_string(),
        };
        let admission = OriginAdmission {
            key: OperationKey::from_origin(&identity, &request).unwrap(),
            identity,
            operation: format!("operation-{}", what.1),
            validator,
            validated_at: self.now,
            expires_at,
            policy: SnapshotPolicy::Current,
        };
        let queue = Rc::new(RefCell::new(Queue::default()));
        let outlet = Outlet {
            queue: queue.clone(),
            capacity: self.limits.queue_frames,
            all: self.all.clone(),
        };
        let input = LiveInput {
            admission,
            request,
            freshness: None,
            source: name,
        };
        let joined = match self.live.join(input, outlet, 0, self.now) {
            Ok(joined) => joined,
            Err(error) => {
                assert_eq!(error, DeliveryError::Unavailable, "{name}");
                self.seen.alone += 1;
                return;
            }
        };
        self.log.push(format!(
            "{name} joins {} for {what:?}, asks {asks}, until {expires_at}",
            joined.generation
        ));
        if joined.start {
            let cancelled = Rc::new(Cell::new(false));
            self.live
                .attach(joined.generation, Driver(cancelled.clone()));
            let task = Task {
                cancelled,
                open: None,
            };
            assert!(self.tasks.insert(joined.generation, task).is_none());
        }
        self.clients.push(Client {
            name,
            id: joined.id,
            what,
            expires_at,
            queue,
            sent: LiveSent::new(differences),
            asked: asks,
            frames: 0,
            shown: None,
            at: 0,
        });
    }
    /// The next thing that one driver does. False when there is nothing.
    fn drive(&mut self, generation: u64) -> bool {
        let task = self.tasks.get_mut(&generation).unwrap();
        if task.cancelled.get() {
            self.tasks.remove(&generation);
            return true;
        }
        let Some(open) = &mut task.open else {
            let Some(upstream) = self.live.upstream(generation, self.now) else {
                self.live.end(generation, LiveEnd::ResetRequired);
                self.tasks.remove(&generation);
                return true;
            };
            let input = &upstream.input;
            assert!(input.admission.expires_at > self.now);
            let scope = SCOPES
                .iter()
                .find(|s| **s == input.admission.identity.cache_scope);
            let document = DOCUMENTS.iter().position(|d| input.request["query"] == **d);
            let what = (*scope.unwrap(), document.unwrap());
            let asked = input.request["extensions"]["distributed"]["differences"] == true;
            self.log.push(format!(
                "{generation} opens, asks {asked}, by {}",
                input.source
            ));
            self.seen.upstreams += 1;
            task.open = Some(Open {
                upstream,
                what,
                asked,
                frames: 0,
                at: None,
                failed: false,
                way: VecDeque::new(),
                said: None,
            });
            return true;
        };
        if let Some(said) = open.said.take() {
            if matches!(said, LiveSaid::Misfit) {
                self.seen.misfits += 1;
            }
            let goes_on = self.live.hear(&mut open.upstream, said, 0, self.now);
            self.log
                .push(format!("{generation} hears, goes on {goes_on}"));
            if !goes_on {
                task.open = None;
            }
            return true;
        }
        // Its credential expired: nobody waits for it any more.
        if open.upstream.input.admission.expires_at <= self.now {
            self.log
                .push(format!("{generation} ends with its credential"));
            task.open = None;
            return true;
        }
        let Some(sent) = open.way.pop_front() else {
            return false;
        };
        open.said = Some(open.upstream.read(sent));
        true
    }
    /// The origin sends one upstream its next frame, perhaps harmed.
    fn send(&mut self, generation: u64, harmless: bool) {
        let Some(open) = self
            .tasks
            .get_mut(&generation)
            .and_then(|t| t.open.as_mut())
        else {
            return;
        };
        let answers = &self.answers[&open.what];
        let latest = answers.len() - 1;
        if open.at == Some(latest) && !open.failed {
            return;
        }
        // Commits close together are one frame.
        let position = match open.at {
            Some(at) if !harmless && at < latest => at + 1 + self.rng.below(latest - at),
            _ => latest,
        };
        let rows = &answers[position];
        open.frames += 1;
        let number = open.asked.then_some(open.frames);
        let fails = !harmless && self.rng.chance(self.fails);
        let whole = !open.asked || open.at.is_none() || open.failed || fails || self.rng.chance(10);
        let turn = self.rng.below(7);
        let frame = match open.at {
            Some(at) if !whole => {
                difference(open.what, &answers[at], (position, rows), open.frames)
            }
            _ => complete(open.what, position, rows, number, turn),
        };
        let frame = match fails {
            true => failed(open.what, frame, self.rng.below(rows.len() + 1)),
            false => frame,
        };
        open.at = Some(position);
        open.failed = fails;
        if harmless || !self.rng.chance(self.harm) {
            open.way.push_back(Some(Ok(frame)));
            return;
        }
        let harm = if open.asked {
            self.rng.below(9)
        } else {
            7 + self.rng.below(2)
        };
        self.log.push(format!("{generation} is harmed: {harm}"));
        match harm {
            // Lost.
            0 => {}
            1 => open.way.extend([Some(Ok(frame.clone())), Some(Ok(frame))]),
            2 => open.way.push_front(Some(Ok(frame))),
            3 => {
                let mut frame = frame;
                let protocol = &mut frame["extensions"]["distributed"];
                let member = ["live", "difference"][usize::from(!whole)];
                protocol[member]["frame"] = (open.frames + 1).into();
                open.way.push_back(Some(Ok(frame)));
            }
            4 => {
                let mut frame = frame;
                frame["extensions"]["distributed"]["cacheScope"] = "mallory".into();
                open.way.push_back(Some(Ok(frame)));
            }
            5 => {
                // A failure, or a difference that says more than it may. An
                // answer with errors is none of these (finding 4).
                let mut frame = frame;
                frame["errors"] = json!([{"message": "failed"}]);
                if whole {
                    frame["data"] = serde_json::Value::Null;
                }
                open.way.push_back(Some(Ok(frame)));
            }
            // A change of what was there two frames before.
            6 => {
                let none = Vec::new();
                let before = answers.get(position.wrapping_sub(3)).unwrap_or(&none);
                let (what, number) = (open.what, open.frames);
                let same = position > 0 && *before == answers[position - 1];
                if same {
                    open.way.push_back(Some(Ok(frame)));
                } else {
                    let misplaced = json!([[before.len() + 50, 1]]);
                    let mut frame = difference(what, before, (position, rows), number);
                    frame["extensions"]["distributed"]["difference"]["change"] =
                        json!({ "items": misplaced });
                    open.way.push_back(Some(Ok(frame)));
                }
            }
            7 => open.way.push_back(Some(Err("cut".into()))),
            _ => open.way.push_back(None),
        }
    }
    /// One client takes the next of its queue. What ended is there no more.
    fn take(&mut self, at: usize) -> bool {
        let client = &mut self.clients[at];
        let (frame, end) = {
            let mut queue = client.queue.borrow_mut();
            let ended = queue.end.filter(|end| *end != LiveEnd::Complete);
            match ended {
                Some(end) => (None, Some(end)),
                None => (queue.frames.pop_front(), queue.end),
            }
        };
        if client.expires_at <= self.now {
            self.seen.expired += 1;
            self.drop_client(at);
            return true;
        }
        if let Some(frame) = frame {
            self.hear(at, frame);
            return true;
        }
        let Some(end) = end else { return false };
        let client = &self.clients[at];
        let (what, asks, shown) = (client.what, client.asked, client.shown.clone());
        self.log.push(format!("{} ends: {end:?}", client.name));
        match end {
            LiveEnd::Alone => {
                assert!(shown.is_none(), "{} was sent something", client.name);
                self.seen.alone += 1;
            }
            LiveEnd::Complete | LiveEnd::ResetRequired | LiveEnd::AuthExpired => {
                self.seen.resets += 1;
            }
            end => panic!("{end:?}"),
        }
        self.drop_client(at);
        if end == LiveEnd::ResetRequired {
            let cursors =
                shown.map(|shown| shown["extensions"]["distributed"]["live"]["cursors"].clone());
            let resume = cursors.filter(|cursors| !cursors.as_array().unwrap().is_empty());
            let resume = resume.filter(|_| self.rng.chance(70));
            self.join(what, asks, resume);
        }
        true
    }
    fn drop_client(&mut self, at: usize) {
        let client = self.clients.remove(at);
        self.log.push(format!("{} is gone", client.name));
        self.live.leave(client.id);
    }
    fn hear(&mut self, at: usize, frame: Arc<LiveFrame>) {
        let client = &mut self.clients[at];
        let text = client.sent.text(frame);
        let name = client.name;
        for other in SCOPES.iter().filter(|scope| **scope != client.what.0) {
            assert!(!text.contains(other), "{name} was sent {text}");
        }
        assert!(!text.contains("mallory"), "{name} was sent {text}");
        let sent: Value = serde_json::from_str(&text).unwrap();
        client.frames += 1;
        let protocol = &sent["extensions"]["distributed"];
        let changed = protocol.get("difference");
        let number = changed.map_or(&protocol["live"]["frame"], |changed| &changed["frame"]);
        let expected = client.asked.then_some(client.frames);
        assert_eq!(number.as_u64(), expected, "{name} was sent {sent}");
        assert!(
            changed.is_none() || client.asked,
            "{name} did not ask: {sent}"
        );
        self.seen.frames += 1;
        self.seen.differences += usize::from(changed.is_some());
        let shown = follow(client.shown.as_ref(), sent.clone());
        let shown = shown.unwrap_or_else(|| panic!("{name} cannot follow {sent}"));
        // It is an answer that the origin gave, and none before the last.
        let holds = says(&shown);
        let answers = &self.answers[&client.what];
        let failure = shown.get("errors").is_some();
        self.seen.failed += usize::from(failure);
        let held = (client.at..answers.len()).find(|position| {
            let rows = &answers[*position];
            let answer = complete(client.what, *position, rows, None, 0);
            match failure {
                true => (0..=rows.len())
                    .any(|which| holds == says(&failed(client.what, answer.clone(), which))),
                false => holds == says(&answer),
            }
        });
        let Some(held) = held else {
            panic!(
                "{name} holds what was never answered after {}: {shown}\nit was sent {sent}\nand had {:?}",
                client.at, client.shown
            );
        };
        client.at = held;
        client.shown = Some(shown);
    }
    /// No more bytes than there is room for, of every frame that anybody has.
    fn weigh(&self) {
        let mut all = self.all.borrow_mut();
        all.retain(|frame| frame.strong_count() > 0);
        let mut seen = BTreeSet::new();
        let held: usize = (all.iter().filter_map(Weak::upgrade))
            .filter(|frame| seen.insert(Arc::as_ptr(frame)))
            .map(|frame| frame.bytes())
            .sum();
        assert!(held <= self.bytes, "{held} of {}", self.bytes);
    }
    fn step(&mut self) {
        let tasks: Vec<u64> = self.tasks.keys().copied().collect();
        match self.rng.below(20) {
            0..=1 => self.commit(),
            2..=3 if self.clients.len() < 14 => {
                let what = (SCOPES[self.rng.below(2)], self.rng.below(2));
                let asks = self.rng.chance(60);
                // Some come back to where they were.
                let known = self.answers[&what].len();
                let resume = (resumable(what.0) && self.rng.chance(30)).then(|| {
                    let position = self.rng.below(known);
                    json!([indexes(what, position)[0]["resume"]])
                });
                self.join(what, asks, resume);
            }
            4 if !self.clients.is_empty() && self.rng.chance(50) => {
                let at = self.rng.below(self.clients.len());
                self.drop_client(at);
            }
            5 if self.rng.chance(15) => self.now += 1,
            6..=9 if !tasks.is_empty() => {
                let generation = tasks[self.rng.below(tasks.len())];
                self.send(generation, false);
            }
            10..=15 if !tasks.is_empty() => {
                let generation = tasks[self.rng.below(tasks.len())];
                self.drive(generation);
            }
            _ if !self.clients.is_empty() => {
                let at = self.rng.below(self.clients.len());
                self.take(at);
            }
            _ => {}
        }
        self.weigh();
    }
    /// Nothing is harmed any more, and nothing fails. Each client then has the
    /// newest answer, and needs no commit for it unless something was lost.
    fn settle(&mut self) {
        if self.harm > 0 || self.rng.chance(50) {
            self.commit();
        }
        for round in 0.. {
            assert!(round < 1000, "it never settles");
            let mut did = false;
            for generation in self.tasks.keys().copied().collect::<Vec<_>>() {
                self.send(generation, true);
                while self.tasks.contains_key(&generation) && self.drive(generation) {
                    did = true;
                    self.send(generation, true);
                }
            }
            let mut at = 0;
            while at < self.clients.len() {
                match self.take(at) {
                    true => did = true,
                    false => at += 1,
                }
            }
            if !did {
                // What was lost on the way is seen with the next frame.
                let behind = self.behind();
                if behind.is_empty() {
                    break;
                }
                assert!(round < 900 && self.harm > 0, "behind: {behind:?}");
                self.commit();
            }
            self.weigh();
        }
    }
    fn behind(&self) -> Vec<(u64, usize)> {
        let late = self.clients.iter().filter(|client| {
            let answers = &self.answers[&client.what];
            let newest = says(&complete(
                client.what,
                answers.len() - 1,
                answers.last().unwrap(),
                None,
                0,
            ));
            client.shown.as_ref().map(says) != Some(newest)
        });
        late.map(|client| (client.name, client.at)).collect()
    }
    /// Everybody leaves: there is then as much room as at first.
    fn empty(mut self) -> Seen {
        while !self.clients.is_empty() {
            self.drop_client(0);
        }
        let counts = self.live.counts();
        assert_eq!((counts.groups, counts.consumers), (0, 0));
        assert!(self.tasks.values().all(|task| task.cancelled.get()));
        self.tasks.clear();
        self.all
            .borrow_mut()
            .retain(|frame| frame.strong_count() > 0);
        assert!(self.all.borrow().is_empty(), "a frame that nobody has");
        if self.bytes < usize::MAX {
            let what = ("alice", 0);
            self.join(what, false, None);
            let generation = *self.tasks.keys().next().unwrap();
            self.drive(generation);
            let rows = |length| {
                let title = "x".repeat(length);
                [Row {
                    id: 0,
                    revision: 1,
                    title,
                }]
            };
            let length = |rows: &[Row]| complete(what, 9, rows, Some(1), 0).to_string().len();
            let fits = rows(self.bytes / 2 - length(&rows(0)));
            assert_eq!(2 * length(&fits), self.bytes);
            if length(&fits) <= self.limits.frame_bytes {
                let open = self.tasks.get_mut(&generation).unwrap().open.as_mut();
                let open = open.unwrap();
                open.way
                    .push_back(Some(Ok(complete(what, 9, &fits, Some(1), 0))));
                self.drive(generation);
                self.drive(generation);
                let queue = self.clients[0].queue.borrow();
                assert_eq!((queue.frames.len(), queue.end), (1, None), "room was lost");
            }
        }
        self.seen.handoffs = counts.handoffs;
        self.seen.deduplicated = counts.deduplicated;
        self.seen
    }
}

fn run(seed: u64) -> Seen {
    let mut world = World::new(seed);
    for _ in 0..4 {
        for _ in 0..150 {
            world.step();
        }
        world.settle();
    }
    world.empty()
}

#[test]
fn every_client_of_a_shared_read_holds_an_answer_of_its_own() {
    let seed = std::env::var("LIVE_MODEL_SEED").ok();
    let runs = std::env::var("LIVE_MODEL_RUNS").map_or(400, |runs| runs.parse().unwrap());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let first = now.unwrap().as_micros() as u64;
    let seeds: Vec<u64> = match seed {
        Some(seed) => vec![seed.parse().unwrap()],
        None => (0..runs).map(|n| first + n).collect(),
    };
    let mut all = Seen::default();
    for seed in &seeds {
        let seen = run(*seed);
        all.frames += seen.frames;
        all.differences += seen.differences;
        all.alone += seen.alone;
        all.resets += seen.resets;
        all.expired += seen.expired;
        all.misfits += seen.misfits;
        all.upstreams += seen.upstreams;
        all.handoffs += seen.handoffs;
        all.deduplicated += seen.deduplicated;
        all.failed += seen.failed;
    }
    println!("seeds {}..={}: {all:?}", seeds[0], seeds[seeds.len() - 1]);
}

/// A live query of 60 KB that was open for a while, and then clients that come
/// one after the other while nothing changes. Each has read all that it was
/// sent, so there is as much room as for one, and the next commit reaches all,
/// and the one client of somebody else's read.
fn clients_that_come_to_a_quiet_read(asks: bool) -> (usize, u64) {
    let mut world = World::new(1);
    (world.harm, world.fails, world.bytes) = (0, 0, 16 << 20);
    world.limits = LiveLimits {
        groups: 4,
        consumers: 1024,
        frame_bytes: 64 << 10,
        ..Default::default()
    };
    world.live = LiveCoordinator::new(world.limits, world.bytes).unwrap();
    let (what, other) = (("alice", 0), ("bob", 0));
    fn commit(world: &mut World, what: What) {
        let answers = world.answers.get_mut(&what).unwrap();
        let revision = answers.len() as u64;
        let title = format!("{revision} {}", "x".repeat(60_000));
        answers.push(vec![Row {
            id: 0,
            revision,
            title,
        }]);
        quiet(world);
    }
    fn quiet(world: &mut World) {
        loop {
            let mut did = false;
            for generation in world.tasks.keys().copied().collect::<Vec<_>>() {
                world.send(generation, true);
                while world.tasks.contains_key(&generation) && world.drive(generation) {
                    did = true;
                    world.send(generation, true);
                }
            }
            let mut at = 0;
            while at < world.clients.len() {
                let taken = world.take(at);
                did |= taken;
                at += usize::from(!taken);
            }
            if !did {
                return;
            }
        }
    }
    world.join(other, asks, None);
    commit(&mut world, other);
    world.join(what, asks, None);
    (0..12).for_each(|_| commit(&mut world, what));
    for _ in 0..200 {
        world.join(what, asks, None);
        quiet(&mut world);
    }
    let alone = world.seen.alone;
    commit(&mut world, other);
    println!("{} resets of somebody else", world.live.counts().resets);
    commit(&mut world, what);
    (alone, world.live.counts().resets)
}

#[test]
fn clients_that_read_all_of_a_quiet_read_leave_room() {
    assert_eq!(clients_that_come_to_a_quiet_read(false), (0, 0));
}

#[test]
fn clients_that_follow_all_of_a_quiet_read_leave_room() {
    let (alone, resets) = clients_that_come_to_a_quiet_read(true);
    assert_eq!((alone, resets), (0, 0), "who reads alone, and resets");
}
