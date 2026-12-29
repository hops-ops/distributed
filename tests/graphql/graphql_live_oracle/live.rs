//! One seed at work: commits on one side, frames checked on the other.
//!
//! Every check is about order, never about time. A frame is judged when it
//! comes, against the commits since the subscriber's last one, so a slow
//! machine delays a verdict and cannot change it.

use std::time::Duration;

use async_graphql::{Request, Response};
use common::graphql::Db;
use common::with_repository;
use distributed::graphql::GraphqlEngine;
use distributed::microsvc::Session;
use distributed::table::{RowValues, TableMutation, TableWritePlan};
use distributed::ReadModelWritePlanStore;
use futures_util::StreamExt;
use serde_json::{json, Value as Json};
use tokio::sync::mpsc;
use tokio::time::{timeout_at, Instant};
use tokio_stream::wrappers::UnboundedReceiverStream;
use tokio_stream::StreamMap;

use super::causal::Projector;
use super::model::{Selection, State, Viewer};
use super::{Coverage, SETTLE_TIMEOUT};

/// What a response says of one state of the database.
///
/// This is the seam for an engine that sends differences: make [`Answer::of`]
/// apply them to the subscriber's last answer, and every check still holds.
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
    pub fn of(response: Response) -> Result<(Self, Vec<Json>), String> {
        if !response.errors.is_empty() {
            return Err(format!("{:?}", response.errors));
        }
        let envelope = response.extensions.get("distributed").cloned();
        let envelope = envelope.unwrap_or_default().into_json();
        let mut snapshot = envelope.expect("an envelope is JSON")["snapshot"].take();
        let mut take = |field| match snapshot.get_mut(field) {
            Some(Json::Array(items)) => std::mem::take(items),
            _ => Vec::new(),
        };
        let mut replay = take("observations");
        let (shown, elsewhere): (Vec<_>, Vec<_>) = take("records")
            .into_iter()
            .partition(|record| record.get("path").is_some());
        replay.extend(elsewhere);
        let mut position = take("indexes");
        for index in &mut position {
            // A cursor names its operation, and the query is another one.
            index["resume"].take();
        }
        let answer = Self {
            data: response.data.into_json().expect("GraphQL data is JSON"),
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
    pub document: String,
    /// Taken after each frame before asking for the next: a slow client skips
    /// frames, and must still end at the newest answer.
    pub pace: Duration,
    /// The one-shot answer at each of [`Live::states`].
    pub answers: Vec<Answer>,
    /// Which of `answers` the last frame was; `None` before the first.
    pub last: Option<usize>,
    /// The first of `answers` that the next frame may be.
    pub next: usize,
    /// Whether the last frame carried a replay.
    pub replayed: bool,
    /// Frames since it subscribed.
    pub frames: usize,
}

impl View<'_> {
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
type Frames = UnboundedReceiverStream<Option<Response>>;

pub struct Live<'a> {
    pub db: &'a Db,
    pub projector: Option<Projector>,
    pub engine: GraphqlEngine,
    /// The rows at the start, then after each commit.
    pub states: Vec<State>,
    /// `commits[n]` led from `states[n]` to `states[n + 1]`.
    pub commits: Vec<Vec<TableMutation>>,
    pub views: Vec<View<'a>>,
    pub frames: StreamMap<usize, Frames>,
    pub coverage: Coverage,
}

impl Live<'_> {
    /// Start `index`'s live query, in place of any it had.
    pub fn subscribe(&mut self, index: usize) {
        let view = &mut self.views[index];
        view.last = None;
        view.next = self.states.len() - 1;
        view.replayed = false;
        view.frames = 0;
        let request = Request::new(format!("subscription {}", view.document));
        let mut stream = self.engine.execute_stream(&view.session, request);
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

    pub async fn commit(&mut self, mutations: Vec<TableMutation>) {
        let before = self.states.last().expect("a state");
        let after = write(self.db, &mut self.projector, before, &mutations).await;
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
            let request = Request::new(format!("query {}", view.document));
            let response = self.engine.execute(&view.session, request).await;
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
    fn accept(&mut self, index: usize, frame: Option<Response>) {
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
        let (answer, replay) = match Answer::of(frame) {
            Ok(answer) => answer,
            Err(errors) => fail(&format!("got an error: {errors}")),
        };
        if !replay.is_empty() && !view.viewer.sees_everything() {
            fail(&format!("was told of commits it may not see: {replay:?}"));
        }
        let last = view.last.map(|last| &view.answers[last]);
        // Known defect, `a_repeated_signal_is_silent`: the engine's hash gate
        // covers the replay, so running again with nothing to replay passes it.
        let replay_ended = view.replayed && replay.is_empty();
        if last == Some(&answer) && !replay_ended {
            fail(&format!("got the same answer again: {answer}"));
        }
        // Only the position may be new, and the commit that moved it may be to
        // another table: the signal behind the frame can be an older commit's,
        // which an earlier frame already showed. But each frame takes a signal,
        // and there is one for each commit to the read's tables, the seed's
        // first commit included, beside the frame every subscription opens with.
        if last.is_some_and(|last| last.same_result(&answer)) {
            let writes = |commit: &&Vec<TableMutation>| {
                let mut commit = commit.iter();
                commit.any(|mutation| view.reads(&self.states[0], mutation))
            };
            let signals = 1 + self.commits.iter().filter(writes).count();
            if view.frames > signals {
                fail(&format!(
                    "got a frame no commit to its tables explains: {answer}"
                ));
            }
        }

        let permitted = |state: &State| state.permits(&view.viewer, view.read, &answer.data);
        let from = view.next - usize::from(replay_ended);
        let later = from..self.states.len();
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
        self.coverage.evidence_only +=
            usize::from(last.is_some_and(|last| last.data == answer.data));

        let view = &mut self.views[index];
        view.last = Some(at);
        view.next = at + 1;
        view.replayed = !replay.is_empty();
        view.frames += 1;
    }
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
            let changes: Vec<String> = commits[at - 1].iter().map(change).collect();
            history.push(format!("  commit {}", changes.join("; ")));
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
