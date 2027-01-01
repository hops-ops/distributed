//! A user who aims. They learn when their read executes from the frames of
//! their own commits: it does so at instants that come in the first 50 of every
//! 150 ms, and a frame follows one. Then they commit just where a commit denied
//! to them would show.
//!
//! - `edge`: their own change right around a tick. An execution that a denied
//!   commit caused shows what is committed just after the tick.
//! - `many`: one change of their own, and `reads` reads of different SQL, each
//!   with ticks of its own in those 50 ms, so that one of them always has a tick
//!   just there. One read more, the herald, answers the change at once: no other can show the
//!   change before it does, but in an execution that something else caused.
//! - `dear`: a read that takes long, and a change that it answers at once. An
//!   execution that a denied commit caused holds that up.
//! - `yoke`: reads of the same SQL, which therefore have the same ticks. One
//!   shows a single row of the user's own; `reads` others show every row but that
//!   one and take long. A change to the one row is answered at a tick, and late
//!   when a denied commit woke the others for the same tick.
//! - `pending`: a new row that waits for its tick, and a commit to a hidden
//!   column of a row that the user sees while it waits.

use crate::client::Failure;
use crate::stage::{
    elsewhere, essay_note, essays, ledger, ledger_note, line_note, load, no_remark, remark, Stage,
    MASKED, SHORT,
};
use crate::timing::{case, Options};
use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
use serde_json::{json, Value};
use std::io::Write as _;

const SLOT: f64 = 150.0;
const SPREAD: f64 = 50.0;

/// When in a slot the frames come that answer a change at a tick.
#[derive(Default)]
struct Ticks(Vec<f64>);

impl Ticks {
    fn learn(&mut self, seen: f64) {
        self.0.push(seen.rem_euclid(SLOT));
    }

    /// The phase at which the earliest come: the start of the span that holds
    /// most of the last 400. Few are late, and none is early.
    fn first(&self) -> f64 {
        let last = &self.0[self.0.len().saturating_sub(400)..];
        let held = |start: f64| {
            let within = |phase: &&f64| (**phase - start).rem_euclid(SLOT) <= SPREAD + 2.0;
            last.iter().filter(within).count()
        };
        let starts = last.iter().map(|start| (held(*start), *start));
        starts
            .max_by(|a, b| a.partial_cmp(b).expect("numbers"))
            .map_or(0.0, |(_, start)| start)
    }

    /// The first slot that starts `after` or later.
    fn next(&self, after: f64) -> f64 {
        let first = self.first();
        first + SLOT * ((after - first) / SLOT).ceil()
    }
}

pub async fn run(options: &Options, name: &str, attack: &str) -> Result<(), Failure> {
    let mut rng = StdRng::seed_from_u64(options.seed);
    let file = options.folder.join("trials.jsonl");
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    println!(
        "{attack}: {} trials into {}",
        options.trials,
        options.folder.display()
    );
    let rng = &mut rng;
    match attack {
        "edge" => edge(options, name, rng, out).await,
        "many" => many(options, name, rng, out).await,
        "dear" => dear(options, name, rng, out).await,
        "yoke" => yoke(options, name, rng, out).await,
        "pending" => pending(options, name, rng, out).await,
        _ => Err(format!("no attack `{attack}`").into()),
    }
}

type Out = std::io::BufWriter<std::fs::File>;

fn happening(options: &Options, rng: &mut StdRng) -> String {
    options.happenings.choose(rng).expect("happenings").clone()
}

async fn edge(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let case = case(&options.cases[0])?;
    let mut stage = Stage::open(options, name, &[case.watches.to_owned()]).await?;
    let mut ticks = Ticks::default();
    for number in 0..60 {
        stage
            .sleep_until(stage.now() + rng.gen_range(0.0..SLOT))
            .await;
        let note = format!("learn{number}");
        stage.commit((case.own)(rng, &note)).await?;
        ticks.learn(stage.seen(&note).await?.0);
    }
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        let aim = rng.gen_range(-40.0..60.0);
        let start = ticks.next(stage.now() + 250.0);
        // Before any tick of this slot, and after all of the last one.
        stage.sleep_until(start - rng.gen_range(45.0..70.0)).await;
        let strays = stage.strays();
        let happened = match happening.as_str() {
            "denied" => stage.commit((case.denied)(number, rng, &note)).await?,
            "elsewhere" => stage.commit(elsewhere(rng, &note)).await?,
            _ => [stage.now(); 2],
        };
        stage.sleep_until(start + aim).await;
        let own = stage.commit_by(true, vec![(case.own)(rng, &note)]).await?;
        let (seen, told) = stage.seen(&note).await?;
        ticks.learn(seen);
        let line = json!({ "attack": "edge", "case": case.name, "happening": happening,
            "start": start, "happened": happened, "own": own, "seen": seen,
            "told": told + strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}

async fn many(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let case = case(&options.cases[0])?;
    // The same page by other SQL: more and more conditions that always hold.
    let (table, rest) = case.watches.split_once('(').expect("arguments");
    let queries: Vec<String> = (1..=options.reads)
        .map(|number| {
            let always = vec!["{id: {_gt: 0}}"; number].join(", ");
            format!("{table}(where: {{_and: [{always}]}}, {rest}")
        })
        .collect();
    let herald = format!("{table}(limit: 50) {{ id note }}");
    let queries: Vec<String> = queries.into_iter().chain([herald]).collect();
    let mut stage = Stage::open(options, name, &queries).await?;
    let mut ticks = Ticks::default();
    for number in 0..20 {
        let quiet = rng.gen_range(100.0..100.0 + SLOT);
        stage.sleep_until(stage.now() + quiet).await;
        let note = format!("learn{number}");
        stage.commit((case.own)(rng, &note)).await?;
        let seen = stage.seen_by_all(&note).await?;
        seen[..options.reads]
            .iter()
            .for_each(|seen| ticks.learn(*seen));
    }
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        // The ticks of all reads come in the same 50 ms of each slot.
        let aim = rng.gen_range(0.0..40.0);
        let start = ticks.next(stage.now() + 250.0);
        stage.sleep_until(start - rng.gen_range(45.0..70.0)).await;
        let strays = stage.strays();
        let happened = match happening.as_str() {
            "denied" => stage.commit((case.denied)(number, rng, &note)).await?,
            "elsewhere" => stage.commit(elsewhere(rng, &note)).await?,
            _ => [stage.now(); 2],
        };
        stage.sleep_until(start + aim).await;
        let own = stage.commit_by(true, vec![(case.own)(rng, &note)]).await?;
        let mut seen = stage.seen_by_all(&note).await?;
        let herald = seen.pop();
        seen.iter().for_each(|seen| ticks.learn(*seen));
        let line = json!({ "attack": "many", "case": case.name, "happening": happening,
            "start": start, "happened": happened, "own": own, "herald": herald, "seen": seen,
            "told": strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}

async fn dear(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let mut stage = Stage::open(options, name, &[ledger(options.weight)]).await?;
    let mut ticks = Ticks::default();
    let mut takes = Vec::new();
    for number in 0..120 {
        stage
            .sleep_until(stage.now() + rng.gen_range(50.0..50.0 + SLOT))
            .await;
        let note = format!("learn{number}");
        if number % 2 == 0 {
            stage.commit(ledger_note(rng, true, &note)).await?;
            ticks.learn(stage.seen(&note).await?.0);
        } else {
            let own = stage.commit(line_note(rng, &note)).await?;
            takes.push(stage.seen(&note).await?.0 - own[0]);
        }
    }
    takes.sort_by(f64::total_cmp);
    let takes = takes[takes.len() / 2];
    println!("the read takes {takes:.1} ms");
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        // From the first tick to the end of an execution that began at the last.
        let aim = rng.gen_range(-takes - 5.0..SPREAD);
        let start = ticks.next(stage.now() + 250.0 + takes);
        stage
            .sleep_until(start - takes - rng.gen_range(45.0..70.0))
            .await;
        let strays = stage.strays();
        let happened = match happening.as_str() {
            "denied" => stage.commit(ledger_note(rng, false, &note)).await?,
            "elsewhere" => stage.commit(elsewhere(rng, &note)).await?,
            _ => [stage.now(); 2],
        };
        stage.sleep_until(start + aim).await;
        let own = stage.commit(line_note(rng, &note)).await?;
        let (seen, told) = stage.seen(&note).await?;
        let line = json!({ "attack": "dear", "happening": happening, "takes": takes,
            "start": start, "happened": happened, "own": own, "seen": seen,
            "told": told + strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}

async fn yoke(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let others = (1..=options.reads as i64).map(|read| SHORT + 1..=1_000_000 + read);
    let ids = std::iter::once(SHORT..=SHORT).chain(others);
    let queries: Vec<String> = ids.map(|ids| essays(ids, options.weight)).collect();
    let mut stage = Stage::open(options, name, &queries).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        let quiet = rng.gen_range(options.quiet.0..=options.quiet.1);
        stage.sleep_until(stage.now() + quiet).await;
        let strays = stage.strays();
        let happened = match happening.as_str() {
            "denied" => stage.commit(essay_note(rng, false, &note)).await?,
            "elsewhere" => stage.commit(elsewhere(rng, &note)).await?,
            _ => [stage.now(); 2],
        };
        let gap = rng.gen_range(0.0..60.0);
        stage.sleep_until(happened[1] + gap).await;
        let own = stage.commit(essay_note(rng, true, &note)).await?;
        let (seen, told) = stage.seen(&note).await?;
        let line = json!({ "attack": "yoke", "happening": happening, "happened": happened,
            "own": own, "seen": seen, "told": told + strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}

async fn pending(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let hidden = case("hidden")?;
    let mut stage = Stage::open(options, name, &[MASKED.to_owned()]).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        stage
            .sleep_until(stage.now() + rng.gen_range(options.quiet.0..=options.quiet.1))
            .await;
        let strays = stage.strays();
        let new = 1000 + number as i64;
        let write = remark(new, rng.gen_range(1..7), "open", &note);
        let own = stage.commit_by(true, vec![write]).await?;
        let gap = rng.gen_range(5.0..120.0);
        // The frame may come before anything happens.
        let mut happened = Value::Null;
        let seen = tokio::select! {
            biased;
            seen = stage.seen(&note) => Some(seen?),
            () = tokio::time::sleep(std::time::Duration::from_secs_f64(gap / 1000.0)) => None,
        };
        let (seen, told) = match seen {
            Some(seen) => seen,
            None => {
                let other = rng.gen_range(100..130);
                let of = rng.gen_range(1..7);
                happened = match happening.as_str() {
                    "hidden" => json!(stage.commit((hidden.denied)(number, rng, &note)).await?),
                    "denied" => json!(stage.commit(remark(other, of, "shut", &note)).await?),
                    "elsewhere" => json!(stage.commit(elsewhere(rng, &note)).await?),
                    _ => json!([stage.now(), stage.now()]),
                };
                stage.seen(&note).await?
            }
        };
        stage.commit(no_remark(new)).await?;
        stage.any().await?;
        let line = json!({ "attack": "pending", "happening": happening, "happened": happened,
            "own": own, "seen": seen, "told": told + strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}
