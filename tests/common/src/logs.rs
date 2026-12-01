//! Log lines a test can assert on.
//!
//! [`Logs::dispatch`] is a subscriber that keeps every event it sees. Scope
//! it to a future with [`tracing::instrument::WithSubscriber`] (it follows
//! the future across a multi-threaded runtime's workers) or to a closure with
//! [`tracing::dispatcher::with_default`]; events from anywhere else are not
//! captured.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

use std::future::Future;

use tracing::field::{Field, Visit};
use tracing::instrument::WithSubscriber as _;
use tracing::subscriber::NoSubscriber;
pub use tracing::Level;
use tracing::{Dispatch, Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

/// One captured event: its level and every field as text. The event's own
/// text is the `message` field.
#[derive(Clone, Debug)]
pub struct LogLine {
    pub level: Level,
    pub fields: BTreeMap<String, String>,
}

impl LogLine {
    /// The value of `field`, if the event recorded it.
    pub fn field(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(String::as_str)
    }

    /// The event's text.
    pub fn message(&self) -> &str {
        self.field("message").unwrap_or_default()
    }
}

/// Every event logged while [`Logs::dispatch`] was the subscriber.
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<LogLine>>>);

impl Logs {
    pub fn new() -> Self {
        Self::default()
    }

    /// A subscriber that stores every event here.
    ///
    /// tracing caches whether each callsite is enabled, and decides it the
    /// first time the callsite is hit. While exactly one dispatcher exists it
    /// asks only the dispatcher of the thread that hit it: a test thread with
    /// no subscriber then caches the callsite as disabled, and this capture,
    /// running in parallel, never sees it. With a second dispatcher alive the
    /// cache asks every live dispatcher, so one that does nothing is kept for
    /// the rest of the process before any capture is created.
    pub fn dispatch(&self) -> Dispatch {
        static BYSTANDER: OnceLock<Dispatch> = OnceLock::new();
        BYSTANDER.get_or_init(|| Dispatch::new(NoSubscriber::default()));
        Dispatch::new(tracing_subscriber::registry().with(Capture(self.clone())))
    }

    /// Every captured line, oldest first.
    pub fn lines(&self) -> Vec<LogLine> {
        self.0.lock().unwrap().clone()
    }

    /// The captured lines whose text contains `text`.
    pub fn containing(&self, text: &str) -> Vec<LogLine> {
        self.lines()
            .into_iter()
            .filter(|line| line.message().contains(text))
            .collect()
    }
}

/// Run `future` with a fresh [`Logs`] as its subscriber; return its output
/// and every line it logged.
pub async fn capture<F: Future>(future: F) -> (F::Output, Logs) {
    let logs = Logs::new();
    let output = future.with_subscriber(logs.dispatch()).await;
    (output, logs)
}

struct Capture(Logs);

impl<S: Subscriber> Layer<S> for Capture {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.0 .0.lock().unwrap().push(LogLine {
            level: *event.metadata().level(),
            fields: fields.0,
        });
    }
}

#[derive(Default)]
struct Fields(BTreeMap<String, String>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe() {
        tracing::warn!("probe");
    }

    /// A callsite first hit on a thread with no subscriber is still captured
    /// here afterwards, even when this is the only capture alive.
    #[test]
    fn a_callsite_first_hit_on_another_thread_is_still_captured() {
        let logs = Logs::new();
        let dispatch = logs.dispatch();
        std::thread::spawn(probe).join().unwrap();
        tracing::dispatcher::with_default(&dispatch, probe);
        assert_eq!(logs.containing("probe").len(), 1, "{:?}", logs.lines());
    }
}
