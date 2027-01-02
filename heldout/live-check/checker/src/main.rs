//! The held-out check. See ../README.md.

mod attack;
mod client;
mod generate;
mod query;
mod run;
mod stage;
mod system;
mod timing;
mod wakes;
mod world;

use client::Failure;
use generate::Size;
use run::{Counts, Options};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use world::Dialect;

fn main() -> Result<(), Failure> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;
    runtime.block_on(start())
}

async fn start() -> Result<(), Failure> {
    let mut options: BTreeMap<String, String> = BTreeMap::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").ok_or("options are `--name value`")?;
        options.insert(
            name.to_owned(),
            args.next().ok_or("an option without a value")?,
        );
    }
    let get = |name: &str, default: &str| {
        options
            .get(name)
            .cloned()
            .unwrap_or_else(|| default.to_owned())
    };
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let first: u64 = match options.get("seed") {
        Some(seed) => seed.parse()?,
        None => clock.as_micros() as u64,
    };
    let seeds: u64 = get("seeds", "1").parse()?;
    let dialect = match get("database", "sqlite").as_str() {
        "postgres" => Dialect::Postgres,
        _ => Dialect::Sqlite,
    };
    let size = match get("size", "normal").as_str() {
        "tiny" => Size::Tiny,
        "large" => Size::Large,
        "slack" => Size::Slack,
        "todo" => Size::Todo,
        _ => Size::Normal,
    };
    let old = get("old", "");
    let folder = |name: &str| options.get(name).cloned();
    let runs = PathBuf::from(get("runs", "target/heldout-runs"));
    if let Some(trials) = options.get("timing") {
        let list = |name: &str, default: &str| -> Vec<String> {
            get(name, default).split(',').map(str::to_owned).collect()
        };
        let cases: Vec<&str> = stage::CASES.iter().map(|case| case.name).collect();
        let delays: Result<_, _> = list("delays", "0,10,40,110")
            .iter()
            .map(|delay| delay.parse())
            .collect();
        let quiet = list("rest", "160,310");
        let gap = list("gap", "0,90");
        let attack = options.get("attack").cloned();
        if attack.as_deref() == Some("tells") {
            // The application inherits it.
            std::env::set_var("SUBJECT_STATEMENTS", "yes");
        }
        let options = timing::Options {
            seed: first,
            dialect,
            container: get("container", ""),
            binary: match get("version", "new").as_str() {
                "old" => old,
                _ => get("new", ""),
            },
            folder: runs.join(format!("timing-{first}")),
            trials: trials.parse()?,
            cases: list("cases", &cases.join(",")),
            happenings: list("happenings", "nothing,elsewhere,denied"),
            probes: list("probes", "frame"),
            delays: delays?,
            quiet: (quiet[0].parse()?, quiet[quiet.len() - 1].parse()?),
            via: get("via", "origin"),
            worker: get("worker", ""),
            cache: get("cache", "no") == "yes",
            kept: get("keeper", "yes") == "yes",
            peers: get("peers", "0").parse()?,
            peer_reads: get("peer-reads", "1000").parse()?,
            second: get("writer", "origin") == "second",
            others_second: get("others", "origin") == "second",
            gap: (gap[0].parse()?, gap[gap.len() - 1].parse()?),
            attack,
            reads: get("reads", "16").parse()?,
            weight: get("weight", "40").parse()?,
            body: get("body", "20").parse()?,
        };
        return timing::run(&options).await;
    }
    let options_wakes = get("wakes", "no") == "yes";
    if options_wakes {
        // The application inherits it.
        std::env::set_var("SUBJECT_STATEMENTS", "yes");
    }
    let mut failed = 0;
    for seed in (first..).take(seeds as usize) {
        let options = Options {
            seed,
            size,
            dialect,
            commits: get("commits", "30").parse()?,
            old: (!old.is_empty()).then(|| old.clone()),
            new: get("new", ""),
            container: get("container", ""),
            folder: runs.join(seed.to_string()),
            quiet: Duration::from_millis(get("quiet", "300").parse()?),
            patience: Duration::from_secs(get("patience", "20").parse()?),
            strict: get("strict", "no") == "yes",
            old_writer: get("old-writer", "no") == "yes",
            projected: get("projected", "no") == "yes",
            open: get("open", "no") == "yes",
            worker: folder("worker"),
        };
        let began = std::time::Instant::now();
        println!("seed {seed} {dialect:?} {size:?} begins");
        if options_wakes {
            match wakes::run(&options).await {
                Ok((counts, findings)) => {
                    failed += usize::from(!findings.is_empty());
                    println!(
                        "seed {seed} {} in {:.1}s: {} findings {}",
                        if findings.is_empty() {
                            "holds"
                        } else {
                            "FAILS"
                        },
                        began.elapsed().as_secs_f64(),
                        findings.len(),
                        serde_json::to_string(&counts)?
                    );
                    if findings.is_empty() {
                        let _ = std::fs::remove_dir_all(&options.folder);
                    }
                }
                Err(error) => {
                    failed += 1;
                    println!("seed {seed} could not run: {error}");
                }
            }
            continue;
        }
        match run::run(options.clone()).await {
            Ok(report) => {
                failed += usize::from(!report.findings.is_empty());
                summary(seed, &report.counts, report.findings.len(), began);
                if report.findings.is_empty() {
                    let _ = std::fs::remove_dir_all(&options.folder);
                }
            }
            Err(error) => {
                failed += 1;
                println!("seed {seed} could not run: {error}");
            }
        }
    }
    println!("{failed} of {seeds} seeds with findings");
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn summary(seed: u64, counts: &Counts, findings: usize, began: std::time::Instant) {
    println!(
        "seed {seed} {} in {:.1}s: {findings} findings {}",
        if findings == 0 { "holds" } else { "FAILS" },
        began.elapsed().as_secs_f64(),
        serde_json::to_string(counts).expect("JSON")
    );
}
