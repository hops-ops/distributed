//! A user who aims. They learn when their reads execute from the frames of their
//! own commits: each statement has ticks of its own, one every 102 ms, and a
//! change that waits is shown after one. Then they commit just where a commit
//! denied to them would show.
//!
//! - `many`: one change of their own, and `reads` reads of different SQL, whose
//!   ticks therefore lie all over the 102 ms, so that one of them always has a
//!   tick just there. One read more, the herald, answers the change at once: no
//!   other shows the change before it does by more than chance, but in an
//!   execution that something else caused. For the case `paper` the reads are
//!   those of [`crate::stage::shapes`], for `crowded` and `nested` their own.
//! - `edge`: their own change right around a tick of one read. An execution that a
//!   denied commit caused shows what is committed just after the tick.
//! - `dear`: a read that takes long, and a change that it answers at once. An
//!   execution that a denied commit caused holds that up.
//! - `yoke`: reads of the same SQL, which therefore have the same ticks. One
//!   shows a single row of the user's own; `reads` others show every row but that
//!   one and take long. A change to the one row is answered at a tick, and late
//!   when a denied commit woke the others for the same tick.
//! - `pending`: a new row that waits for its tick, and a commit to a hidden
//!   column of a row that the user sees while it waits.
//! - `weight`: a commit of `weight` rows denied by a comparison, each of which the
//!   engine holds against each of `reads` reads, and then a change that is
//!   answered at once, or a query. Beside it as many rows that nobody watches.
//! - `order`: two reads of the same SQL, which show one post each. A comment that
//!   they may not read comes below the one or the other, and then both posts get one
//!   that they may. Whose frame is first?
//! - `validates`: no clock and no live read. Somebody asks by the extension with
//!   which a gateway asks whether an answer that it keeps is current. Does what they
//!   are told change with a denied commit?
//! - `tells`: no clock. How often a denied commit made the read execute, for every
//!   case and for queries at the edge of each budget.

use crate::client::Failure;
use crate::stage::{
    bulk, busy, comment, crowded, elsewhere, essay_note, essays, ledger, ledger_note, line_note,
    load, nested, no_remark, remark, shapes, Case, Stage, AIMED, CASES, MASKED, SHORT,
};
use crate::timing::{case, Options};
use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
use serde_json::{json, Value};
use spec::Write;
use std::collections::BTreeMap;
use std::io::Write as _;

const SLOT: f64 = 102.0;
/// How far from each other the frames of one read's ticks come, mostly.
const SPREAD: f64 = 5.0;

/// When in a slot the frames come that answer a change at a tick.
#[derive(Default)]
struct Ticks(Vec<f64>);

impl Ticks {
    fn learn(&mut self, seen: f64) {
        self.0.push(seen.rem_euclid(SLOT));
    }

    /// The phase at which the earliest come: the start of the span that holds
    /// most of the last 60. A tick that comes late moves those after it.
    fn first(&self) -> f64 {
        let last = &self.0[self.0.len().saturating_sub(60)..];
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
        "weight" => weight(options, name, rng, out).await,
        "order" => order(options, name, rng, out).await,
        "validates" => validates(options, name, rng, out).await,
        "tells" => tells(options, name, rng, out).await,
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
        let aim = rng.gen_range(-6.0..14.0);
        let start = ticks.next(stage.now() + 230.0);
        // After the tick before this one.
        stage.sleep_until(start - rng.gen_range(40.0..80.0)).await;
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

/// The same page by other SQL: more and more conditions that always hold.
fn variant(watches: &str, number: usize) -> String {
    let always = match watches.contains("{ id ") {
        true => "{id: {_gt: 0}}",
        false => "{note: {_neq: \"none\"}}",
    };
    let always = vec![always; number].join(", ");
    match watches.split_once("where: {") {
        Some((before, rest)) => format!("{before}where: {{_and: [{always}], {rest}"),
        None => {
            let (table, rest) = watches.split_once('(').expect("arguments");
            format!("{table}(where: {{_and: [{always}]}}, {rest}")
        }
    }
}

/// The reads of the attack `many`.
fn swarm(case: &Case, reads: usize) -> Vec<String> {
    match case.name {
        "paper" => shapes(),
        // All of them past the budget of lists.
        "crowded" => (0..reads).map(|number| crowded(66 + number)).collect(),
        _ => (1..=reads).map(|n| variant(case.watches, n)).collect(),
    }
}

/// Cases in which a plain read of the same table answers a change at once.
const HERALDED: [&str; 7] = [
    "claimed", "paged", "paper", "asked", "crowded", "heap", "lengthy",
];

async fn many(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let case = case(&options.cases[0])?;
    let mut queries = swarm(case, options.reads);
    let reads = queries.len();
    let table = case.watches.split('(').next().expect("a table");
    let table = if case.name == "crowded" {
        "folder"
    } else {
        table
    };
    // Where no plain read does, the same commit changes another table as well.
    let heralded = HERALDED.contains(&case.name);
    queries.push(match heralded {
        true => format!(
            "{table}(limit: 50{}) {{ id note }}",
            match case.name {
                "heap" => ", where: {id: {_gt: 4104}}",
                _ => "",
            }
        ),
        false => "claimed(limit: 50) { id note }".into(),
    });
    let own = |rng: &mut StdRng, note: &str| -> Vec<Write> {
        let mut writes = vec![(case.own)(rng, note)];
        if !heralded {
            writes.push((CASES[0].own)(rng, note));
        }
        writes
    };
    let mut stage = Stage::open(options, name, &queries).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        // Whatever the last trial woke has had its tick.
        stage
            .sleep_until(stage.now() + rng.gen_range(options.quiet.0..=options.quiet.1))
            .await;
        let strays = stage.strays();
        let happened = match happening.as_str() {
            "denied" => {
                let write = (case.denied)(number, rng, &note);
                stage.commit_by(options.others_second, vec![write]).await?
            }
            "elsewhere" => {
                let write = elsewhere(rng, &note);
                stage.commit_by(options.others_second, vec![write]).await?
            }
            "busy" => {
                let write = busy(rng, &note);
                stage.commit_by(options.others_second, vec![write]).await?
            }
            // By plain SQL, which tells of the table alone.
            "announced" => stage.announce(table).await?,
            _ => [stage.now(); 2],
        };
        // Some reads have had their tick by then, and some are still to have it.
        let gap = rng.gen_range(options.gap.0..=options.gap.1);
        stage.sleep_until(happened[1] + gap).await;
        let between = stage.strays();
        let own = stage.commit_by(true, own(rng, &note)).await?;
        let mut seen = stage.seen_by_all(&note).await?;
        let herald = seen.pop();
        let line = json!({ "attack": "many", "case": case.name, "happening": happening,
            "gap": gap, "happened": happened, "own": own, "herald": herald, "seen": seen,
            "reads": reads, "strays": strays, "told": between, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    stage.close().await;
    Ok(())
}

async fn weight(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let case = case(&options.cases[0])?;
    let mut queries: Vec<String> = (1..=options.reads)
        .map(|number| variant(case.watches, number))
        .collect();
    queries.push("claimed(limit: 50) { id note }".into());
    let mut stage = Stage::open(options, name, &queries).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = happening(options, rng);
        stage
            .sleep_until(stage.now() + rng.gen_range(options.quiet.0..=options.quiet.1))
            .await;
        let strays = stage.strays();
        // By the other process, as somebody else's work would be.
        let table = if happening == "denied" {
            case.name
        } else {
            "spare"
        };
        let happened = match happening.as_str() {
            "nothing" => [stage.now(); 2],
            _ => {
                stage
                    .commit_by(true, bulk(table, options.weight, &note))
                    .await?
            }
        };
        let gap = rng.gen_range(0.0..40.0);
        stage.sleep_until(happened[1] + gap).await;
        let probe = *["frame", "query"].choose(rng).expect("two");
        let (own, seen) = match probe {
            "frame" => {
                let own = stage.commit((CASES[0].own)(rng, &note)).await?;
                (own, stage.seen(&note).await?.0)
            }
            _ => {
                let [began, ended] = stage.query("claimed(limit: 50) { id note }").await?;
                ([began; 2], ended)
            }
        };
        let line = json!({ "attack": "weight", "case": case.name, "happening": happening,
            "probe": probe, "gap": gap, "happened": happened, "own": own, "seen": seen,
            "rows": options.weight, "told": strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    stage.close().await;
    Ok(())
}

async fn order(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let post = |id: i64| {
        format!(
            "post(where: {{id: {{_eq: {id}}}}}) {{ id note \
                comments(order_by: [{{id: asc}}], limit: 50) {{ id label note }} }}"
        )
    };
    let mut stage = Stage::open(options, name, &[post(1), post(2)]).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        let happening = *["first", "second", "elsewhere"].choose(rng).expect("three");
        stage
            .sleep_until(stage.now() + rng.gen_range(options.quiet.0..=options.quiet.1))
            .await;
        let strays = stage.strays();
        let denied = rng.gen_range(100..130);
        let happened = match happening {
            "first" => stage.commit(comment(denied, 1, "shut", &note)).await?,
            "second" => stage.commit(comment(denied, 2, "shut", &note)).await?,
            _ => stage.commit(elsewhere(rng, &note)).await?,
        };
        let gap = rng.gen_range(0.0..60.0);
        stage.sleep_until(happened[1] + gap).await;
        let both = [1, 2].map(|id| comment(id, id, "open", &note));
        let own = stage.commit_by(true, both.to_vec()).await?;
        let seen = stage.seen_by_all(&note).await?;
        let line = json!({ "attack": "order", "happening": happening, "gap": gap,
            "happened": happened, "own": own, "seen": seen, "told": strays, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    stage.close().await;
    Ok(())
}

async fn validates(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    for case in options.cases.iter().map(|name| case(name)) {
        let case = case?;
        let name = format!("{name}x{}", case.name);
        let mut stage = Stage::open(options, &name, &[case.watches.to_owned()]).await?;
        let (mut counted, mut told) = (BTreeMap::new(), String::new());
        for number in 0..options.trials {
            let note = format!("n{number}");
            let happening = happening(options, rng);
            let before = stage.validate(case.watches).await?;
            match happening.as_str() {
                "denied" => stage.commit((case.denied)(number, rng, &note)).await?,
                "elsewhere" => stage.commit(elsewhere(rng, &note)).await?,
                _ => [0.0; 2],
            };
            let after = stage.validate(case.watches).await?;
            let count = counted.entry(happening).or_insert([0, 0]);
            count[0] += usize::from(before != after);
            count[1] += 1;
            told = after;
        }
        let line = json!({ "attack": "validates", "case": case.name, "changed": counted,
            "last": told });
        println!("{}", line.to_string().chars().take(900).collect::<String>());
        writeln!(out, "{line}")?;
        stage.close().await;
        crate::system::drop_database(options.dialect, &options.container, &name).await;
    }
    Ok(())
}

/// For each query: how many of `trials` denied commits, and of as many that the
/// user sees, made it execute. The application must count its statements.
async fn tells(
    options: &Options,
    name: &str,
    rng: &mut StdRng,
    mut out: Out,
) -> Result<(), Failure> {
    let of = |name: &str| -> Result<&'static Case, Failure> { case(name) };
    let mut plan: Vec<(String, String, &Case)> = Vec::new();
    for case in CASES.iter().chain(AIMED) {
        if case.name != "crowded" {
            plan.push((case.name.into(), case.watches.into(), case));
        }
    }
    for (number, query) in shapes().into_iter().enumerate() {
        plan.push((format!("paper, shape {number}"), query, of("paper")?));
    }
    for lists in [20, 40, 60, 61, 62, 63, 64, 65, 66] {
        plan.push((
            format!("{lists} conditions"),
            crowded(lists),
            of("crowded")?,
        ));
    }
    for lists in [4, 8, 12, 13, 14, 15, 16, 20] {
        plan.push((
            format!("{lists} nested counts"),
            nested(lists),
            of("nested")?,
        ));
    }
    // The rows that are passed over and those that are shown count together.
    for (offset, limit) in [
        (1_000, 50),
        (4_000, 50),
        (4_046, 50),
        (4_047, 50),
        (4_090, 6),
        (4_090, 7),
        (4_095, 1),
        (4_096, 1),
        (4_097, 1),
    ] {
        let watches = of("heap")?.watches.replace("50", &limit.to_string());
        let query = watches.replace("4100", &offset.to_string());
        plan.push((
            format!("offset {offset}, limit {limit}"),
            query,
            of("heap")?,
        ));
    }
    if let [only] = &options.cases[..] {
        plan.retain(|(label, ..)| label.contains(only));
    }
    for (number, (label, query, case)) in plan.into_iter().enumerate() {
        let name = format!("{name}x{number}");
        let counted = tell(options, &name, &query, case, rng).await;
        crate::system::drop_database(options.dialect, &options.container, &name).await;
        let line = match counted {
            Ok(counted) => json!({ "attack": "tells", "case": label, "trials": options.trials,
                "denied": counted[0], "own": counted[1], "elsewhere": counted[2],
                "frames": counted[3], "announced": counted[4], "query": query }),
            Err(error) => json!({ "attack": "tells", "case": label, "error": error.to_string(),
                "query": query }),
        };
        println!("{}", line.to_string().chars().take(300).collect::<String>());
        writeln!(out, "{line}")?;
        out.flush()?;
    }
    Ok(())
}

async fn tell(
    options: &Options,
    name: &str,
    query: &str,
    case: &Case,
    rng: &mut StdRng,
) -> Result<[usize; 5], Failure> {
    let mut stage = Stage::open(options, name, &[query.to_owned()]).await?;
    let mut counted = [0; 5];
    stage.executed(300.0).await?;
    for number in 0..options.trials {
        let note = format!("n{number}");
        stage.strays();
        stage
            .commit_by(true, vec![(case.denied)(number, rng, &note)])
            .await?;
        counted[0] += usize::from(stage.executed(260.0).await? > 0);
        counted[3] += stage.strays();
        stage.commit_by(true, vec![(case.own)(rng, &note)]).await?;
        counted[1] += usize::from(stage.executed(260.0).await? > 0);
        stage
            .announce(query.split('(').next().expect("a table"))
            .await?;
        counted[4] += usize::from(stage.executed(260.0).await? > 0);
        // What nobody of these watches, so that what is counted is the read.
        stage.commit_by(true, bulk("spare", 1, &note)).await?;
        counted[2] += usize::from(stage.executed(260.0).await? > 0);
    }
    stage.close().await;
    Ok(counted)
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
