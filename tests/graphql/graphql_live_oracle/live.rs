//! One seed at work: commits on one side, frames checked on the other.
//!
//! Every check is about order, never about time. A frame is judged when it
//! comes, against the commits since the subscriber's last one, so a slow
//! machine delays a verdict and cannot change it.

use std::collections::HashMap;
use std::time::Duration;

use common::graphql::Db;
use common::with_repository;
use distributed::graphql::follow;
use distributed::microsvc::Session;
use distributed::read_model::ReadModelChange;
use distributed::table::{RowValues, TableMutation, TableWritePlan};
use distributed::ReadModelWritePlanStore;
use futures_util::stream::{BoxStream, StreamExt};
use serde_json::{json, Value as Json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{timeout_at, Instant};
use tokio_stream::wrappers::UnboundedReceiverStream;
use tokio_stream::StreamMap;

use super::causal::Projector;
use super::model::{only_key, Selection, State, Viewer};
use super::{within, Coverage, Rng, SETTLE_TIMEOUT};

/// What a response says of one state of the database.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub data: Json,
    /// With the causal protocol: the revision of each row shown. It can change
    /// while the data does not, when a projector rewrites a row with values
    /// the document does not select. Clients order overlapping results by it,
    /// so that is news, and the engine sends it.
    evidence: Json,
    /// How far the projector got, for a role no row policy restricts. Every
    /// commit of the projector moves it, to whichever table.
    position: Json,
}

impl Answer {
    /// The answer, and the replay a resumed live query gets with it: the
    /// commits since its last frame, and the rows they wrote elsewhere. A
    /// one-shot query has no last frame, so replay is not part of an answer.
    pub fn of(mut response: Json) -> Result<(Self, Vec<Json>), String> {
        if let Some(errors) = response.get("errors") {
            return Err(errors.to_string());
        }
        let mut snapshot = match response.pointer_mut("/extensions/distributed/snapshot") {
            Some(snapshot) => snapshot.take(),
            None => Json::Null,
        };
        let mut take = |field| match snapshot.get_mut(field) {
            Some(Json::Array(items)) => std::mem::take(items),
            _ => Vec::new(),
        };
        let mut replay = take("observations");
        let (mut shown, elsewhere): (Vec<_>, Vec<_>) = take("records")
            .into_iter()
            .partition(|record| record.get("path").is_some());
        replay.extend(elsewhere);
        // Clients find a row's evidence by its path. The order says nothing:
        // the engine lists a row that is shown twice at once, and a client
        // that follows differences lists it where it is.
        shown.sort_by_cached_key(|record| record["path"].to_string());
        let position = take("indexes");
        let answer = Self {
            data: response["data"].take(),
            evidence: json!([snapshot, shown]),
            position: position.into(),
        };
        Ok((answer, replay))
    }

    fn same_result(&self, other: &Self) -> bool {
        self.data == other.data && self.evidence == other.evidence
    }
}

impl std::fmt::Display for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            data,
            evidence,
            position,
        } = self;
        write!(f, "{data} evidence {evidence} position {position}")
    }
}

/// One subscriber: who it is, what it reads, and how far its frames got.
pub struct View<'a> {
    pub viewer: Viewer<'a>,
    pub read: &'a Selection,
    pub session: Session,
    /// The person, who may be the one of an earlier subscriber, or nobody in
    /// particular: whoever is another has tokens apart, also where session and
    /// document are the same. Behind a gateway the origin knows people by what
    /// the proxy says of them, so there each role and user id is a person.
    pub person: Option<usize>,
    pub document: String,
    /// Asks for differences, as the replica does.
    pub differences: bool,
    /// The last complete frame, or what the last difference made of it.
    pub shown: Option<Json>,
    /// Taken after each frame before asking for the next: a slow client skips
    /// frames, and must still end at the newest answer.
    pub pace: Duration,
    /// The one-shot answer at each of [`Live::states`].
    pub answers: Vec<Answer>,
    /// Which of `answers` the last frame was; `None` before the first.
    pub last: Option<usize>,
    /// The first of `answers` that the next frame may be.
    pub next: usize,
    /// Frames since it subscribed.
    pub frames: usize,
    /// What each of its frames gave to resume from, also those of earlier
    /// subscriptions.
    pub places: Vec<Place>,
    /// Where this subscription resumed from.
    pub resumed: Option<Place>,
}

/// What a client keeps of a frame to resume from.
#[derive(Clone, Debug)]
pub struct Place {
    /// The scope of the client's caches and of the snapshot: the cursors are
    /// good for nobody whose scopes are others.
    scopes: [Json; 2],
    cursors: Json,
    position: Option<u64>,
}

impl Place {
    fn of(frame: &Json) -> Option<Self> {
        let protocol = frame.pointer("/extensions/distributed")?;
        let snapshot = &protocol["snapshot"];
        Some(Self {
            scopes: [
                protocol["cacheScope"].clone(),
                snapshot["scopeToken"].clone(),
            ],
            cursors: protocol["live"]["cursors"].clone(),
            position: position(&snapshot["indexes"]),
        })
    }
}

fn position(indexes: &Json) -> Option<u64> {
    indexes[0]["position"].as_str()?.parse().ok()
}

impl View<'_> {
    /// Whether it has the scopes of `other`, so that both have the same tokens.
    pub fn alike(&self, other: &Self) -> bool {
        let scopes = |view: &Self| view.places.first().map(|place| place.scopes.clone());
        scopes(self).is_some_and(|own| scopes(other) == Some(own))
    }

    /// Whether the last frame says what a fresh query would. A position that
    /// only commits to tables outside the read moved is not awaited: nothing
    /// tells this subscriber of them.
    fn caught_up(&self) -> bool {
        let (Some(last), Some(newest)) = (self.last, self.answers.last()) else {
            return false;
        };
        self.answers[last].same_result(newest)
    }

    /// Whether the read touches the table `mutation` writes. A relationship's
    /// field ends in its target's number, and `t2` joins `t0` and `t1`.
    fn reads(&self, state: &State, mutation: &TableMutation) -> bool {
        let (table, _) = state.target(mutation);
        let related = ["children_", "parent_", "joined_"]
            .iter()
            .any(|field| self.document.contains(&format!("{field}{table}")));
        table == self.read.table || related || (table == 2 && self.document.contains("joined_"))
    }
}

/// What one live query sent. `None` is its end, which must never come.
type Frames = UnboundedReceiverStream<Option<Json>>;

/// Runs an operation for a session of a [`View::person`], and gives what a client
/// is sent for it.
pub type Operate =
    Box<dyn Fn(&Session, Option<usize>, Json) -> BoxStream<'static, Json> + Send + Sync>;

pub struct Live<'a> {
    pub projector: Option<Projector>,
    pub operate: Operate,
    /// The rows at the start, then after each commit.
    pub states: Vec<State>,
    /// `commits[n]` led from `states[n]` to `states[n + 1]`.
    pub commits: Vec<Vec<TableMutation>>,
    /// What the engine is told too, and how often that was that anything may
    /// have changed: whoever follows the feed had to start over.
    pub changes: broadcast::Receiver<ReadModelChange>,
    pub starts: usize,
    pub views: Vec<View<'a>>,
    pub frames: StreamMap<usize, Frames>,
    /// To whom each token in a frame was sent. What an answer says is
    /// compared with the subscriber's own query, tokens included; this is about
    /// what a query does not have, such as the replay.
    pub tokens: HashMap<String, Option<usize>>,
    pub coverage: Coverage,
}

impl Live<'_> {
    /// Start `index`'s live query, in place of any it had, from `place`.
    pub fn subscribe(&mut self, index: usize, place: Option<Place>) {
        let view = &mut self.views[index];
        view.last = None;
        view.next = self.states.len() - 1;
        view.frames = 0;
        view.shown = None;
        view.resumed.clone_from(&place);
        let mut request = json!({ "query": format!("subscription {}", view.document) });
        if view.differences {
            request["extensions"]["distributed"]["differences"] = json!(true);
        }
        if let Some(place) = place {
            request["extensions"]["distributed"]["resume"] = json!({ "cursors": place.cursors });
        }
        let mut stream = (self.operate)(&view.session, view.person, request);
        let pace = view.pace;
        let (frames, received) = mpsc::unbounded_channel();
        // Its own task, as a transport has: a live query runs its reads inside
        // its stream, so one left unpolled would keep a database connection.
        tokio::spawn(async move {
            loop {
                let frame = tokio::select! {
                    frame = stream.next() => frame,
                    _ = frames.closed() => return,
                };
                let ended = frame.is_none();
                if frames.send(frame).is_err() || ended {
                    return;
                }
                tokio::time::sleep(pace).await;
            }
        });
        self.frames.insert(index, received.into());
    }

    /// Have somebody open anew from a place of a frame: mostly one of its own,
    /// else anybody's.
    pub fn come_back(&mut self, rng: &mut Rng) {
        // Only one whom no row policy restricts has a position to replay from.
        let replays = |index: &usize| {
            let first = self.views[*index].places.first();
            first.is_some_and(|place| place.position.is_some())
        };
        let replaying: Vec<usize> = (0..self.views.len()).filter(replays).collect();
        let index = match replaying.is_empty() || rng.chance(25) {
            true => rng.below(self.views.len()),
            false => *rng.pick(&replaying),
        };
        let whose = match rng.chance(60) {
            true => index,
            false => rng.below(self.views.len()),
        };
        if self.views[whose].places.is_empty() {
            return;
        }
        let place = rng.pick(&self.views[whose].places).clone();
        let own = self.views[index].places.first();
        let own = own.is_some_and(|own| own.scopes == place.scopes);
        self.coverage.refused += usize::from(!own);
        self.subscribe(index, Some(place));
    }

    pub async fn commit(&mut self, db: &Db, mutations: Vec<TableMutation>) {
        let before = self.states.last().expect("a state");
        let after = write(db, &mut self.projector, before, &mutations).await;
        for view in &self.views {
            let (viewer, table) = (&view.viewer, view.read.table);
            let (was, is) = (before.visible(viewer, table), after.visible(viewer, table));
            self.coverage.hidden += lost(&was, &is, &after.tables[table].rows);
            self.coverage.revealed += lost(&is, &was, &before.tables[table].rows);
        }
        self.states.push(after);
        self.commits.push(mutations);
        self.ask().await;
        for view in &self.views {
            self.check_denied_commit(view);
        }
    }

    /// Ask every subscriber's question once, about the newest state.
    pub async fn ask(&mut self) {
        let state = self.states.last().expect("a state");
        for view in &mut self.views {
            let request = json!({ "query": format!("query {}", view.document) });
            let mut response = (self.operate)(&view.session, view.person, request);
            let response = within(&format!("the query {}", view.document), response.next()).await;
            let response = response.expect("a query is answered");
            let (answer, _) = Answer::of(response).unwrap_or_else(|errors| {
                panic!(
                    "the one-shot query failed: {errors}\n{}",
                    describe(view, &self.commits)
                )
            });
            assert!(
                state.permits(&view.viewer, view.read, &answer.data),
                "the one-shot query shows what the model does not permit: {}\n{}",
                answer.data,
                describe(view, &self.commits)
            );
            view.answers.push(answer);
        }
    }

    /// The last commit, if it wrote only rows this role may not see, and the
    /// data it does see is as before, must be unnoticeable in the evidence.
    fn check_denied_commit(&self, view: &View) {
        let ([.., before, after], [.., was, is]) = (&self.states[..], &view.answers[..]) else {
            unreachable!("a commit was just added");
        };
        let viewer = &view.viewer;
        let mut writes = self.commits.last().into_iter().flatten();
        let seen = writes.any(|write| before.sees(viewer, write) || after.sees(viewer, write));
        assert!(
            seen || viewer.sees_everything() || was.data != is.data || was == is,
            "a commit to rows the role may not see changed the evidence\n{}",
            describe(view, &self.commits)
        );
    }

    /// Take frames for `duration`.
    pub async fn listen(&mut self, duration: Duration) {
        let end = Instant::now() + duration;
        while let Ok(Some((index, frame))) = timeout_at(end, self.frames.next()).await {
            self.accept(index, frame);
        }
    }

    /// Take frames until each subscriber has caught up.
    pub async fn settle(&mut self) {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        while let Some(behind) = self.views.iter().position(|view| !view.caught_up()) {
            match timeout_at(deadline, self.frames.next()).await {
                Ok(Some((index, frame))) => self.accept(index, frame),
                _ => panic!(
                    "subscriber {behind} did not catch up in {SETTLE_TIMEOUT:?}\n{}",
                    describe(&self.views[behind], &self.commits)
                ),
            }
        }
    }

    /// Count the subscribers that got nothing since they had `frames` frames,
    /// though a commit since `commits` wrote their read's root table.
    pub fn count_silences(&mut self, commits: usize, frames: &[usize]) {
        for (view, frames) in self.views.iter().zip(frames) {
            let mut writes = self.commits[commits..].iter().flatten();
            let wrote_root = writes.any(|write| self.states[0].target(write).0 == view.read.table);
            self.coverage.silences += usize::from(wrote_root && view.frames == *frames);
        }
    }

    /// Check one frame: the answer at a later commit than the last frame's,
    /// permitted there, and news.
    fn accept(&mut self, index: usize, frame: Option<Json>) {
        while let Ok(change) = self.changes.try_recv() {
            self.starts += usize::from(change.is_empty());
        }
        let view = &self.views[index];
        let fail = |why: &str| -> ! {
            panic!(
                "subscriber {index} {why}\n{}",
                describe(view, &self.commits)
            )
        };
        let Some(frame) = frame else {
            fail("was dropped: its live query ended");
        };
        let shown = match follow(view.shown.as_ref(), frame.clone()) {
            Some(shown) => shown,
            None => fail(&format!(
                "got a frame that does not follow its last: {frame}"
            )),
        };
        let protocol = &frame["extensions"]["distributed"];
        if view.differences && protocol.is_object() {
            // A number that anything else counts in would tell of what the
            // role may not see.
            let number = &shown["extensions"]["distributed"]["live"]["frame"];
            if *number != view.frames + 1 {
                fail(&format!("got frame {number} after {} frames", view.frames));
            }
        } else if frame != shown
            || shown
                .pointer("/extensions/distributed/live/frame")
                .is_some()
        {
            fail(&format!("did not ask for differences and got {frame}"));
        }
        let difference = protocol.get("difference");
        if let Some(difference) = difference {
            let root = |frame: &'_ Json| only_key(&frame["data"], &view.read.key()).cloned();
            let was = view.shown.as_ref().and_then(root);
            let is = root(&shown).unwrap_or_default();
            let change = difference.get("change");
            if !frame["data"].is_null()
                || change.is_some_and(|change| !only_news(change, was.as_ref(), &is))
            {
                fail(&format!("got more than what changed: {frame} for {is}"));
            }
        }
        let mut tokens = Vec::new();
        tokens_of(&shown, &mut tokens);
        let person = view.person;
        let whose = |token: &&String| self.tokens.get(*token).is_some_and(|had| *had != person);
        if let Some(token) = tokens.iter().find(whose) {
            fail(&format!("got a token of {:?}: {token}", self.tokens[token]));
        }
        let place = Place::of(&shown);
        self.coverage.replays += self.check_replay(index, &shown, place.as_ref());
        let (answer, replay) = match Answer::of(shown.clone()) {
            Ok(answer) => answer,
            Err(errors) => fail(&format!("got an error: {errors}")),
        };
        if !replay.is_empty() && !view.viewer.sees_everything() {
            fail(&format!("was told of commits it may not see: {replay:?}"));
        }
        let last = view.last.map(|last| &view.answers[last]);
        if last == Some(&answer) {
            fail(&format!("got the same answer again: {answer}"));
        }
        // Only the position may be new, and the commit that moved it may be to
        // another table: the signal behind the frame can be an older commit's,
        // which an earlier frame already showed. But each frame takes a signal,
        // and there is one for each commit to the read's tables, the seed's
        // first commit included, beside the frame every subscription opens with.
        // A start over is another, and so is what it tells of again.
        if last.is_some_and(|last| last.same_result(&answer)) {
            let writes = |commit: &&Vec<TableMutation>| {
                let mut commit = commit.iter();
                commit.any(|mutation| view.reads(&self.states[0], mutation))
            };
            let signals = 1 + self.commits.iter().filter(writes).count() + 2 * self.starts;
            if view.frames > signals {
                fail(&format!(
                    "got a frame no commit to its tables explains: {answer}"
                ));
            }
        }

        let permitted = |state: &State| state.permits(&view.viewer, view.read, &answer.data);
        let later = view.next..self.states.len();
        let Some(at) = later.clone().find(|n| view.answers[*n] == answer) else {
            if self.states[later].iter().any(permitted) {
                fail(&format!("got a frame that is no commit's answer: {answer}"));
            }
            fail(&format!("got what its role may not see: {answer}"));
        };
        if !permitted(&self.states[at]) {
            fail(&format!("got what its role may not see: {answer}"));
        }
        self.coverage.frames += 1;
        self.coverage.differences += usize::from(difference.is_some());
        self.coverage.evidence_only +=
            usize::from(last.is_some_and(|last| last.data == answer.data));

        self.tokens
            .extend(tokens.into_iter().map(|token| (token, person)));
        let view = &mut self.views[index];
        view.places.extend(place);
        view.last = Some(at);
        view.shown = Some(shown);
        view.next = at + 1;
        view.frames += 1;
    }
}

impl Live<'_> {
    /// `frame`, which is at `place`, tells its subscriber of exactly the commits
    /// since the one before it, or since where the subscription resumed. One who
    /// presents what is no place of its own is told to start over. Returns 1
    /// for a first frame that replays.
    fn check_replay(&self, index: usize, frame: &Json, place: Option<&Place>) -> usize {
        let view = &self.views[index];
        let Some(place) = place else { return 0 };
        let protocol = &frame["extensions"]["distributed"];
        let mut told: Vec<&str> = protocol["snapshot"]["observations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|told| told["causationId"].as_str())
            .collect();
        told.dedup();
        let reset = protocol["live"]["reset"] == true;
        let before = match &view.shown {
            Some(shown) => position(&shown["extensions"]["distributed"]["snapshot"]["indexes"]),
            None => view.resumed.as_ref().and_then(|from| from.position),
        };
        let own = |from: &Place| from.scopes == place.scopes;
        let refused = view.shown.is_none() && !view.resumed.as_ref().is_none_or(own);
        let mut missed = Vec::new();
        if let (Some(before), Some(now), false) = (before, place.position, refused) {
            for (n, answer) in view.answers.iter().enumerate() {
                let at = position(&answer.position).expect("a position in every answer");
                let known = n > 0 && position(&view.answers[n - 1].position) == Some(at);
                if before < at && at <= now && !known {
                    missed.push(format!("commit-{}", n + 1));
                }
            }
        }
        // Who has no position is told nothing, whatever it presents.
        let start_over = refused && place.position.is_some();
        assert!(
            told == missed && reset == start_over || place.position.is_none() && told.is_empty(),
            "subscriber {index} resumed from {:?} and was told of {told:?}, reset {reset}, \
             instead of {missed:?}, reset {start_over}\n{}",
            view.resumed,
            describe(view, &self.commits)
        );
        usize::from(view.shown.is_none() && !missed.is_empty())
    }
}

/// Every token in `frame`: each is good for one person alone.
fn tokens_of(frame: &Json, tokens: &mut Vec<String>) {
    match frame {
        Json::Object(fields) => {
            for (name, value) in fields {
                match (name.as_str(), value) {
                    ("cacheScope" | "scopeToken" | "token", Json::String(token)) => {
                        tokens.push(token.clone());
                    }
                    _ => tokens_of(value, tokens),
                }
            }
        }
        Json::Array(items) => items.iter().for_each(|item| tokens_of(item, tokens)),
        _ => {}
    }
}

/// Whether `change`, as it was sent, says nothing but how `is` differs from
/// `was` (`None`: from having no such item). The rows and columns of `is` are
/// checked with the frame it makes, so then `change` has none that the role
/// may not see. This reads the wire form itself: the engine's own reader skips
/// a member it does not know.
fn only_news(change: &Json, was: Option<&Json>, is: &Json) -> bool {
    let has_only = |members: &[&str]| {
        let sent = change.as_object();
        sent.is_some_and(|sent| sent.keys().all(|key| members.contains(&key.as_str())))
    };
    if let Some(value) = change.get("value") {
        // The same value is sent for the new evidence of a row in it.
        let news = was != Some(value) || change.get("records").is_some();
        return has_only(&["value", "records"]) && value == is && news;
    }
    let Some(was) = was else { return false };
    if let Some(Json::Object(fields)) = change.get("fields") {
        let mut both = fields
            .iter()
            .map(|(key, change)| (change, was.get(key), is.get(key)));
        return has_only(&["fields", "revision"])
            && (change.get("revision").is_some() || !fields.is_empty())
            && both.all(|(change, was, is)| {
                was.is_some() && is.is_some_and(|is| only_news(change, was, is))
            });
    }
    let (Some(items), Some(is)) = (change["items"].as_array(), is.as_array()) else {
        return false;
    };
    let mut next = is.iter();
    let mut news = |item: &Json| match item.as_array().map(Vec::as_slice) {
        Some([_, Json::Number(count)]) => {
            (0..count.as_u64().unwrap()).all(|_| next.next().is_some())
        }
        Some([place, change]) => {
            let was = was.get(place.as_u64().unwrap() as usize);
            was.is_some() && next.next().is_some_and(|is| only_news(change, was, is))
        }
        Some(_) => false,
        None => next.next().is_some_and(|is| only_news(item, None, is)),
    };
    has_only(&["items"]) && items.iter().all(&mut news) && next.next().is_none()
}

/// How many of the rows `was` are missing from `is` though they still exist.
fn lost(was: &[&RowValues], is: &[&RowValues], existing: &[RowValues]) -> usize {
    let id = |row: &RowValues| row.get("id").cloned();
    was.iter()
        .filter(|row| existing.iter().any(|other| id(other) == id(row)))
        .filter(|row| !is.iter().any(|other| id(other) == id(row)))
        .count()
}

/// Commit `mutations` to the database, and return the rows after them.
pub async fn write(
    db: &Db,
    projector: &mut Option<Projector>,
    before: &State,
    mutations: &[TableMutation],
) -> State {
    let mut after = before.clone();
    for mutation in mutations {
        after.apply(mutation);
    }
    let commit = async {
        match projector {
            Some(projector) => {
                let changes = mutations.iter().map(|mutation| after.change(mutation));
                projector.commit(db, changes.collect()).await;
            }
            None => {
                let plan = TableWritePlan::new(mutations.to_vec());
                with_repository!(db, repository => repository.commit_write_plan(plan).await)
                    .expect("a generated commit is valid");
            }
        }
    };
    within(&format!("the commit of {}", changes(mutations)), commit).await;
    after
}

/// Who the subscriber is, and what happened since its last frame.
fn describe(view: &View, commits: &[Vec<TableMutation>]) -> String {
    let from = view.last.unwrap_or(view.next);
    let grants = view.viewer.grants.iter().enumerate();
    let grants: Vec<String> = grants
        .map(|(table, grant)| format!("  t{table}: {grant:?}"))
        .collect();
    let mut history: Vec<String> = Vec::new();
    for (at, answer) in view.answers.iter().enumerate().skip(from) {
        if at > from {
            history.push(format!("  commit {}", changes(&commits[at - 1])));
        }
        history.push(format!("  answer {answer}"));
    }
    format!(
        "document: {}\nclaims: {:?}\ngrants:\n{}\nfrom its last frame, or its start:\n{}",
        view.document,
        view.viewer.claims,
        grants.join("\n"),
        history.join("\n")
    )
}

fn changes(commit: &[TableMutation]) -> String {
    let changes: Vec<String> = commit.iter().map(change).collect();
    changes.join("; ")
}

fn change(mutation: &TableMutation) -> String {
    let table = mutation.table_name();
    match mutation {
        TableMutation::UpsertRow(write) => format!("{table} {:?} {:?}", write.mode, write.values),
        TableMutation::PatchRow(write) => {
            format!("{table} patch {:?} {:?}", write.key, write.patch)
        }
        TableMutation::DeleteRow(write) => format!("{table} delete {:?}", write.key),
    }
}
