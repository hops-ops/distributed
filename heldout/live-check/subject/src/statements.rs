//! The statements that this process had the database execute. The driver says
//! each one with a `tracing` event, as it does to every application that listens.
//! So an application can count what the framework executes, which shows a live
//! read that was woken and sent nothing.

use std::sync::{Mutex, MutexGuard};
use tracing::field::{Field, Visit};
use tracing::{span, Event, Metadata, Subscriber};

static EXECUTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn executed() -> MutexGuard<'static, Vec<String>> {
    EXECUTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Listen if the environment says `SUBJECT_STATEMENTS`.
pub fn listen() {
    if std::env::var_os("SUBJECT_STATEMENTS").is_some() {
        tracing::subscriber::set_global_default(Statements).expect("the only one");
    }
}

/// Those since the last call, in the order in which they ended.
pub fn take() -> Vec<String> {
    std::mem::take(&mut *executed())
}

struct Statements;

impl Subscriber for Statements {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut statement = Statement::default();
        event.record(&mut statement);
        let Statement { summary, whole } = statement;
        // The driver gives the whole only when it is more than the summary.
        let statement = if whole.trim().is_empty() {
            summary
        } else {
            whole
        };
        let statement = statement.split_whitespace().collect::<Vec<_>>().join(" ");
        executed().push(statement);
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

#[derive(Default)]
struct Statement {
    summary: String,
    whole: String,
}

impl Visit for Statement {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => self.summary = value.to_owned(),
            "db.statement" => self.whole = value.to_owned(),
            _ => {}
        }
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
}
