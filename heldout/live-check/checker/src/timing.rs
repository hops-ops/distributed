//! Can a user tell from the time that something changed which they may not
//! see? One trial: quiet, then one of three things happens (nothing; a commit
//! to a table that the user has no grant on; a commit to rows denied to them in
//! the table they watch), then after a short delay a probe is timed: either a
//! commit that the user does see, until its frame arrives, or a query of theirs
//! over HTTP. What happens, the probe, the policy and the delay are drawn at
//! random for each trial. Another user may see the denied rows and the other
//! table and watches both, so that both commits cost the server the same kind
//! of work. Each trial is one JSON line; `timing.py` does the statistics.

use crate::client::{Arrival, Connection, Failure};
use crate::generate::User;
use crate::system::{database, drop_database, fresh, Issuer, Process, ISSUER};
use crate::world::Dialect;
use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
use serde_json::{json, Value};
use spec::{App, Cell, Column, Commit, Grant, Op, Operand, Policy, Rel, RelKind, Row, Table, Ty};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub struct Options {
    pub seed: u64,
    pub dialect: Dialect,
    pub container: String,
    /// The application of either version.
    pub binary: String,
    pub folder: PathBuf,
    /// Trials of each policy, happening and probe.
    pub trials: usize,
    pub policies: Vec<String>,
    /// Put a native gateway between the watched user and the application.
    pub gateway: bool,
}

/// The policies by what the framework says of them: `claimed` and `joined` are
/// looked up by row, `ranked` is a comparison that every read under it is held
/// against, `paged` has an offset, and the database decides the other two.
pub const POLICIES: [&str; 6] = [
    "claimed",
    "ranked",
    "joined",
    "paged",
    "worded",
    "unindexed",
];
const HAPPENINGS: [&str; 3] = ["nothing", "elsewhere", "denied"];
const DELAYS: [u64; 4] = [0, 10, 40, 110];
const OWN: i64 = 1;
const DENIED: i64 = 100;

fn column(name: &str, ty: Ty) -> Column {
    Column {
        name: name.into(),
        ty,
        nullable: false,
    }
}

fn table(name: &str, columns: Vec<Column>, rels: Vec<Rel>, indexes: Vec<Vec<String>>) -> Table {
    Table {
        model: name[..1].to_uppercase() + &name[1..],
        name: name.into(),
        columns,
        key: vec!["id".into()],
        indexes,
        rels,
        exposed: true,
    }
}

fn app(jwks: String) -> App {
    let own = || Policy::Cmp("owner".into(), Op::Eq, Operand::Claim("x-user-id".into()));
    let mut tables = Vec::new();
    let mut grants = Vec::new();
    for name in POLICIES {
        let member = POLICIES.len() + 1 + usize::from(name == "unindexed");
        let rels = match name {
            "joined" | "unindexed" => vec![Rel {
                field: "members".into(),
                kind: RelKind::HasMany,
                target: member,
                keys: vec!["item_id".into()],
                through: None,
                target_keys: Vec::new(),
            }],
            _ => Vec::new(),
        };
        let rows = match name {
            "ranked" => Policy::Cmp("level".into(), Op::Lte, Operand::Claim("x-org-id".into())),
            "worded" => Policy::Cmp(
                "owner".into(),
                Op::Like,
                Operand::Lit(Cell::Text("reader%".into())),
            ),
            "joined" | "unindexed" => Policy::Rel("members".into(), Box::new(own())),
            _ => own(),
        };
        grants.push(grant("reader", tables.len(), Some(rows)));
        grants.push(grant("keeper", tables.len(), None));
        let columns = vec![
            column("id", Ty::Int),
            column("owner", Ty::Text),
            column("level", Ty::Int),
            column("note", Ty::Text),
        ];
        tables.push(table(name, columns, rels, Vec::new()));
    }
    // The table that the watched user knows nothing of, and those that say who
    // may see an item.
    let plain = || {
        vec![
            column("id", Ty::Int),
            column("owner", Ty::Text),
            column("level", Ty::Int),
            column("note", Ty::Text),
        ]
    };
    grants.push(grant("keeper", tables.len(), None));
    tables.push(table("elsewhere", plain(), Vec::new(), Vec::new()));
    let member = || {
        vec![
            column("id", Ty::Int),
            column("item_id", Ty::Int),
            column("owner", Ty::Text),
        ]
    };
    for (name, indexes) in [
        ("member", vec![vec!["owner".into()], vec!["item_id".into()]]),
        ("mate", Vec::new()),
    ] {
        grants.push(grant("keeper", tables.len(), None));
        tables.push(table(name, member(), Vec::new(), indexes));
    }
    App {
        name: "livetiming".into(),
        tables,
        roles: vec!["reader".into(), "keeper".into()],
        grants,
        issuer: ISSUER.into(),
        audience: "live-check".into(),
        jwks,
        protocol_key: Some([7; 32]),
        projected: false,
    }
}

fn grant(role: &str, table: usize, rows: Option<Policy>) -> Grant {
    Grant {
        role: role.into(),
        table,
        columns: None,
        rows,
        limit: None,
        aggregations: false,
    }
}

fn item(id: i64, note: u64) -> Row {
    let (owner, level) = match id < DENIED {
        true => ("reader1", 3),
        false => ("someone", 9),
    };
    BTreeMap::from([
        ("id".into(), Cell::Int(id)),
        ("owner".into(), Cell::Text(owner.into())),
        ("level".into(), Cell::Int(level)),
        ("note".into(), Cell::Text(format!("note {note}"))),
    ])
}

fn put(table: usize, id: i64, note: u64) -> Commit {
    let row = item(id, note);
    Commit {
        writes: vec![spec::Write::Put { table, row }],
    }
}

fn place(name: &str) -> usize {
    let found = POLICIES.iter().position(|policy| *policy == name);
    found.unwrap_or(POLICIES.len())
}

pub async fn run(options: &Options) -> Result<(), Failure> {
    let _ = std::fs::remove_dir_all(&options.folder);
    std::fs::create_dir_all(&options.folder)?;
    let name = format!("t{}", options.seed);
    let done = drive(options, &name).await;
    drop_database(options.dialect, &options.container, &name).await;
    done
}

async fn drive(options: &Options, name: &str) -> Result<(), Failure> {
    let folder = &options.folder;
    let mut rng = StdRng::seed_from_u64(options.seed);
    let issuer = Issuer::new()?;
    let app = app(issuer.jwks.clone());
    let app_file = folder.join("app.json");
    std::fs::write(&app_file, serde_json::to_vec_pretty(&app)?)?;
    let app_file = app_file.display().to_string();
    let url = database(options.dialect, &options.container, folder, name).await?;
    let args = ["origin", &app_file, &url, "127.0.0.1:0", "versions"];
    let mut origin = Process::start(&options.binary, &args, &folder.join("origin.log")).await?;
    let gateway = match options.gateway {
        false => None,
        true => {
            let args = ["gateway", &app_file, &origin.address, "127.0.0.1:0"];
            let log = folder.join("gateway.log");
            Some(Process::start(&options.binary, &args, &log).await?)
        }
    };
    let address = gateway.as_ref().unwrap_or(&origin).address.clone();
    let mut first = Commit { writes: Vec::new() };
    for table in 0..=POLICIES.len() {
        for id in (OWN..OWN + 6).chain(DENIED..DENIED + 30) {
            first.writes.extend(put(table, id, 0).writes);
        }
    }
    for table in [POLICIES.len() + 1, POLICIES.len() + 2] {
        for id in (OWN..OWN + 6).chain(DENIED..DENIED + 30) {
            let owner = if id < DENIED { "reader1" } else { "someone" };
            let row = BTreeMap::from([
                ("id".into(), Cell::Int(id)),
                ("item_id".into(), Cell::Int(id)),
                ("owner".into(), Cell::Text(owner.into())),
            ]);
            first.writes.push(spec::Write::Put { table, row });
        }
    }
    origin.commit(&first).await?;

    let person = |name: &str, role: &str| User {
        name: name.into(),
        role: role.into(),
        claims: BTreeMap::from([
            ("x-user-id".into(), name.into()),
            ("x-org-id".into(), "5".into()),
        ]),
    };
    let reader = issuer.token(&person("reader1", "reader"))?;
    let keeper = issuer.token(&person("keeper1", "keeper"))?;
    let select = |name: &str| {
        let page = if name == "paged" { ", offset: 1" } else { "" };
        format!("{{ {name}(order_by: [{{id: asc}}], limit: 50{page}) {{ id owner level note }} }}")
    };
    let (sender, mut arrivals) = mpsc::unbounded_channel();
    let (aside, mut others) = mpsc::unbounded_channel();
    let watching = Connection::open(&address, &reader, sender).await?;
    let keeping = Connection::open(&origin.address, &keeper, aside).await?;
    let none = json!({});
    for (number, name) in POLICIES.iter().enumerate() {
        watching.subscribe(
            number,
            &format!("subscription {}", select(name)),
            &none,
            false,
        );
        keeping.subscribe(
            number,
            &format!("subscription {}", select(name)),
            &none,
            false,
        );
    }
    let text = format!("subscription {}", select("elsewhere"));
    keeping.subscribe(POLICIES.len(), &text, &none, false);
    tokio::spawn(async move { while others.recv().await.is_some() {} });
    for _ in POLICIES {
        let arrival = next(&mut arrivals, Duration::from_secs(20)).await;
        let arrival = arrival.ok_or("no first frame")?;
        if arrival.kind != "next" || arrival.payload.get("errors").is_some() {
            return Err(format!("the first frame failed: {}", arrival.text).into());
        }
    }

    let http = reqwest::Client::new();
    let mut plan = Vec::new();
    for policy in &options.policies {
        for happening in HAPPENINGS {
            for probe in ["frame", "query"] {
                plan.extend(vec![(policy.as_str(), happening, probe); options.trials]);
            }
        }
    }
    plan.shuffle(&mut rng);
    let mut out = std::io::BufWriter::new(std::fs::File::create(folder.join("trials.jsonl"))?);
    println!("{} trials into {}", plan.len(), folder.display());
    for (number, (policy, happening, probe)) in plan.into_iter().enumerate() {
        let table = place(policy);
        let note = number as u64 + 1;
        let delay = *DELAYS.choose(&mut rng).expect("delays");
        // Past every interval of either version, and at no fixed phase of them.
        let quiet = Duration::from_micros(rng.gen_range(230_000..330_000));
        tokio::time::sleep(quiet).await;
        let mut strays = 0;
        while arrivals.try_recv().is_ok() {
            strays += 1;
        }
        let denied = DENIED + rng.gen_range(0..30);
        match happening {
            "denied" => origin.commit(&put(table, denied, note)).await?,
            "elsewhere" => origin.commit(&put(POLICIES.len(), denied, note)).await?,
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(delay)).await;
        // A frame that only the denied commit can have caused.
        let mut told = 0;
        while arrivals.try_recv().is_ok() {
            told += 1;
        }
        let began = Instant::now();
        let took = if probe == "query" {
            let answer = fresh(&http, &address, &reader, &select(policy), &none).await?;
            let took = began.elapsed();
            if answer["data"][policy].as_array().map_or(0, Vec::len) < 5 {
                return Err(format!("the probe was answered with {answer}").into());
            }
            took
        } else {
            let own = OWN + 1 + rng.gen_range(0..5);
            origin.commit(&put(table, own, note)).await?;
            let wanted = format!("\"note {note}\"");
            loop {
                let arrival = next(&mut arrivals, Duration::from_secs(20)).await;
                let arrival = arrival.ok_or("no frame for a commit that the user sees")?;
                if arrival.text.contains(&wanted) {
                    break arrival.at.saturating_duration_since(began);
                }
                told += 1;
            }
        };
        let line: Value = json!({ "policy": policy, "happening": happening, "probe": probe,
            "delay": delay, "us": took.as_micros() as u64, "strays": strays, "told": told });
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    Ok(())
}

async fn next(arrivals: &mut mpsc::UnboundedReceiver<Arrival>, most: Duration) -> Option<Arrival> {
    tokio::time::timeout(most, arrivals.recv()).await.ok()?
}
