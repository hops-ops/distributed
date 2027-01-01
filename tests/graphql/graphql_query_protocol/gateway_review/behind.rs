//! The gateway that a review is of: the native one, or with
//! `GATEWAY_REVIEW=worker` the Worker in `tests/gateway-worker`, whose README
//! says what has to be installed.
use super::super::*;
use distributed::gateway::{delivery::LiveLimits, native::*};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::OnceCell;

/// Groups, clients, upstreams, resets, frames, equal frames, hand-offs.
pub(super) type Counts = (usize, usize, u64, u64, u64, u64, u64);

const WORKER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gateway-worker");

/// Another build of the fixture, for a review that changes the product.
fn fixture() -> String {
    std::env::var("GATEWAY_REVIEW_FIXTURE").unwrap_or(WORKER.into())
}

pub(super) struct Gateway {
    pub(super) origin: String,
    runs: Runs,
}

enum Runs {
    Native {
        _server: Server,
        delivery: Arc<NativeDelivery>,
    },
    /// It stops when its input is closed.
    Worker { _process: Child },
}

pub(super) fn is_worker() -> bool {
    std::env::var("GATEWAY_REVIEW").is_ok_and(|gateway| gateway == "worker")
}

/// What a test that is not about limits has. A Worker has little memory, and
/// these are for each of its four coordinators.
pub(super) fn limits() -> LiveLimits {
    if is_worker() {
        LiveLimits {
            groups: 16,
            consumers: 128,
            frame_bytes: 24 * 1024,
            ..Default::default()
        }
    } else {
        LiveLimits::default()
    }
}

impl Gateway {
    pub(super) async fn before(origin: &Server, live: LiveLimits) -> Self {
        if is_worker() {
            return Self::worker(origin, live).await;
        }
        let live = NativeDeliveryOptions {
            live: Some(live),
            ..Default::default()
        };
        let (server, delivery) = tenants::gateway(origin, live).await;
        Self {
            origin: server.origin.clone(),
            runs: Runs::Native {
                _server: server,
                delivery,
            },
        }
    }

    async fn worker(origin: &Server, live: LiveLimits) -> Self {
        static BUILT: OnceCell<()> = OnceCell::const_new();
        let build = || async {
            let mut build = Command::new("worker-build");
            let build = build.arg("--dev").current_dir(fixture()).output().await;
            let build = build.expect("worker-build");
            let said = String::from_utf8_lossy(&build.stderr);
            assert!(build.status.success(), "{said}");
        };
        BUILT.get_or_init(build).await;
        let limits = json!({
            "groups": live.groups,
            "consumers": live.consumers,
            "queueFrames": live.queue_frames,
            "frameBytes": live.frame_bytes,
            "historyFrames": live.history_frames,
        });
        let mut process = Command::new("node")
            .arg("serve.mjs")
            .current_dir(fixture())
            .env("GATEWAY_WORKER_BUILT", "yes")
            .env("GATEWAY_ORIGIN", &origin.origin)
            .env("LIVE_LIMITS", limits.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(process.stdout.take().unwrap()).lines();
        let origin = said.next_line().await.unwrap().expect("where it listens");
        Self {
            origin,
            runs: Runs::Worker { _process: process },
        }
    }

    /// What a Worker's isolate took so far, in bytes.
    pub(super) async fn memory(&self) -> u64 {
        let all = reqwest::get(format!("{}/__coordinators", self.origin));
        let all: Vec<Value> = all.await.unwrap().json().await.unwrap();
        all.iter()
            .map(|one| one["memory"].as_u64().unwrap())
            .max()
            .unwrap()
    }

    pub(super) async fn counts(&self) -> Counts {
        match &self.runs {
            Runs::Native { delivery, .. } => delivery.live_counts(),
            Runs::Worker { .. } => {
                let all = reqwest::get(format!("{}/__coordinators", self.origin));
                let all: Vec<Value> = all.await.unwrap().json().await.unwrap();
                let each = |at| all.iter().map(move |one| one["live"][at].as_u64().unwrap());
                let sum = |at: usize| each(at).sum::<u64>();
                let size = |at| sum(at) as usize;
                (size(0), size(1), sum(2), sum(3), sum(4), sum(5), sum(6))
            }
        }
    }
}
