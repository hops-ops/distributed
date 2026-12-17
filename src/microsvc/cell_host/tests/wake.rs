//! What a cell command writes, case by case, on the celld dispatch path
//! (`CelldOutbox::dispatch`, the one `AggregateCell::dispatch_idempotent`
//! runs on a Durable Object). The alarm is the recording slot: every `set` is
//! a durable write there. The ledger, events and outbox are the reference
//! host's tables, compared whole before and after (`durable_state`).
//!
//! The rule: a replay writes nothing; a first answer writes its ledger row;
//! only a commit with outbox or alarm rows arms the alarm.

use std::time::Duration;

use serde_json::json;

use super::super::celld_outbox::tests::{RecordingAlarm, NOW};
use super::super::{AggregateCell, CelldOutbox};
use super::{batch_command, event_count, CellItem, Create, CreateInput, CreatePayload, Publish};
use crate::bus::{Message, MessagePublisher, TransportError};
use crate::command::{typed_command, PreparedCommand, Succeeded};
use crate::microsvc::service::{CausalCommandContext, PortableCommand, Routes};
use crate::microsvc::{CausalDispatchError, CausalDispatchResult, HandlerError};

/// Accepted, and changes nothing: no event, no outbox row, no alarm.
struct Noop;

impl<D> PortableCommand<D> for Noop
where
    D: crate::microsvc::CausalRouteDependencies<Aggregate = CellItem> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<CreateInput, Succeeded<CreatePayload>>(
                "cell_item.noop",
            ))
            .guarded(
                |ctx: &CausalCommandContext<'_, CellItem>| ctx.session().user_id().is_some(),
                handle_noop,
            )
    }
}

async fn handle_noop(
    _ctx: &CausalCommandContext<'_, CellItem>,
    input: CreateInput,
) -> Result<PreparedCommand<Succeeded<CreatePayload>>, HandlerError> {
    PreparedCommand::prepare(CreatePayload { id: input.id })
        .map_err(|error| HandlerError::Other(Box::new(error)))
}

struct Accept;
impl MessagePublisher for Accept {
    async fn publish(&self, _: Message) -> Result<(), TransportError> {
        Ok(())
    }
}

fn cell(shard: &str) -> AggregateCell<CellItem> {
    AggregateCell::<CellItem>::new(shard)
        .unwrap()
        .mount(Create)
        .mount(Publish)
        .mount(Noop)
}

const PUBLISH: &str = "0190a000-0000-7000-8000-000000000500";

async fn dispatch(
    cell: &AggregateCell<CellItem>,
    alarm: &RecordingAlarm,
    command: &str,
    id: &str,
    input: serde_json::Value,
) -> Result<CausalDispatchResult, CausalDispatchError> {
    CelldOutbox::new("OUTBOX")
        .unwrap()
        .dispatch(cell, alarm, NOW, vec![batch_command(command, id, input)])
        .await
        .pop()
        .unwrap()
}

/// A cell after one published command, its outbox delivered and its alarm
/// run: nothing left for the alarm to do.
async fn settled(shard: &str) -> (AggregateCell<CellItem>, RecordingAlarm) {
    let cell = cell(shard);
    let alarm = RecordingAlarm::default();
    let input = json!({ "id": shard, "title": "once" });
    dispatch(&cell, &alarm, "cell_item.publish", PUBLISH, input)
        .await
        .unwrap();
    assert_eq!(cell.durable_outbox().unwrap().len(), 1);
    assert_eq!(alarm.writes(), 1, "a commit with an outbox row arms once");
    assert_eq!(
        *alarm.targets.lock().unwrap(),
        [CelldOutbox::new("OUTBOX").unwrap().drain_interval()]
    );
    cell.drain_outbox_with(Accept, Duration::from_secs(30), 10, 10)
        .await
        .unwrap();
    assert!(cell.durable_outbox().unwrap().is_empty());
    alarm.fire();
    (cell, alarm)
}

#[tokio::test]
async fn a_replayed_command_writes_nothing() {
    let (cell, alarm) = settled("wake-replay").await;
    let before = cell.durable_state().unwrap();
    let first = cell.durable_commands().unwrap();
    for _ in 0..5 {
        let replay = dispatch(
            &cell,
            &alarm,
            "cell_item.publish",
            PUBLISH,
            json!({ "id": "wake-replay", "title": "once" }),
        )
        .await
        .unwrap();
        assert!(replay.replayed());
        assert_eq!(replay.payload(), &json!({ "id": "wake-replay" }));
    }
    assert_eq!(alarm.writes(), 1, "a replay never arms the alarm");
    assert_eq!(*alarm.slot.lock().unwrap(), None);
    assert_eq!(cell.durable_state().unwrap(), before);
    assert_eq!(cell.durable_commands().unwrap(), first);
}

#[tokio::test]
async fn a_rejection_writes_its_answer_once_and_its_replays_write_nothing() {
    let (cell, alarm) = settled("wake-reject").await;
    let commands = cell.durable_commands().unwrap().len();
    let rejected = "0190a000-0000-7000-8000-000000000501";
    let input = json!({ "id": "wake-reject", "title": "again" });
    let first = dispatch(&cell, &alarm, "cell_item.create", rejected, input.clone())
        .await
        .unwrap_err();
    let status = first.status_code();
    assert!((400..500).contains(&status), "{first:?}");
    // The first answer is recorded: the same command ID must replay it.
    assert_eq!(cell.durable_commands().unwrap().len(), commands + 1);
    assert_eq!(alarm.writes(), 1, "a rejection does not arm the alarm");
    let before = cell.durable_state().unwrap();
    for _ in 0..5 {
        let replay = dispatch(&cell, &alarm, "cell_item.create", rejected, input.clone())
            .await
            .unwrap_err();
        assert_eq!(replay.status_code(), status);
        assert_eq!(replay.code(), first.code());
        assert_eq!(replay.client_message(), first.client_message());
    }
    assert_eq!(alarm.writes(), 1);
    assert_eq!(cell.durable_state().unwrap(), before);
}

#[tokio::test]
async fn an_accepted_command_without_outbox_or_alarm_rows_writes_only_its_answer() {
    let (cell, alarm) = settled("wake-noop").await;
    let commands = cell.durable_commands().unwrap().len();
    let events = event_count(&cell);
    let noop = "0190a000-0000-7000-8000-000000000502";
    let input = json!({ "id": "wake-noop", "title": "nothing" });
    let first = dispatch(&cell, &alarm, "cell_item.noop", noop, input.clone())
        .await
        .unwrap();
    assert!(!first.replayed());
    assert_eq!(cell.durable_commands().unwrap().len(), commands + 1);
    assert_eq!(event_count(&cell), events);
    assert!(cell.durable_outbox().unwrap().is_empty());
    let before = cell.durable_state().unwrap();
    let replay = dispatch(&cell, &alarm, "cell_item.noop", noop, input)
        .await
        .unwrap();
    assert!(replay.replayed());
    assert_eq!(replay.payload(), first.payload());
    assert_eq!(cell.durable_state().unwrap(), before);
    assert_eq!(alarm.writes(), 1, "neither the answer nor its replay arms");
}

#[tokio::test]
async fn events_without_outbox_rows_are_not_alarm_work() {
    let cell = cell("wake-unpublished");
    let alarm = RecordingAlarm::default();
    dispatch(
        &cell,
        &alarm,
        "cell_item.create",
        "0190a000-0000-7000-8000-000000000503",
        json!({ "id": "wake-unpublished", "title": "kept" }),
    )
    .await
    .unwrap();
    assert_eq!(event_count(&cell), 1);
    assert!(cell.durable_outbox().unwrap().is_empty());
    assert_eq!(alarm.writes(), 0);
}

#[tokio::test]
async fn a_failed_arm_commits_nothing_and_the_retry_succeeds() {
    let cell = cell("wake-fail");
    let failing = RecordingAlarm {
        fail: true,
        ..Default::default()
    };
    let input = json!({ "id": "wake-fail", "title": "once" });
    let error = dispatch(&cell, &failing, "cell_item.publish", PUBLISH, input.clone())
        .await
        .unwrap_err();
    assert_eq!(error.status_code(), 500, "{error:?}");
    assert_eq!(event_count(&cell), 0);
    assert!(cell.durable_outbox().unwrap().is_empty());
    assert!(!cell.command_activity().is_active());

    // The same command ID runs again once the alarm can be armed.
    let alarm = RecordingAlarm::default();
    let retried = dispatch(&cell, &alarm, "cell_item.publish", PUBLISH, input)
        .await
        .unwrap();
    assert!(!retried.replayed());
    assert_eq!(event_count(&cell), 1);
    assert_eq!(cell.durable_outbox().unwrap().len(), 1);
    assert_eq!(alarm.writes(), 1);
}

#[tokio::test]
async fn a_batch_arms_only_for_its_publishing_commit() {
    let cell = cell("wake-batch");
    let alarm = RecordingAlarm::default();
    let noop = |id| {
        batch_command(
            "cell_item.noop",
            id,
            json!({ "id": "wake-batch", "title": "nothing" }),
        )
    };
    let results = CelldOutbox::new("OUTBOX")
        .unwrap()
        .dispatch(
            &cell,
            &alarm,
            NOW,
            vec![
                noop("0190a000-0000-7000-8000-000000000504"),
                batch_command(
                    "cell_item.publish",
                    PUBLISH,
                    json!({ "id": "wake-batch", "title": "once" }),
                ),
                noop("0190a000-0000-7000-8000-000000000504"),
            ],
        )
        .await;
    assert!(!results[0].as_ref().unwrap().replayed());
    assert!(!results[1].as_ref().unwrap().replayed());
    assert!(results[2].as_ref().unwrap().replayed());
    assert_eq!(cell.durable_outbox().unwrap().len(), 1);
    assert_eq!(alarm.writes(), 1, "one arm, for the publishing commit");
}
