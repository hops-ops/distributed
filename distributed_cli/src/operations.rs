//! Operator commands against a service's database: its dead letters, its
//! stopped projections and its failed outbox rows.
//!
//! Each command connects to `--database-url` (SQLite or Postgres, migrated by
//! the service; nothing here migrates) and calls the library's store
//! functions. They only read rows or change their state: a requested redrive
//! is dispatched by the running service that owns the consumer, and a
//! stopped projection is repaired by the service that owns the projector.

use std::error::Error;
use std::time::{Duration, SystemTime};

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use distributed::dead_letters::{
    DeadLetterRecord, DeadLetterStatus, DeadLetterStore, RedriveRequest,
};
use distributed::outbox::{OutboxMessage, OutboxMessageStatus};
use distributed::outbox_worker::OutboxStore;
use distributed::{PostgresRepository, RepositoryError, SqliteRepository};

/// Where the service keeps its rows.
#[derive(Args, Debug)]
pub struct DatabaseArgs {
    /// The service's database: `postgres://…` or `sqlite:…`
    #[arg(long, env = "DATABASE_URL")]
    pub database_url: String,
    /// Print JSON instead of a table
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct DeadLettersArgs {
    #[command(flatten)]
    pub database: DatabaseArgs,
    #[command(subcommand)]
    pub command: DeadLetterCommands,
}

#[derive(Subcommand, Debug)]
pub enum DeadLetterCommands {
    /// List dead letters, oldest failure first
    List {
        /// Only this status: dead, redrive_requested, redriving, redriven, discarded
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Show one dead letter, its failure and its message
    Show { id: String },
    /// Ask the service that owns the consumer to try the message again
    Redrive { id: String },
    /// Mark a dead letter as needing nothing more (it stays recorded until pruned)
    Discard { id: String },
    /// Delete redriven and discarded dead letters settled longer ago than
    /// `--older-than`; never one still to act on
    Prune {
        /// An age: a whole number and a unit, s, m, h or d (`30d`)
        #[arg(long, value_parser = parse_age)]
        older_than: Duration,
    },
}

/// `<n><unit>`, unit one of s, m, h, d.
fn parse_age(text: &str) -> Result<Duration, String> {
    let invalid = || format!("`{text}` is not an age like 90s, 15m, 12h or 30d");
    let unit = text.chars().last().ok_or_else(invalid)?;
    let seconds: u64 = match unit {
        's' => 1,
        'm' => 60,
        'h' => 60 * 60,
        'd' => 24 * 60 * 60,
        _ => return Err(invalid()),
    };
    let digits = &text[..text.len() - 1];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let count: u64 = digits.parse().map_err(|_| invalid())?;
    count
        .checked_mul(seconds)
        .map(Duration::from_secs)
        .ok_or_else(invalid)
}

#[derive(Args, Debug)]
pub struct ProjectionsArgs {
    #[command(flatten)]
    pub database: DatabaseArgs,
    #[command(subcommand)]
    pub command: ProjectionCommands,
}

#[derive(Subcommand, Debug)]
pub enum ProjectionCommands {
    /// List projections a durable failure has stopped, with their repair handles
    Stopped,
}

#[derive(Args, Debug)]
pub struct OutboxArgs {
    #[command(flatten)]
    pub database: DatabaseArgs,
    #[command(subcommand)]
    pub command: OutboxCommands,
}

#[derive(Subcommand, Debug)]
pub enum OutboxCommands {
    /// List outbox rows that failed permanently, oldest first. A failed row
    /// of a stream holds the stream's later rows until it is requeued or
    /// discarded: HOLDS names that stream (its source, and its queue for a
    /// point-to-point send).
    Failed {
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Put a failed row back in the queue with a fresh attempt count
    Requeue { message_id: String },
    /// Give up on a failed row: record it as a discarded dead letter and
    /// delete it, so the stream it held goes on without it
    Discard { message_id: String },
}

type Outcome = Result<String, Box<dyn Error>>;

enum Database {
    Sqlite(SqliteRepository),
    Postgres(PostgresRepository),
}

async fn connect(url: &str) -> Result<Database, Box<dyn Error>> {
    if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        Ok(Database::Postgres(PostgresRepository::connect(url).await?))
    } else if url.starts_with("sqlite:") {
        Ok(Database::Sqlite(SqliteRepository::connect(url).await?))
    } else {
        Err("--database-url must start with postgres://, postgresql:// or sqlite:".into())
    }
}

fn block_on<F: std::future::Future<Output = Outcome>>(work: F) -> Outcome {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(work)
}

/// Run a `dead-letters` command; returns what to print.
pub fn run_dead_letters(args: &DeadLettersArgs) -> Outcome {
    block_on(async {
        let json = args.database.json;
        match connect(&args.database.database_url).await? {
            Database::Sqlite(repo) => dead_letters(&repo.outbox_store(), &args.command, json).await,
            Database::Postgres(repo) => {
                dead_letters(&repo.outbox_store(), &args.command, json).await
            }
        }
    })
}

/// Run a `projections` command; returns what to print.
pub fn run_projections(args: &ProjectionsArgs) -> Outcome {
    block_on(async {
        let ProjectionCommands::Stopped = args.command;
        let stopped = match connect(&args.database.database_url).await? {
            Database::Sqlite(repo) => repo.stopped_projections().await?,
            Database::Postgres(repo) => repo.stopped_projections().await?,
        };
        if args.database.json {
            let rows = stopped
                .iter()
                .map(|stopped| {
                    json!({
                        "projection": stopped.projection,
                        "failure": stopped.failure,
                        "repair": stopped.repair.to_string(),
                    })
                })
                .collect::<Vec<_>>();
            return Ok(serde_json::to_string_pretty(&rows)?);
        }
        if stopped.is_empty() {
            return Ok("no projection is stopped".into());
        }
        let mut table = vec![["PROJECTION", "FAILURE", "REPAIR HANDLE"].map(String::from)];
        table.extend(stopped.iter().map(|stopped| {
            [
                stopped.projection.clone(),
                stopped.failure.clone(),
                stopped.repair.to_string(),
            ]
        }));
        Ok(format!(
            "{}\nIn the service that owns the projector, with the handle, then restart its \
             consumption:\n\
             - fix the cause and call `Service::repair_projection` to retry the input; or\n\
             - call `Service::discard_projection_input` to pass the input over: it is recorded \
             as a discarded dead letter (`distributed dead-letters show`) and the read model \
             goes without it until rebuilt. An `out_of_order_input` can only be discarded or \
             rebuilt.",
            render(&table)
        ))
    })
}

/// Run an `outbox` command; returns what to print.
pub fn run_outbox(args: &OutboxArgs) -> Outcome {
    block_on(async {
        let json = args.database.json;
        match connect(&args.database.database_url).await? {
            Database::Sqlite(repo) => outbox(&repo.outbox_store(), &args.command, json).await,
            Database::Postgres(repo) => outbox(&repo.outbox_store(), &args.command, json).await,
        }
    })
}

async fn dead_letters<S: DeadLetterStore>(
    store: &S,
    command: &DeadLetterCommands,
    json: bool,
) -> Outcome {
    let now = SystemTime::now();
    match command {
        DeadLetterCommands::List { status, limit } => {
            let status = status
                .as_deref()
                .map(str::parse::<DeadLetterStatus>)
                .transpose()?;
            let records = store.dead_letters(status, *limit).await?;
            if json {
                let rows = records.iter().map(|r| summary(r, now)).collect::<Vec<_>>();
                return Ok(serde_json::to_string_pretty(&rows)?);
            }
            if records.is_empty() {
                return Ok("no dead letters".into());
            }
            let mut table = vec![[
                "ID",
                "STATUS",
                "CONSUMER",
                "MESSAGE",
                "ATTEMPTS",
                "FAILED",
                "REQUESTED",
            ]
            .map(String::from)];
            table.extend(records.iter().map(|record| {
                let dead = &record.dead_letter;
                [
                    record.id.clone(),
                    record.status.to_string(),
                    dead.consumer.clone(),
                    dead.message.name().to_owned(),
                    dead.attempts.to_string(),
                    age(failed_at(record), now),
                    waiting_since(record)
                        .map(|at| age(at, now))
                        .unwrap_or_else(|| "-".into()),
                ]
            }));
            Ok(render(&table))
        }
        DeadLetterCommands::Show { id } => {
            let record = store
                .dead_letter(id)
                .await?
                .ok_or_else(|| format!("no dead letter `{id}`"))?;
            let detail = detail(&record, now);
            if json {
                return Ok(serde_json::to_string_pretty(&detail)?);
            }
            let Value::Object(fields) = detail else {
                unreachable!("a dead letter's detail is an object")
            };
            Ok(fields
                .iter()
                .map(|(key, value)| match value {
                    Value::String(text) => format!("{key}: {text}"),
                    other => format!("{key}: {other}"),
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        DeadLetterCommands::Redrive { id } => {
            let request = store
                .request_redrive(id)
                .await
                .map_err(|error| refused("redrive", id, error))?;
            let record = store
                .dead_letter(id)
                .await?
                .ok_or_else(|| format!("no dead letter `{id}`"))?;
            let consumer = &record.dead_letter.consumer;
            Ok(match request {
                RedriveRequest::Requested => format!(
                    "redrive requested for {id}: the running service `{consumer}` dispatches \
                     it to its consumer and records the outcome; until then it stays \
                     redrive_requested"
                ),
                RedriveRequest::AlreadyRequested => {
                    format!("a redrive of {id} is already {}", record.status)
                }
            })
        }
        DeadLetterCommands::Discard { id } => {
            store
                .discard_dead_letter(id)
                .await
                .map_err(|error| refused("discard", id, error))?;
            Ok(format!("{id} is discarded"))
        }
        DeadLetterCommands::Prune { older_than } => {
            let settled_before = now
                .checked_sub(*older_than)
                .ok_or("--older-than reaches before 1970")?;
            let pruned = store.prune_dead_letters(settled_before).await?;
            let since_ms = settled_before
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            if json {
                return Ok(serde_json::to_string_pretty(
                    &json!({ "pruned": pruned, "settled_before_ms": since_ms }),
                )?);
            }
            Ok(format!(
                "pruned {pruned} redriven or discarded dead letter(s) settled more than {} ago",
                humanize(*older_than)
            ))
        }
    }
}

fn humanize(age: Duration) -> String {
    let secs = age.as_secs();
    match secs {
        s if s % 86_400 == 0 && s > 0 => format!("{}d", s / 86_400),
        s if s % 3_600 == 0 && s > 0 => format!("{}h", s / 3_600),
        s if s % 60 == 0 && s > 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// An operator's refusal says why in the operator's terms.
fn refused(action: &str, id: &str, error: RepositoryError) -> Box<dyn Error> {
    match error {
        RepositoryError::InvalidState { actual, .. } => {
            format!("cannot {action} {id}: {actual}").into()
        }
        RepositoryError::NotFound { .. } => format!("no dead letter `{id}`").into(),
        other => other.into(),
    }
}

async fn outbox<S: OutboxStore>(store: &S, command: &OutboxCommands, json: bool) -> Outcome {
    let now = SystemTime::now();
    match command {
        OutboxCommands::Failed { limit } => {
            let failed = store
                .messages_by_status(OutboxMessageStatus::Failed, *limit)
                .await?;
            if json {
                let rows = failed.iter().map(outbox_row).collect::<Vec<_>>();
                return Ok(serde_json::to_string_pretty(&rows)?);
            }
            if failed.is_empty() {
                return Ok("no failed outbox rows".into());
            }
            let mut table = vec![
                ["ID", "EVENT", "ATTEMPTS", "CREATED", "HOLDS", "LAST ERROR"].map(String::from),
            ];
            table.extend(failed.iter().map(|message| {
                [
                    message.id.clone(),
                    message.event_type.clone(),
                    message.attempts.to_string(),
                    age(message.created_at, now),
                    held_stream(message).unwrap_or_else(|| "-".into()),
                    message.last_error.clone().unwrap_or_default(),
                ]
            }));
            Ok(render(&table))
        }
        OutboxCommands::Requeue { message_id } => {
            store
                .requeue_failed(message_id)
                .await
                .map_err(|error| match error {
                    RepositoryError::InvalidState { actual, .. } => {
                        format!("cannot requeue {message_id}: it is {actual}, not failed").into()
                    }
                    RepositoryError::NotFound { .. } => {
                        format!("no outbox row `{message_id}`").into()
                    }
                    other => Box::<dyn Error>::from(other),
                })?;
            Ok(format!(
                "{message_id} is pending again; the service's outbox worker publishes it"
            ))
        }
        OutboxCommands::Discard { message_id } => {
            let id = store
                .discard_failed(message_id)
                .await
                .map_err(|error| match error {
                    RepositoryError::InvalidState { actual, .. } => {
                        format!("cannot discard {message_id}: it is {actual}, not failed").into()
                    }
                    RepositoryError::NotFound { .. } => {
                        format!("no outbox row `{message_id}`").into()
                    }
                    other => Box::<dyn Error>::from(other),
                })?;
            if json {
                return Ok(serde_json::to_string_pretty(
                    &json!({ "message_id": message_id, "dead_letter": id }),
                )?);
            }
            Ok(format!(
                "{message_id} is discarded, recorded as dead letter {id}; its stream goes on"
            ))
        }
    }
}

fn outbox_row(message: &OutboxMessage) -> Value {
    json!({
        "id": message.id,
        "event_type": message.event_type,
        "attempts": message.attempts,
        "created_at_ms": millis(message.created_at),
        "holds_stream": held_stream(message),
        "last_error": message.last_error,
    })
}

/// The aggregate stream a failed row holds: the outbox claims none of the
/// stream's later rows until this one is requeued and published, or
/// discarded.
fn held_stream(message: &OutboxMessage) -> Option<String> {
    message.source_stream()
}

fn failed_at(record: &DeadLetterRecord) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(record.dead_letter.failed_at_ms)
}

/// When a redrive that has not finished was requested: what `list` ages, so
/// a request no running service picks up is visible.
fn waiting_since(record: &DeadLetterRecord) -> Option<SystemTime> {
    matches!(
        record.status,
        DeadLetterStatus::RedriveRequested | DeadLetterStatus::Redriving
    )
    .then_some(record.redrive_requested_at)
    .flatten()
}

fn summary(record: &DeadLetterRecord, now: SystemTime) -> Value {
    let dead = &record.dead_letter;
    json!({
        "id": record.id,
        "status": record.status.as_str(),
        "consumer": dead.consumer,
        "subscriber": dead.subscriber,
        "message_name": dead.message.name(),
        "message_id": dead.message.id(),
        "attempts": dead.attempts,
        "failed_at_ms": dead.failed_at_ms,
        "redrive_requested_at_ms": record.redrive_requested_at.map(millis),
        "redrive_waiting_seconds": waiting_since(record).map(|at| elapsed(at, now).as_secs()),
    })
}

fn detail(record: &DeadLetterRecord, now: SystemTime) -> Value {
    let dead = &record.dead_letter;
    let message = &dead.message;
    let mut detail = summary(record, now);
    let fields = detail.as_object_mut().expect("summary is an object");
    fields.insert("error_kind".into(), json!(dead.error_kind.as_str()));
    fields.insert("reason".into(), json!(dead.reason));
    fields.insert("redrives".into(), json!(record.redrives));
    fields.insert("recorded_at_ms".into(), json!(millis(record.recorded_at)));
    fields.insert(
        "redriven_at_ms".into(),
        json!(record.redriven_at.map(millis)),
    );
    fields.insert(
        "discarded_at_ms".into(),
        json!(record.discarded_at.map(millis)),
    );
    fields.insert("message_kind".into(), json!(message.kind.as_str()));
    fields.insert("content_type".into(), json!(message.content_type));
    fields.insert("metadata".into(), json!(message.metadata));
    fields.insert(
        "payload".into(),
        match std::str::from_utf8(&message.payload) {
            Ok(text) => json!(text),
            Err(_) => json!(format!("<{} bytes, not UTF-8>", message.payload.len())),
        },
    );
    if dead.subscriber.is_some() {
        fields.insert(
            "note".into(),
            json!("a projector's dead letter is never redriven: repair the stopped projection"),
        );
    }
    detail
}

fn millis(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn elapsed(at: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(at).unwrap_or_default()
}

/// `45s ago`, `12m ago`, `3h ago`, `2d ago`.
fn age(at: SystemTime, now: SystemTime) -> String {
    let seconds = elapsed(at, now).as_secs();
    let (value, unit) = match seconds {
        0..=59 => (seconds, "s"),
        60..=3_599 => (seconds / 60, "m"),
        3_600..=86_399 => (seconds / 3_600, "h"),
        _ => (seconds / 86_400, "d"),
    };
    format!("{value}{unit} ago")
}

fn render<const N: usize>(rows: &[[String; N]]) -> String {
    let widths: Vec<usize> = (0..N)
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_row_of_a_stream_names_the_stream_it_holds() {
        let mut message = OutboxMessage::create("m-1", "order.placed", Vec::new()).unwrap();
        assert_eq!(held_stream(&message), None);
        assert_eq!(outbox_row(&message)["holds_stream"], Value::Null);
        message.source_aggregate_type = Some("order".into());
        message.source_aggregate_id = Some("o-1".into());
        message.source_sequence = Some(3);
        message.source_ordinal = 1;
        assert_eq!(held_stream(&message).as_deref(), Some("order/o-1 from 3.1"));
        assert_eq!(outbox_row(&message)["holds_stream"], "order/o-1 from 3.1");
        message.destination = Some("billing".into());
        assert_eq!(
            held_stream(&message).as_deref(),
            Some("order/o-1 from 3.1 to billing")
        );
        message.source_sequence = None;
        assert_eq!(
            held_stream(&message),
            None,
            "an unsequenced row holds nothing"
        );
    }

    #[test]
    fn an_age_is_a_whole_number_and_a_unit() {
        assert_eq!(parse_age("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(parse_age("15m"), Ok(Duration::from_secs(900)));
        assert_eq!(parse_age("12h"), Ok(Duration::from_secs(43_200)));
        assert_eq!(parse_age("30d"), Ok(Duration::from_secs(2_592_000)));
        assert_eq!(parse_age("0s"), Ok(Duration::ZERO));
        for bad in [
            "",
            "d",
            "30",
            "30w",
            "-1d",
            "+1d",
            "1.5h",
            " 1d",
            "18446744073709551615d",
        ] {
            assert!(parse_age(bad).is_err(), "{bad:?}");
        }
    }
}
