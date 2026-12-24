---
name: distributed-aggregate
description: Design and test #[sourced] aggregates with versioned #[event] methods, Snapshot derives, DomainState, and invariants. Use when creating, changing, or unit-testing a Distributed aggregate or its command methods.
---

# Aggregates

Scaffold a starter, then edit the model:

```bash
distributed generate aggregate Order          # writes src/models/order.rs
distributed g aggregate Order --dry-run       # preview; writes nothing
```

An aggregate is a plain struct embedding `distributed::Entity`. `#[sourced]` on
its impl turns `#[event]` methods into recorded events and generates the typed
event enum plus the `Aggregate` impl. See
`examples/quickstart/src/main.rs` and
`tests/e2e-ui/crates/todo-domain/src/models/todo.rs`.

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "todo_id")]
pub struct Todo {
    #[serde(skip, default)]
    pub entity: Entity,
    pub todo_id: String,
    pub title: String,
}

#[sourced(entity, events = "TodoEvent", aggregate_type = "todo", domain_state = TodoState)]
impl Todo {
    pub fn create(&mut self, owner_id: &str, todo_id: &str, title: &str) -> Result<(), TodoError> {
        // validate, then call the recorded event method
        self.record_created(todo_id.into(), owner_id.into(), title.into())?;
        Ok(())
    }

    #[event("todo.created", version = 1, domain)]
    fn record_created(&mut self, todo_id: String, owner_id: String, title: String) {
        self.entity.set_id(&todo_id);
        self.todo_id = todo_id;
        self.owner_id = owner_id;
        self.title = title;
    }
}
```

## Rules

- Set an explicit `aggregate_type`. The default is the Rust type name and
  changes the durable stream identity if the type is renamed.
- `#[event]` methods declare no return type and may not use `?` or `return`.
  The macro makes them return `SourcedResult`; call them with `?` from the
  public command method. Validate **before** recording.
- Event names are lowercase past-tense facts (`todo.created`). Bump `version`
  when the payload changes and add an upcaster; do not edit stored events.
- `#[derive(Snapshot)]` skips the `entity` field. Snapshots are private
  hydration caches, never published.
- `domain_state = TodoState` plus `#[event(..., domain)]` captures the outward
  occurrence projectors consume. `TodoState` is `#[domain_state(version = 1)]`.
- A rejection must not mutate state or add a pending event. `when = <expr>` is
  a successful no-op, not an error.

## Tests

Exercise the plain model. No repository, bus, handler `Context`, or async
runtime.

1. Call the command method.
2. Assert the result, the resulting fields, the domain-event name and
   `decode_body`, the record version, and `entity.new_events()`.
3. Cover every rejection: `Err`, unchanged state, no new event.
4. Replay: `entity.mark_committed()` then `distributed::hydrate`.

`distributed generate aggregate` writes those tests beside the model.
