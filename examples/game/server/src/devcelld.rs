//! `celld dev` serving the demos' cells (`examples/game/cells`: Mob Pit,
//! The Freeze, zone leases and hibernation state) for tests:
//! its own project directory, port and process tree (killed on drop; only
//! the processes this harness started).
//!
//! - celld is found through `CELLD_BIN` (`examples/game/run.sh` sets it);
//!   there is no fallback and no native cell mode, so a missing binary or an
//!   unbuilt worker is an error with the fix in its message.
//! - `CELLD_ESBUILD` (celld's bundler) is inherited from the environment.
//! - State lives in `{project}/.celld/dev` and survives [`DevCelld::restart`]
//!   (crash-recovery tests).
//! - The port comes from the celld launchers' shared [`ports`] (celld has no
//!   `--port 0`): picked outside the ephemeral ranges, and a launch whose
//!   listener bind finds the port taken is retried on a fresh one.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::common::CelldOptions;

/// Env var naming the celld binary.
pub const CELLD_BIN_ENV: &str = "CELLD_BIN";

/// The built cells worker (`worker-build --release` in `examples/game/cells`).
pub fn cells_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../cells")
}

#[path = "../../../../distributed_game/tests/support/ports.rs"]
pub mod ports;

use ports::LaunchError;

/// A random `test-only-…` internal secret (the Queue relay accepts plain
/// HTTP to localhost only with a `test-only-` secret).
pub fn test_secret() -> String {
    format!("test-only-{}", crate::common::random_hex(32))
}

/// One `celld dev` process tree.
pub struct DevCelld {
    project: PathBuf,
    port: u16,
    secret: String,
    ticket_secret: String,
    vars: Vec<(String, String)>,
    relay_url: Option<String>,
    child: Option<Child>,
    generation: u32,
    keep: bool,
}

impl DevCelld {
    /// Start celld on a fresh temp project. `relay_url` is where the outbox
    /// Queue consumer relays domain events (a demo server's
    /// `/internal/celld-queue/relay`); `None` keeps them queued.
    pub fn start(relay_url: Option<String>) -> Result<Self, String> {
        Self::start_with(relay_url, &[])
    }

    /// [`start`](Self::start) with extra worker vars (e.g.
    /// `ZONE_HIBERNATE_AFTER_MS` for the rooms).
    pub fn start_with(relay_url: Option<String>, vars: &[(&str, &str)]) -> Result<Self, String> {
        let project = std::env::temp_dir().join(format!(
            "game-demo-celld-{}-{}",
            std::process::id(),
            crate::common::random_hex(8)
        ));
        let mut celld = Self::in_project_with(&project, relay_url, vars)?;
        celld.keep = false;
        Ok(celld)
    }

    /// Start celld on `project` (created; existing state is reused).
    pub fn in_project(project: &Path, relay_url: Option<String>) -> Result<Self, String> {
        Self::in_project_with(project, relay_url, &[])
    }

    /// [`in_project`](Self::in_project) with extra worker vars.
    pub fn in_project_with(
        project: &Path,
        relay_url: Option<String>,
        vars: &[(&str, &str)],
    ) -> Result<Self, String> {
        Self::in_project_on(
            project,
            relay_url,
            vars,
            std::iter::repeat_with(ports::free_port),
        )
    }

    /// [`in_project_with`](Self::in_project_with) trying `ports` in order.
    fn in_project_on(
        project: &Path,
        relay_url: Option<String>,
        vars: &[(&str, &str)],
        ports: impl IntoIterator<Item = u16>,
    ) -> Result<Self, String> {
        let build = cells_dir().join("build");
        if !build.join("worker/shim.mjs").exists() {
            return Err(format!(
                "the demos' cells worker is not built: run `worker-build --release` in {} \
                 (examples/game/run.sh does)",
                cells_dir().display()
            ));
        }
        std::fs::create_dir_all(project).map_err(|e| format!("{}: {e}", project.display()))?;
        copy_dir(&build, &project.join("build"))?;
        std::fs::copy(
            cells_dir().join("wrangler.jsonc"),
            project.join("wrangler.jsonc"),
        )
        .map_err(|e| format!("wrangler.jsonc: {e}"))?;
        let mut celld = Self {
            project: project.to_path_buf(),
            port: 0,
            secret: test_secret(),
            ticket_secret: test_secret(),
            vars: vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            relay_url,
            child: None,
            generation: 0,
            keep: true,
        };
        ports::on_ports(ports, |port| {
            celld.port = port;
            celld.launch()
        })?;
        Ok(celld)
    }

    /// `http://127.0.0.1:{port}`.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Options for a demo world on this celld.
    pub fn options(&self) -> CelldOptions {
        CelldOptions::new(self.url(), self.secret.clone()).expect("celld options")
    }

    /// The internal secret.
    pub fn secret(&self) -> &str {
        &self.secret
    }

    /// The secret the rooms verify tickets with (`GAME_TICKET_SECRET`).
    pub fn ticket_secret(&self) -> &str {
        &self.ticket_secret
    }

    /// `ws://127.0.0.1:{port}` (append `/zones/{room}`).
    pub fn ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    /// Process id of the running `celld dev` (the root of its tree).
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// Project directory (holds `.celld/dev` and the logs).
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Start celld on `self.port`; [`LaunchError::PortTaken`] when its
    /// listener could not bind it.
    fn launch(&mut self) -> Result<(), LaunchError> {
        self.generation += 1;
        let failed = LaunchError::Failed;
        let runtime = std::env::var("CELLS_RUNTIME").unwrap_or_else(|_| "celld".into());
        let binary = if runtime == "workerd" {
            String::new()
        } else {
            std::env::var(CELLD_BIN_ENV).map_err(|_| {
                failed(format!(
                    "{CELLD_BIN_ENV} is not set: the demos' cells run on celld (the version in \
                     .celld-version); point {CELLD_BIN_ENV} at the celld binary, or set CELLS_RUNTIME=workerd"
                ))
            })?
        };
        let mut vars = format!(
            "DISTRIBUTED_INTERNAL_SECRET={}\nGAME_TICKET_SECRET={}\n",
            self.secret, self.ticket_secret
        );
        for (key, value) in &self.vars {
            vars.push_str(&format!("{key}={value}\n"));
        }
        if let Some(relay) = &self.relay_url {
            vars.push_str(&format!("CELLD_QUEUE_RELAY_URL={relay}\n"));
        }
        std::fs::write(self.project.join(".dev.vars"), vars)
            .map_err(|e| failed(format!(".dev.vars: {e}")))?;
        let log_path = self.project.join(format!("celld-{}.log", self.generation));
        let log = std::fs::File::create(&log_path).map_err(|e| failed(e.to_string()))?;
        let stdout = log.try_clone().map_err(|e| failed(e.to_string()))?;
        let child = if runtime == "workerd" {
            let serve =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/cells-serve.sh");
            Command::new(&serve)
                .arg(&self.project)
                .args(["127.0.0.1", &self.port.to_string()])
                .env("CELLS_RUNTIME", "workerd")
                .stdin(Stdio::null())
                .stdout(stdout)
                .stderr(log)
                .spawn()
                .map_err(|error| {
                    failed(format!(
                        "cannot start workerd via {}: {error}",
                        serve.display()
                    ))
                })?
        } else {
            let mut command = Command::new(&binary);
            command
                .arg("dev")
                .arg(&self.project)
                .args(["--host", "127.0.0.1", "--port", &self.port.to_string()])
                .args(["--no-watch", "--logs"])
                .env("RUST_LOG", "warn")
                // One node: nothing to balance, and the sampler walks every
                // cell each interval (hundreds of % CPU on a long-lived dev
                // state, stalling the rooms' ticks).
                .env(
                    "CELLD_REBALANCE_INTERVAL_MS",
                    std::env::var("CELLD_REBALANCE_INTERVAL_MS").unwrap_or_else(|_| "0".into()),
                )
                .stdin(Stdio::null())
                .stdout(stdout)
                .stderr(log);
            command
                .spawn()
                .map_err(|error| failed(format!("cannot start `{binary} dev`: {error}")))?
        };
        self.child = Some(child);
        let deadline = Instant::now() + Duration::from_secs(90);
        while Instant::now() < deadline {
            if http_status(self.port, "/health") == Some(200) {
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
                    log.lines().rev().take(5).collect::<Vec<_>>().join(" | ")
                );
                return Err(if ports::listener_taken(&log, self.port) {
                    LaunchError::PortTaken(why)
                } else {
                    failed(why)
                });
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(failed(format!(
            "celld dev did not become ready; logs in {}",
            self.project.display()
        )))
    }

    /// Kill the launcher and every descendant (a crash: no graceful
    /// shutdown). `celld dev` starts its node in a session of its own, so
    /// the tree is collected while the launcher is stopped, then killed.
    pub fn crash(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let root = child.id();
        let _ = Command::new("kill")
            .args(["-STOP", &root.to_string()])
            .status();
        let mut doomed = descendants(root);
        doomed.insert(0, root);
        for pid in doomed.iter().rev() {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
        let _ = child.wait();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline
            && std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok()
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Crash and start again on the same project, port and secret (the
    /// services hold the URL, so the port cannot change: [`ports::PORTS`]
    /// keeps the kernel from handing it out while celld is down).
    pub fn restart(&mut self) -> Result<(), String> {
        self.crash();
        self.launch().map_err(|error| error.to_string())
    }
}

impl Drop for DevCelld {
    fn drop(&mut self) {
        self.crash();
        if std::thread::panicking() {
            let _ = writeln!(
                std::io::stderr(),
                "celld artifacts kept in {}",
                self.project.display()
            );
        } else if !self.keep {
            let _ = std::fs::remove_dir_all(&self.project);
        }
    }
}

/// Every descendant of `root` (breadth first).
fn descendants(root: u32) -> Vec<u32> {
    let Ok(table) = Command::new("ps").args(["-axo", "pid=,ppid="]).output() else {
        return Vec::new();
    };
    let pairs: Vec<(u32, u32)> = String::from_utf8_lossy(&table.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        })
        .collect();
    let mut out = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for (pid, _) in pairs.iter().filter(|(_, ppid)| *ppid == parent) {
            out.push(*pid);
            frontier.push(*pid);
        }
    }
    out
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

fn http_status(port: u16, path: &str) -> Option<u16> {
    use std::io::Read as _;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    response.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::ports::{self, LaunchError};
    use super::DevCelld;

    /// celld's own output when its listener port is held (celld 0.6.3).
    const TAKEN: &str = "Error: the local node exited before it announced its operator listener\n\
        Error: bind --listen 127.0.0.1:40073\n\nCaused by:\n    Address already in use (os error 98)";

    #[test]
    fn only_a_conflict_on_our_own_port_counts_as_taken() {
        assert!(ports::listener_taken(TAKEN, 40073));
        assert!(!ports::listener_taken(TAKEN, 4007));
        assert!(!ports::listener_taken(
            "Error: bind --listen 127.0.0.1:40073: permission denied",
            40073
        ));
        assert!(!ports::listener_taken("Error: no esbuild", 40073));
    }

    #[test]
    fn a_taken_port_is_retried_and_any_other_failure_is_not() {
        let mut tried = Vec::new();
        let port = ports::on_ports([1, 2, 3], |port| {
            tried.push(port);
            if port < 3 {
                Err(LaunchError::PortTaken("taken".into()))
            } else {
                Ok(port)
            }
        });
        assert_eq!((port, tried), (Ok(3), vec![1, 2, 3]));

        let mut calls = 0;
        let failed = ports::on_ports([1, 2, 3], |_| -> Result<(), _> {
            calls += 1;
            Err(LaunchError::Failed("no esbuild".into()))
        });
        assert_eq!((failed, calls), (Err("no esbuild".into()), 1));

        let mut calls = 0;
        let exhausted = ports::on_free_port(|_| -> Result<(), _> {
            calls += 1;
            Err(LaunchError::PortTaken("taken".into()))
        });
        assert!(exhausted.unwrap_err().starts_with("every port was taken"));
        assert_eq!(calls, ports::ATTEMPTS);
    }

    #[test]
    fn free_ports_stay_out_of_the_ephemeral_ranges() {
        for _ in 0..100 {
            assert!(ports::PORTS.contains(&ports::free_port()));
        }
    }

    /// The race itself, made certain: another process already listens on
    /// the port celld is given. celld exits with the bind conflict and the
    /// launch goes on to a fresh port.
    #[test]
    fn celld_starts_when_its_first_port_is_taken() {
        let thief = std::net::TcpListener::bind("127.0.0.1:0").expect("hold a port");
        let held = thief.local_addr().unwrap().port();
        let project = std::env::temp_dir().join(format!(
            "game-demo-celld-taken-{}",
            crate::common::random_hex(8)
        ));
        let ports = std::iter::once(held).chain(std::iter::repeat_with(ports::free_port));
        let celld = DevCelld::in_project_on(&project, None, &[], ports)
            .unwrap_or_else(|error| panic!("celld dev: {error}"));
        assert_ne!(celld.port, held);
        assert!(celld.url().ends_with(&celld.port.to_string()));
        let first = std::fs::read_to_string(project.join("celld-1.log")).unwrap();
        assert!(ports::listener_taken(&first, held), "first launch: {first}");
        assert_eq!(celld.generation, 2);
        drop(celld);
        let _ = std::fs::remove_dir_all(&project);
    }
}
