//! An isolated `celld dev` serving `tests/celld/fact-worker`, owned by one
//! test: its own temp project, port and process tree (killed on drop; only
//! processes this harness started). The tests that use it are live
//! (`#[ignore = "live: ..."]`, run with `--ignored`): a worker that is not
//! built, or a celld that cannot start, panics with the reason.
//! The port comes from [`ports`] (picked outside the ephemeral ranges; a
//! start whose listener bind finds it taken is retried on a fresh one).

#![allow(dead_code)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "ports.rs"]
pub mod ports;

use ports::LaunchError;

pub const SECRET: &str = "test-only-internal-secret-change-me-2026";

fn worker_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/celld/fact-worker")
}

pub struct Celld {
    project: PathBuf,
    port: u16,
    child: Option<Child>,
    generation: u32,
}

impl Celld {
    pub fn start_new() -> Self {
        Self::start_worker(&worker_dir(), &[])
    }

    /// `celld dev` serving the built worker in `dir`, with `vars` on top of
    /// its own; panics when it is not built or celld cannot start.
    pub fn start_worker(dir: &Path, vars: &[(&str, &str)]) -> Self {
        let build = dir.join("build");
        assert!(
            build.join("worker/shim.mjs").exists(),
            "live celld test: build {} first (worker-build --release)",
            dir.display()
        );
        let project = std::env::temp_dir().join(crate::unique::unique("distributed-celld-facts"));
        copy_dir(&build, &project.join("build"));
        std::fs::copy(dir.join("wrangler.jsonc"), project.join("wrangler.jsonc")).unwrap();
        let vars: String = vars.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(project.join(".dev.vars"), vars).unwrap();
        let mut celld = Self {
            project,
            port: 0,
            child: None,
            generation: 0,
        };
        let started = ports::on_free_port(|port| {
            celld.port = port;
            celld.launch()
        });
        if let Err(reason) = started {
            panic!("live celld test: celld dev did not start: {reason}");
        }
        celld
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The operator listener of the running node (`celld dev` picks its port
    /// and logs it).
    pub fn operator(&self) -> String {
        let log = std::fs::read_to_string(self.log()).unwrap();
        let address = log
            .split_once("celld internal listening on ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("no operator listener in {}", self.log().display()));
        format!("http://{address}")
    }

    fn log(&self) -> PathBuf {
        self.project.join(format!("celld-{}.log", self.generation))
    }

    /// Start `celld dev` again on the same port (after [`crash`](Self::crash));
    /// `Err` when it is unavailable or exits early (no celld on PATH, or no
    /// esbuild for its bundler).
    pub fn start(&mut self) -> Result<(), String> {
        self.launch().map_err(|error| error.to_string())
    }

    /// Start `celld dev` on `self.port`; [`LaunchError::PortTaken`] when its
    /// listener could not bind it.
    fn launch(&mut self) -> Result<(), LaunchError> {
        self.generation += 1;
        let failed = LaunchError::Failed;
        let runtime = std::env::var("CELLS_RUNTIME").unwrap_or_else(|_| "celld".into());
        let log_path = self.log();
        let log = std::fs::File::create(&log_path).unwrap();
        let child = if runtime == "workerd" {
            let serve = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/cells-serve.sh");
            Command::new(&serve)
                .arg(&self.project)
                .args(["127.0.0.1", &self.port.to_string()])
                .env("CELLS_RUNTIME", "workerd")
                .stdin(Stdio::null())
                .stdout(log.try_clone().unwrap())
                .stderr(log)
                .spawn()
                .map_err(|error| {
                    failed(format!(
                        "cannot start workerd via {}: {error}",
                        serve.display()
                    ))
                })?
        } else {
            let binary = std::env::var("CELLD_BIN").unwrap_or_else(|_| "celld".into());
            let help = Command::new(&binary)
                .args(["dev", "--help"])
                .output()
                .map_err(|error| failed(format!("cannot run `{binary}`: {error}")))?;
            let mut args = vec![
                "dev".to_string(),
                self.project.display().to_string(),
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                self.port.to_string(),
                "--logs".into(),
            ];
            if String::from_utf8_lossy(&help.stdout).contains("--no-watch") {
                args.push("--no-watch".into());
            }
            Command::new(&binary)
                .args(&args)
                .env(
                    "RUST_LOG",
                    std::env::var("CELLD_RUST_LOG").unwrap_or_else(|_| "warn".into()),
                )
                .stdin(Stdio::null())
                .stdout(log.try_clone().unwrap())
                .stderr(log)
                .spawn()
                .map_err(|error| failed(format!("cannot start `{binary} dev`: {error}")))?
        };
        self.child = Some(child);
        let deadline = Instant::now() + Duration::from_secs(90);
        while Instant::now() < deadline {
            if std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok()
                && blocking_get(&format!("{}/health", self.base())).is_some_and(|s| s == 200)
            {
                return Ok(());
            }
            let exited = self
                .child
                .as_mut()
                .and_then(|child| child.try_wait().ok().flatten());
            if let Some(status) = exited {
                self.child = None;
                let log = std::fs::read_to_string(&log_path).unwrap_or_default();
                let why = format!(
                    "celld dev exited ({status}): {}",
                    log.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
                );
                return Err(if ports::listener_taken(&log, self.port) {
                    LaunchError::PortTaken(why)
                } else {
                    failed(why)
                });
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(failed(format!(
            "celld dev did not become ready; logs in {}",
            self.project.display()
        )))
    }

    /// Kill the launcher this test started and every descendant.
    pub fn crash(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let root = child.id();
        let _ = Command::new("kill")
            .args(["-STOP", &root.to_string()])
            .status();
        let table = Command::new("ps")
            .args(["-axo", "pid=,ppid="])
            .output()
            .unwrap();
        let pairs = String::from_utf8_lossy(&table.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                Some((
                    parts.next()?.parse::<u32>().ok()?,
                    parts.next()?.parse::<u32>().ok()?,
                ))
            })
            .collect::<Vec<_>>();
        let mut doomed = vec![root];
        let mut index = 0;
        while index < doomed.len() {
            let parent = doomed[index];
            doomed.extend(
                pairs
                    .iter()
                    .filter(|(_, ppid)| *ppid == parent)
                    .map(|(pid, _)| *pid),
            );
            index += 1;
        }
        for pid in doomed.iter().rev() {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
        let _ = child.wait();
        // The port is released once the processes are gone.
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline
            && std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok()
        {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Celld {
    fn drop(&mut self) {
        self.crash();
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.project);
        } else {
            let _ = writeln!(
                std::io::stderr(),
                "celld artifacts kept in {}",
                self.project.display()
            );
        }
    }
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

pub fn blocking_get(url: &str) -> Option<u16> {
    let url = url.strip_prefix("http://")?;
    let (host, path) = url.split_once('/')?;
    let mut stream = std::net::TcpStream::connect(host).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut response = String::new();
    std::io::Read::read_to_string(&mut stream, &mut response).ok()?;
    response.split_whitespace().nth(1)?.parse().ok()
}
