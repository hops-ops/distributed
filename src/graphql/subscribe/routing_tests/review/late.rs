//! Random reads, as in the checker above, when nothing comes at the moment it is
//! expected: the engine hears of commits late, in another order, several as one and
//! without all of their values; the database is asked whom they concern at any time
//! after that, answers later still, in another order, in part or not at all; and the
//! reads execute meanwhile, on a snapshot that is newer than when they began, and
//! open while a question is on its way.
//!
//! Whenever the engine has heard of everything and every read that it woke has
//! executed, each of them shows what a fresh execution does.
//!
//! ```text
//! REVIEW_FIRST=… REVIEW_SEEDS=2000 … routing_tests::review::late --nocapture
//! ```

use super::*;
use crate::graphql::live_engine::Ask;

/// What a read is at. Only what the engine wakes looks at what has changed.
enum At {
    Waits(oneshot::Receiver<()>),
    /// It is to execute for a change.
    Due,
    /// It has begun to, and its snapshot is yet to be taken.
    Begun,
    /// It was, and the engine is yet to know what it found.
    Ran(Json, Option<HeldRows>),
}

struct Late {
    live: Live,
    at: At,
}

/// A statement of the engine's.
struct Question {
    asks: Vec<Ask>,
    /// What the database said, once it did.
    said: Option<Vec<Json>>,
}

#[derive(Debug, Default)]
struct Told {
    reads: usize,
    held: usize,
    commits: usize,
    asked: usize,
    failed: usize,
    executed: usize,
    checked: usize,
    moved: usize,
}

impl Late {
    /// Look at what has changed since it began to execute, until something touches
    /// it or there is nothing left.
    fn look(&mut self, engine: &GraphqlEngine) {
        let hub = engine.change_hub();
        let interest = self.live.interest();
        loop {
            let next = lock(&hub.engine).next(self.live.changes.read);
            match next {
                Some(offer) if self.live.touched_by(&offer) => {
                    self.at = At::Due;
                    return;
                }
                Some(_) => continue,
                None => break,
            }
        }
        let (handle, woken) = oneshot::channel();
        let others = lock(&hub.engine).wait(self.live.changes.read, &interest, handle);
        wake(others);
        self.at = At::Waits(woken);
    }

    /// The next thing that it does. Returns whether there was any.
    async fn step(&mut self, engine: &GraphqlEngine, told: &mut Told) -> bool {
        match std::mem::replace(&mut self.at, At::Due) {
            At::Waits(mut woken) => match woken.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    self.at = At::Waits(woken);
                    return false;
                }
                _ => self.look(engine),
            },
            At::Due => {
                self.live.changes.skip();
                self.at = At::Begun;
            }
            At::Begun => {
                let (shows, held) = run(&engine.inner, &self.live.plan, &self.live.about).await;
                told.executed += 1;
                self.at = At::Ran(shows, held);
            }
            At::Ran(shows, held) => {
                told.moved += usize::from(shows != self.live.shows);
                (self.live.shows, self.live.held) = (shows, held);
                self.look(engine);
            }
        }
        true
    }
}

/// As a feed from another process may have it: some values are too long for it, a
/// rebuild names its tables only, and a follower that lost its place nothing.
fn heard_as(rng: &mut Rng, mut change: ReadModelChange) -> ReadModelChange {
    match rng.below(40) {
        0 => change.rows.clear(),
        1 => return ReadModelChange::default(),
        _ => {}
    }
    for row in change.rows.values_mut().flatten() {
        if let Some(values) = row.row.as_mut().filter(|_| rng.chance(15)) {
            let mut kept = RowValues::default();
            for (name, value) in values.iter() {
                if row.key.get(name).is_some() || rng.chance(60) {
                    kept.insert(name, value.clone());
                }
            }
            *values = kept;
        }
    }
    change
}

async fn check_seed<S>(
    seed: u64,
    store: S,
    pool: GraphqlPool,
    registry: impl AsyncFnOnce(&S, &TableSchemaRegistry),
    sqlite: bool,
) -> Told
where
    S: ReadModelWritePlanStore,
    S: ChangeSource,
{
    let rng = &mut Rng {
        state: seed,
        narrow: !seed.is_multiple_of(4),
    };
    let mut told = Told::default();
    let tables = schemas(rng);
    let mut log = format!("seed {seed}\n");
    let mut known = TableSchemaRegistry::new();
    for table in &tables {
        known.register_schema((*table).clone()).unwrap();
        log.push_str(&format!("{table:?}\n"));
    }
    registry(&store, &known).await;
    let mut published = store.changes().await;
    let engine = build(rng, &tables, pool, &mut log);
    let hub = engine.change_hub();
    let database = hub.database.clone().unwrap();
    for _ in 0..12 * tables.len() {
        let schema = *rng.pick(&tables);
        let values = random_row(rng, schema, sqlite);
        let plan = TableWritePlan::new(vec![TableMutation::UpsertRow(TableRowMutation {
            schema,
            key: key_of(schema, &values),
            values,
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Upsert,
        })]);
        let _ = store.commit_write_plan(plan).await;
    }
    while published.try_recv().is_ok() {}

    let mut lates: Vec<Late> = Vec::new();
    let mut unheard: Vec<ReadModelChange> = Vec::new();
    let mut questions: Vec<Question> = Vec::new();
    let mut story = String::new();
    for round in 0..260 {
        // Now and then all there is comes to an end.
        let ends = round % 65 == 64;
        loop {
            let calm = !lates
                .iter_mut()
                .any(|late| !matches!(&mut late.at, At::Waits(woken) if woken.is_empty()));
            if ends && unheard.is_empty() && questions.is_empty() && calm {
                break;
            }
            match rng.below(if ends { 7 } else { 10 }) {
                0 if !unheard.is_empty() => {
                    let first = match rng.chance(60) {
                        true => 0,
                        false => rng.below(unheard.len()),
                    };
                    let mut change = unheard.remove(first);
                    while !unheard.is_empty() && rng.chance(25) {
                        change = change.and(unheard.remove(0));
                    }
                    story.push_str(&format!("hears {change:?}\n"));
                    wake(lock(&hub.engine).publish(change));
                    let next = lock(&hub.engine).ask_now();
                    questions.extend(next.map(|asks| Question { asks, said: None }));
                }
                1 | 2 if !questions.is_empty() => {
                    let at = rng.below(questions.len());
                    if questions[at].said.is_none() && rng.chance(85) {
                        let said = database.answer(&questions[at].asks).await;
                        // It is not asked about more rows than it may be.
                        let all = questions[at].asks.len();
                        assert!(said.is_empty() || said.len() == all, "{log}");
                        story.push_str(&format!("the database says {said:?}\n"));
                        questions[at].said = Some(said);
                        told.asked += 1;
                        continue;
                    }
                    let Question { asks, said } = questions.remove(at);
                    told.failed += usize::from(said.is_none());
                    let mut said = said.unwrap_or_default();
                    if rng.chance(5) {
                        said.truncate(rng.below(said.len() + 1));
                    }
                    story.push_str(&format!(
                        "the engine knows {} of {}\n",
                        said.len(),
                        asks.len()
                    ));
                    wake(lock(&hub.engine).answer(&asks, &said));
                    let next = lock(&hub.engine).ask_on();
                    questions.extend(next.map(|asks| Question { asks, said: None }));
                }
                3..=6 if !lates.is_empty() => {
                    let of = rng.below(lates.len());
                    for next in of..of + 4 {
                        let of = next % lates.len();
                        lates[of].step(&engine, &mut told).await;
                    }
                }
                7 if lates.len() < 12 => {
                    let role = *rng.pick(&ROLES);
                    let mut session = session(role, "r0", 0);
                    let claims = claims(rng);
                    for (claim, value) in &claims {
                        session.set(*claim, value.clone());
                    }
                    let table = rng.below(tables.len());
                    let depth = rng.below(4);
                    let selection = SelectionNode {
                        args: arguments(rng, &tables, table, true),
                        ..node(
                            "root".into(),
                            &tables[table].table_name,
                            fields(rng, &tables, table, depth),
                        )
                    };
                    let about = format!("{role} {claims:?}\n{}", describe(&selection));
                    let model = &tables[table].model_name;
                    let kind = RootKind::Live;
                    let compiled =
                        compile_query(&engine.inner, &session, role, model, kind, &selection);
                    let plan = match compiled {
                        Ok(QueryPlan::Sql(plan)) => plan,
                        Err(CompileError::TooDeep) => break,
                        other => panic!("{:?}\n{about}\n{log}", other.err()),
                    };
                    told.reads += 1;
                    let live = Live {
                        plan,
                        changes: hub.changes(),
                        held: None,
                        shows: Json::Null,
                        about,
                    };
                    lates.push(Late { live, at: At::Due });
                }
                8 if lates.len() > 6 && rng.chance(20) => {
                    let gone = rng.below(lates.len());
                    lates.remove(gone);
                }
                _ if !ends => {
                    let mutations: Vec<_> = (0..1 + rng.below(4))
                        .map(|_| {
                            let schema = *rng.pick(&tables);
                            mutation(rng, schema, sqlite)
                        })
                        .collect();
                    let plan = TableWritePlan::new(mutations);
                    if store.commit_write_plan(plan).await.is_ok() {
                        let change = published.try_recv().expect("a commit is published");
                        story.push_str(&format!("commits {change:?}\n"));
                        unheard.push(heard_as(rng, change));
                        told.commits += 1;
                    }
                }
                _ => {}
            }
            if !ends {
                break;
            }
        }
        if !ends {
            continue;
        }
        for late in &lates {
            let live = &late.live;
            let (fresh, _) = run(&engine.inner, live.query(), &live.about).await;
            told.checked += 1;
            told.held += usize::from(live.held.is_some());
            assert!(
                live.shows == fresh,
                "MISSED\nread {}\nshows {}\nis    {fresh}\nsql {}\nbinds {:?}\nscans {:?}\nheld {:?}\n{story}\n{log}",
                live.about,
                live.shows,
                live.plan.sql,
                live.plan.binds,
                live.plan.routed.as_ref().map(|routed| &routed.rows),
                live.held,
            );
        }
        story.clear();
    }
    told
}

fn report(seen: &[Told]) {
    let mut total = Told::default();
    for told in seen {
        total.reads += told.reads;
        total.held += told.held;
        total.commits += told.commits;
        total.asked += told.asked;
        total.failed += told.failed;
        total.executed += told.executed;
        total.checked += told.checked;
        total.moved += told.moved;
    }
    println!("{} seeds: {total:?}", seen.len());
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn whatever_comes_late_random_reads_miss_no_commit() {
    let (mut seen, mut failed) = (Vec::new(), Vec::new());
    for seed in seeds(20) {
        let run = tokio::spawn(async move {
            let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
                .await
                .unwrap();
            let pool: GraphqlPool = store.pool().clone().into();
            let bootstrap = async |store: &crate::SqliteRepository, known: &TableSchemaRegistry| {
                store.bootstrap_table_schema_for_dev(known).await.unwrap();
            };
            check_seed(seed, store, pool, bootstrap, true).await
        });
        match run.await {
            Ok(told) => seen.push(told),
            Err(_) => failed.push(seed),
        }
        if seen.len() % 100 == 99 {
            report(&seen);
        }
    }
    report(&seen);
    assert!(failed.is_empty(), "seeds failed: {failed:?}");
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn whatever_comes_late_random_reads_miss_no_commit_on_postgres() {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let (mut seen, mut failed) = (Vec::new(), Vec::new());
    for seed in seeds(3) {
        let variable = "DISTRIBUTED_TEST_POSTGRES_URL";
        let schema = postgres_test_schema(variable, "Postgres row routing", "live_late");
        let Some((schema, url)) = schema.await else {
            return;
        };
        let run = tokio::spawn(async move {
            let store = crate::PostgresRepository::connect_and_migrate(&url)
                .await
                .unwrap();
            let pool: GraphqlPool = store.pool().clone().into();
            let bootstrap = async |store: &crate::PostgresRepository,
                                   known: &TableSchemaRegistry| {
                store.bootstrap_table_schema_for_dev(known).await.unwrap();
            };
            check_seed(seed, store, pool, bootstrap, false).await
        });
        match run.await {
            Ok(told) => seen.push(told),
            Err(_) => failed.push(seed),
        }
        drop(schema);
    }
    report(&seen);
    assert!(failed.is_empty(), "seeds failed: {failed:?}");
}
