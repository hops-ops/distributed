//! `distributed dead-letters | projections | outbox` against a database a
//! service wrote: the commands only read rows or change their state, and say
//! why when they refuse.
//!
//! Runs on a SQLite file, and on a throwaway schema of the Postgres database
//! at `DATABASE_URL` when it is set (CI and `make test-local` set it).

use std::process::{Command, Output};

use distributed::bus::{DeadLetter, Message, MessageKind, TransportErrorKind};
use distributed::dead_letters::DeadLetterStore;

fn distributed(url: &str, args: &[&str]) -> Output {
    let (group, rest) = args.split_first().expect("a command group");
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .arg(group)
        .args(["--database-url", url])
        .args(rest)
        .output()
        .expect("the CLI runs")
}

fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn refused(output: Output) -> String {
    assert!(
        !output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stderr).unwrap()
}

fn dead_letter(run: &str, consumer: &str, subscriber: Option<&str>) -> DeadLetter {
    DeadLetter {
        message: Message::new(
            "order.placed",
            MessageKind::Event,
            br#"{"order":"o-1"}"#.to_vec(),
        )
        .with_id(format!("evt-{run}")),
        reason: "transport error (permanent): the order cannot be placed".into(),
        consumer: consumer.into(),
        subscriber: subscriber.map(Into::into),
        error_kind: TransportErrorKind::Permanent,
        attempts: 3,
        failed_at_ms: 1_700_000_000_000,
    }
}

async fn exercise<S: DeadLetterStore>(url: &str, store: S) {
    let run = uuid::Uuid::new_v4().simple().to_string();
    let handler = dead_letter(&run, &format!("orders-{run}"), None);
    let projector = dead_letter(&run, &format!("orders-{run}-summary"), Some("summary"));
    for dead in [&handler, &projector] {
        assert!(store.record_dead_letter(&dead.id(), dead).await.unwrap());
    }
    let (id, projector_id) = (handler.id(), projector.id());

    let listed = ok(distributed(
        url,
        &["dead-letters", "list", "--limit", "100000"],
    ));
    let row = listed
        .lines()
        .find(|line| line.starts_with(&id))
        .unwrap_or_else(|| panic!("{listed}"));
    assert!(
        row.contains(" dead ") && row.contains("order.placed"),
        "{row}"
    );
    assert!(row.trim_end().ends_with('-'), "not requested: {row}");

    let shown = ok(distributed(url, &["dead-letters", "show", &id]));
    assert!(
        shown.contains("reason: transport error (permanent): the order cannot be placed"),
        "{shown}"
    );
    assert!(shown.contains(r#"payload: {"order":"o-1"}"#), "{shown}");

    let requested = ok(distributed(url, &["dead-letters", "redrive", &id]));
    assert!(requested.contains("redrive requested"), "{requested}");
    let again = ok(distributed(url, &["dead-letters", "redrive", &id]));
    assert!(again.contains("already redrive_requested"), "{again}");

    // A request no running service picked up shows how long it has waited.
    let listed = ok(distributed(
        url,
        &[
            "dead-letters",
            "list",
            "--status",
            "redrive_requested",
            "--limit",
            "100000",
        ],
    ));
    let row = listed
        .lines()
        .find(|line| line.starts_with(&id))
        .unwrap_or_else(|| panic!("{listed}"));
    assert!(row.trim_end().ends_with("s ago"), "{row}");
    let json: serde_json::Value = serde_json::from_str(&ok(distributed(
        url,
        &[
            "dead-letters",
            "--json",
            "list",
            "--status",
            "redrive_requested",
            "--limit",
            "100000",
        ],
    )))
    .unwrap();
    let row = json
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id.as_str())
        .unwrap();
    assert!(row["redrive_waiting_seconds"].is_u64(), "{row}");

    let projector_refusal = refused(distributed(
        url,
        &["dead-letters", "redrive", &projector_id],
    ));
    assert!(
        projector_refusal.contains(&format!("cannot redrive {projector_id}"))
            && projector_refusal.contains("repair the stopped projection"),
        "{projector_refusal}"
    );

    assert!(ok(distributed(url, &["dead-letters", "discard", &id])).contains("discarded"));
    let discarded = refused(distributed(url, &["dead-letters", "redrive", &id]));
    assert!(discarded.contains("discarded"), "{discarded}");
    let missing = refused(distributed(
        url,
        &["dead-letters", "show", "no-such-dead-letter"],
    ));
    assert!(
        missing.contains("no dead letter `no-such-dead-letter`"),
        "{missing}"
    );

    // Pruning deletes only settled rows older than the cutoff: the discarded
    // row once it is old enough, never the projector's row, still `dead`.
    let kept = ok(distributed(
        url,
        &["dead-letters", "prune", "--older-than", "1d"],
    ));
    assert!(kept.starts_with("pruned 0 "), "{kept}");
    assert!(ok(distributed(url, &["dead-letters", "show", &id])).contains("discarded"));
    let pruned: serde_json::Value = serde_json::from_str(&ok(distributed(
        url,
        &["dead-letters", "--json", "prune", "--older-than", "0s"],
    )))
    .unwrap();
    assert_eq!(pruned["pruned"], 1, "{pruned}");
    let gone = refused(distributed(url, &["dead-letters", "show", &id]));
    assert!(gone.contains("no dead letter"), "{gone}");
    assert!(ok(distributed(url, &["dead-letters", "show", &projector_id])).contains("dead"));
    let bad_age = refused(distributed(
        url,
        &["dead-letters", "prune", "--older-than", "30 days"],
    ));
    assert!(bad_age.contains("is not an age"), "{bad_age}");

    // The other operator views, on a database with nothing to show.
    let requeue = refused(distributed(
        url,
        &["outbox", "requeue", &format!("missing-{run}")],
    ));
    assert!(requeue.contains("no outbox row"), "{requeue}");
    let discard = refused(distributed(
        url,
        &["outbox", "discard", &format!("missing-{run}")],
    ));
    assert!(discard.contains("no outbox row"), "{discard}");
    let stopped: serde_json::Value =
        serde_json::from_str(&ok(distributed(url, &["projections", "--json", "stopped"]))).unwrap();
    assert!(stopped.is_array(), "{stopped}");
    let failed: serde_json::Value =
        serde_json::from_str(&ok(distributed(url, &["outbox", "--json", "failed"]))).unwrap();
    assert!(failed.is_array(), "{failed}");
}

#[tokio::test]
async fn sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("service.db").display()
    );
    let repo = distributed::SqliteRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    exercise(&url, repo.outbox_store()).await;
    assert_eq!(
        ok(distributed(&url, &["projections", "stopped"])).trim(),
        "no projection is stopped"
    );
    assert_eq!(
        ok(distributed(&url, &["outbox", "failed"])).trim(),
        "no failed outbox rows"
    );
}

#[tokio::test]
async fn postgres() {
    let Some(schema) =
        common::postgres::PostgresTestSchema::create_from_env("cli_operations", "CLI operations")
            .await
    else {
        return;
    };
    let repo = schema.repository().await;
    // The CLI reaches the schema the way an operator would: through the URL.
    let base = std::env::var("DATABASE_URL").unwrap();
    let separator = if base.contains('?') { '&' } else { '?' };
    let url = format!(
        "{base}{separator}options=-c%20search_path%3D{}",
        schema.schema_name()
    );
    exercise(&url, repo.outbox_store()).await;
    assert_eq!(
        ok(distributed(&url, &["projections", "stopped"])).trim(),
        "no projection is stopped"
    );
}

#[test]
fn an_unknown_database_url_is_refused() {
    let refusal = refused(distributed(
        "mysql://localhost/app",
        &["dead-letters", "list"],
    ));
    assert!(
        refusal.contains("--database-url must start with"),
        "{refusal}"
    );
}
