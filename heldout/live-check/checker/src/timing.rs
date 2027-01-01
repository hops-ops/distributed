//! Can a user tell from the time that something changed which they may not
//! see? One trial: quiet, then one of three things happens (nothing; a commit
//! to a table that the user has no grant on; a commit that the case denies
//! them), then after a short delay a probe is timed: either a commit that the
//! user does see, until its frame arrives, or a query of theirs over HTTP. What
//! happens, the probe, the case and the delay are drawn at random for each
//! trial. Each trial is one JSON line; `timing.py` does the statistics.
//!
//! [`crate::attack`] has the trials of a user who aims.

use crate::attack;
use crate::client::Failure;
use crate::stage::{elsewhere, load, Case, Stage, CASES};
use crate::system::drop_database;
use crate::world::Dialect;
use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
use serde_json::json;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;

pub struct Options {
    pub seed: u64,
    pub dialect: Dialect,
    pub container: String,
    /// The application of one of the versions.
    pub binary: String,
    pub folder: PathBuf,
    /// Trials of each case, happening, probe and delay; or of an attack.
    pub trials: usize,
    pub cases: Vec<String>,
    pub happenings: Vec<String>,
    pub probes: Vec<String>,
    /// Milliseconds between what happens and the probe.
    pub delays: Vec<u64>,
    /// How long nothing happens before a trial, in milliseconds.
    pub quiet: (f64, f64),
    /// Put a native gateway between the watched user and the application.
    pub gateway: bool,
    /// Whether another user watches the same tables and may see every row.
    pub kept: bool,
    /// Whether an attacker's own commits come from a second process.
    pub second: bool,
    pub attack: Option<String>,
    /// How many patterns an attacker's dear read has, or how many reads.
    pub weight: usize,
    /// The bytes of each text that the dear read looks through.
    pub body: usize,
}

pub async fn run(options: &Options) -> Result<(), Failure> {
    let _ = std::fs::remove_dir_all(&options.folder);
    std::fs::create_dir_all(&options.folder)?;
    let name = format!("t{}", options.seed);
    let done = match &options.attack {
        Some(attack) => attack::run(options, &name, attack).await,
        None => trials(options, &name).await,
    };
    drop_database(options.dialect, &options.container, &name).await;
    done
}

pub fn case(name: &str) -> Result<&'static Case, Failure> {
    let known = CASES.iter().find(|case| case.name == name);
    known.ok_or_else(|| format!("no case `{name}`").into())
}

async fn trials(options: &Options, name: &str) -> Result<(), Failure> {
    let mut rng = StdRng::seed_from_u64(options.seed);
    let cases: Result<Vec<_>, _> = options.cases.iter().map(|name| case(name)).collect();
    let cases = cases?;
    let mut queries: Vec<String> = cases.iter().map(|case| case.watches.to_owned()).collect();
    queries.sort();
    queries.dedup();
    let mut stage = Stage::open(options, name, &queries).await?;
    let mut plan = Vec::new();
    for case in &cases {
        for happening in &options.happenings {
            for probe in &options.probes {
                for delay in &options.delays {
                    let trial = (*case, happening.as_str(), probe.as_str(), *delay);
                    plan.extend(vec![trial; options.trials]);
                }
            }
        }
    }
    plan.shuffle(&mut rng);
    let file = options.folder.join("trials.jsonl");
    let mut out = std::io::BufWriter::new(std::fs::File::create(file)?);
    println!("{} trials into {}", plan.len(), options.folder.display());
    let mut denials = HashMap::new();
    for (number, (case, happening, probe, delay)) in plan.into_iter().enumerate() {
        let note = format!("n{number}");
        let quiet = rng.gen_range(options.quiet.0..=options.quiet.1);
        stage.sleep_until(stage.now() + quiet).await;
        let strays = stage.strays();
        let happened = match happening {
            "denied" => {
                let count = denials.entry(case.name).or_insert(0);
                *count += 1;
                Some((case.denied)(*count - 1, &mut rng, &note))
            }
            "elsewhere" => Some(elsewhere(&mut rng, &note)),
            _ => None,
        };
        let happened = match happened {
            Some(write) => stage.commit(write).await?,
            None => [stage.now(); 2],
        };
        stage.sleep_until(happened[1] + delay as f64).await;
        // A frame that only the denied commit can have caused.
        let mut told = stage.strays();
        let (own, seen) = if probe == "query" {
            let [began, ended] = stage.query(case.watches).await?;
            ([began, began], ended)
        } else {
            let own = stage.commit((case.own)(&mut rng, &note)).await?;
            let (seen, before) = stage.seen(&note).await?;
            told += before;
            (own, seen)
        };
        let line = json!({ "policy": case.name, "happening": happening, "probe": probe,
            "delay": delay, "us": ((seen - own[0]) * 1000.0) as u64, "strays": strays,
            "told": told, "happened": happened, "own": own, "seen": seen, "load": load() });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}
