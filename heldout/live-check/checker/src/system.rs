//! The processes of one run, its databases and its users' tokens.

use crate::client::Failure;
use crate::generate::User;
use crate::world::Dialect;
use serde_json::{json, Value};
use spec::{Commit, Reply};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// One process of the application under test. It ends when this is dropped.
pub struct Process {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    pub address: String,
}

/// What the Worker is asked to hold: in each of its four shards `groups` reads
/// that differ, each with frames up to `frameBytes`.
const WORKER_LIMITS: &str = r#"{"groups":8,"queueFrames":12,"frameBytes":65536}"#;
/// An answer that may not fit a frame of the Worker, by its JSON.
pub const WORKER_FRAME: usize = 40_000;

impl Process {
    pub async fn start(binary: &str, args: &[&str], log: &Path) -> Result<Self, Failure> {
        let mut command = Command::new(binary);
        let mut process = Self::spawn(command.args(args), log)?;
        match process.reply().await {
            Ok(Reply::Ready(address)) => process.address = address,
            other => {
                let log = std::fs::read_to_string(log).unwrap_or_default();
                return Err(format!("{binary} {args:?} did not start: {other:?}\n{log}").into());
            }
        }
        Ok(process)
    }

    /// The framework's own Worker gateway in workerd, as its tests start it
    /// (`folder` is their `tests/gateway-worker`, built). Its first line is where
    /// it listens. The limits are the most that its memory allows of groups.
    pub async fn worker(folder: &str, origin: &str, log: &Path) -> Result<Self, Failure> {
        let limits = std::env::var("WORKER_LIMITS").unwrap_or_else(|_| WORKER_LIMITS.to_owned());
        let mut command = Command::new("node");
        command
            .arg("serve.mjs")
            .current_dir(folder)
            .env("GATEWAY_ORIGIN", origin)
            .env("GATEWAY_WORKER_BUILT", "yes")
            .env("LIVE_LIMITS", limits);
        let mut process = Self::spawn(&mut command, log)?;
        let line = tokio::time::timeout(Duration::from_secs(120), process.lines.next_line());
        process.address = line.await??.ok_or_else(|| {
            let log = std::fs::read_to_string(log).unwrap_or_default();
            format!("the Worker did not start:\n{log}")
        })?;
        Ok(process)
    }

    /// End it by the end of its input, which also ends what it started.
    pub async fn stop(self) {
        let Self {
            mut child, stdin, ..
        } = self;
        drop(stdin);
        let _ = tokio::time::timeout(Duration::from_secs(20), child.wait()).await;
    }

    fn spawn(command: &mut Command, log: &Path) -> Result<Self, Failure> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(log)?)
            .kill_on_drop(true)
            .spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let lines = BufReader::new(child.stdout.take().expect("piped")).lines();
        Ok(Self {
            child,
            stdin,
            lines,
            address: String::new(),
        })
    }

    async fn reply(&mut self) -> Result<Reply, Failure> {
        // Long: a start makes hundreds of round trips to the database, and the
        // way into a container can take a third of a second each on a busy host.
        let line = tokio::time::timeout(Duration::from_secs(300), self.lines.next_line()).await??;
        Ok(serde_json::from_str(&line.ok_or("the process ended")?)?)
    }

    pub async fn ask(&mut self, line: String) -> Result<Reply, Failure> {
        self.stdin.write_all((line + "\n").as_bytes()).await?;
        self.stdin.flush().await?;
        self.reply().await
    }

    pub async fn commit(&mut self, commit: &Commit) -> Result<(), Failure> {
        match self.ask(serde_json::to_string(commit)?).await? {
            Reply::Committed => Ok(()),
            other => Err(format!("the commit was answered with {other:?}").into()),
        }
    }
}

/// A database of its own, by name.
pub async fn database(
    dialect: Dialect,
    container: &str,
    folder: &Path,
    name: &str,
) -> Result<String, Failure> {
    if dialect == Dialect::Sqlite {
        let path = folder.join(format!("{name}.db"));
        return Ok(format!("sqlite://{}?mode=rwc", path.display()));
    }
    psql(container, &format!("CREATE DATABASE {name}")).await?;
    Ok(format!("{}/{name}", postgres(container).await?))
}

pub async fn drop_database(dialect: Dialect, container: &str, name: &str) {
    if dialect == Dialect::Postgres {
        let _ = psql(
            container,
            &format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        )
        .await;
    }
}

async fn psql(container: &str, statement: &str) -> Result<(), Failure> {
    docker(&["exec", container, "psql", "-U", "postgres", "-c", statement])
        .await
        .map(|_| ())
}

/// The container's own address: no port is published.
async fn postgres(container: &str) -> Result<String, Failure> {
    let format = "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}";
    let address = docker(&["inspect", "-f", format, container]).await?;
    Ok(format!(
        "postgres://postgres:postgres@{}:5432",
        address.trim()
    ))
}

async fn docker(args: &[&str]) -> Result<String, Failure> {
    let run = Command::new("docker").args(args).output();
    let output = tokio::time::timeout(Duration::from_secs(60), run).await??;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(format!("docker {args:?}: {error}").into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// A signer of access tokens, with the key set that verifies them.
pub struct Issuer {
    key: jsonwebtoken::EncodingKey,
    pub jwks: String,
}

pub const ISSUER: &str = "https://issuer.example.invalid";

impl Issuer {
    pub fn new() -> Result<Self, Failure> {
        use base64::Engine as _;
        use p256::pkcs8::EncodePrivateKey as _;
        let secret = p256::SecretKey::random(&mut rand::rngs::OsRng);
        let pem = secret.to_pkcs8_pem(p256::pkcs8::LineEnding::LF)?;
        let point = p256::elliptic_curve::sec1::ToEncodedPoint::to_encoded_point(
            &secret.public_key(),
            false,
        );
        let text = |part: Option<&p256::FieldBytes>| {
            let part = part.expect("an uncompressed point");
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(part)
        };
        let jwks = json!({ "keys": [{ "kty": "EC", "crv": "P-256", "alg": "ES256", "kid": "check",
            "use": "sig", "x": text(point.x()), "y": text(point.y()) }] });
        Ok(Self {
            key: jsonwebtoken::EncodingKey::from_ec_pem(pem.as_bytes())?,
            jwks: jwks.to_string(),
        })
    }

    pub fn token(&self, user: &User) -> Result<String, Failure> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let mut claims = json!({ "iss": ISSUER, "aud": "live-check", "iat": now,
            "exp": now + 86_400, "roles": [user.role] });
        for (claim, name) in [
            ("sub", "x-user-id"),
            ("org_id", "x-org-id"),
            ("email", "x-email"),
        ] {
            if let Some(value) = user.claims.get(name) {
                claims[claim] = json!(value);
            }
        }
        let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
        header.kid = Some("check".into());
        Ok(jsonwebtoken::encode(&header, &claims, &self.key)?)
    }
}

/// One query over HTTP: the body of its answer.
pub async fn fresh(
    http: &reqwest::Client,
    origin: &str,
    token: &str,
    query: &str,
    variables: &Value,
) -> Result<Value, Failure> {
    let response = ask(http, origin, token, query, variables).await?;
    let status = response.status();
    let text = response.text().await?;
    serde_json::from_str(&text).map_err(|_| format!("{status}: {text}").into())
}

/// What the origin, or a gateway, says to one who asks for a query's versions.
pub async fn validate(
    http: &reqwest::Client,
    origin: &str,
    token: &str,
    query: &str,
) -> Result<Value, Failure> {
    let body = json!({ "query": format!("{{ {query} }}"),
        "extensions": { "gatewayDelivery": { "action": "validate" } } });
    let request = http.post(format!("{origin}/graphql")).bearer_auth(token);
    Ok(request.json(&body).send().await?.json().await?)
}

/// One query over HTTP: its status, headers (but the date) and body.
pub async fn whole(
    http: &reqwest::Client,
    origin: &str,
    token: &str,
    query: &str,
    variables: &Value,
) -> Result<String, Failure> {
    let response = ask(http, origin, token, query, variables).await?;
    let mut answer = response.status().to_string();
    for (name, value) in response.headers() {
        if name != "date" {
            answer += &format!("\n{name}: {value:?}");
        }
    }
    Ok(answer + "\n" + &response.text().await?)
}

async fn ask(
    http: &reqwest::Client,
    origin: &str,
    token: &str,
    query: &str,
    variables: &Value,
) -> Result<reqwest::Response, reqwest::Error> {
    http.post(format!("{origin}/graphql"))
        .bearer_auth(token)
        .json(&json!({ "query": query, "variables": variables }))
        .timeout(Duration::from_secs(60))
        .send()
        .await
}
