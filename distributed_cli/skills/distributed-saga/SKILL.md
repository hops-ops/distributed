---
name: distributed-saga
description: Orchestrate multi-cell workflows with SagaDefinition, SagaRunner, compensating commands, outbox publication, and idempotent replies. Use when a change must span cells or needs rollback.
---

# Sagas

Scaffold a starter:

```bash
distributed generate saga Transfer
distributed g saga Transfer --dry-run
```

A cell has one atomic boundary. Work that must change two cells (transfer,
settlement) is a **saga**: ordered steps, each a command to one cell, with a
compensating command per step. Reacting to events from several streams in any
order is a process manager — an ordinary aggregate fed by event handlers — not
this module. See `docs/coordination-primitives.md` and
`tests/services/saga_transfer`.

```rust
impl SagaDefinition for Transfer {
    const SAGA_TYPE: &'static str = "bank.transfer";
    const REPLY_TO: &'static str = "transfer-saga";
    const TIMEOUT_COMMAND: &'static str = "bank.transfer.timeout";
    type Data = TransferData;
    fn steps() -> &'static [SagaStep] { /* ordered SagaStep::new */ }
    fn action(step: &str, id: &str, data: &TransferData) -> Result<SagaAction, SagaError> {
        SagaCommand::json(&data.from_cell, "wallet.debit", &payload)?.into()
    }
    fn compensation(step: &str, member: usize, id: &str, data: &TransferData)
        -> Result<Option<SagaCommand>, SagaError> { /* refund / reverse */ }
}
```

`Saga<D>` is an ordinary event-sourced aggregate. `Saga::start` / `handle`
record events and **return** the participant `OutboxMessage`s and the timeout
`Schedule` to commit in the same batch. `SagaRunner` does that commit.

## Rules

- `action`, `compensation`, and `on_step_succeeded` must be deterministic:
  they run again on replay.
- Compensations are idempotent and must tolerate arriving before (or instead
  of) the action. The participant records a tombstone keyed by saga id so a
  late action is rejected. A timeout means the outcome is unknown, so the
  timed-out step is compensated too.
- Participants reply with `SagaReply` (`succeeded` / `failed`) to
  `REPLY_TO`. Feed replies to `Saga::handle` / `SagaRunner::handle`.
- Timeouts fire `TIMEOUT_COMMAND` through `SagaTimeouts`, mounted on a
  service whose repository fires schedules (`ScheduleWorker::attach`).
- Command ids are deterministic (`type:id:step:phase:attempt`). Participants
  dedupe on the command ledger; the saga dedupes reply message ids
  (`SagaOutcome::Duplicate`).
- Publish through the outbox in the same commit as the saga events. Do not
  send participant commands from the definition itself.

## Tests

Unit-test the definition and the in-memory `Saga<D>` without a broker:

- `action` / `compensation` are stable for the same inputs
- `start` yields `Running`, one outbound command, and a timer
- a failed reply enters `Compensating`
- a redelivered reply is `Duplicate`
