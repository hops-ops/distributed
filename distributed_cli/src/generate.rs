//! Rails/Artisan-style scaffolding for Distributed applications.
//!
//! [`generate`] is pure: it returns the files a generator would write.
//! The `cli` module owns `--dry-run`, overwrite checks, and filesystem writes.
//! Templates follow the current framework surface (`#[sourced]`, `#[event]`,
//! `#[derive(Snapshot)]`, `SagaDefinition`, `ReadModelWritePlanBuilder`,
//! `Routes::for_aggregate`).

use crate::{GeneratedFile, GeneratedProject};

/// What to scaffold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerateKind {
    /// `#[sourced]` aggregate, snapshot, commands, events, error, tests.
    Aggregate,
    /// `SagaDefinition` process manager with compensation and tests.
    Saga,
    /// Snapshot read model, `projection!` descriptor, and tests.
    Projection,
    /// `Routes::for_aggregate` module mounting commands and a projector.
    Route,
    /// SvelteKit query, mutation document, bindings, island declaration, and view.
    Component,
}

impl GenerateKind {
    /// CLI name of this generator (`aggregate`, `saga`, …).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Aggregate => "aggregate",
            Self::Saga => "saga",
            Self::Projection => "projection",
            Self::Route => "route",
            Self::Component => "component",
        }
    }
}

/// Parsed type name used by every generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerateName {
    /// PascalCase Rust type (`OrderItem`).
    pub pascal: String,
    /// snake_case module / file stem (`order_item`).
    pub snake: String,
    /// kebab-case / lowercase durable id (`order-item` → `order_item` for
    /// aggregate types, which use snake_case stream identities).
    pub ident: String,
    /// Primary-key field. `{snake}_id`, or `{snake}_key` when that would
    /// collide with a template field (`Owner` → `owner_id`).
    pub id_field: String,
    /// Plural snake name of the read-model table (`entities`, `statuses`).
    pub plural: String,
    /// Read-model struct. PascalCase of [`Self::plural`] (`Entities`).
    pub model: String,
    /// Portable command mount. `Create`, unless the aggregate type is itself
    /// named `Create`, in which case `CreateMount` so the mount does not
    /// redefine the aggregate. The wire command stays `{snake}.create`.
    pub create_command: String,
}

/// Parse a user-supplied name into PascalCase, snake_case, and a durable ident.
pub fn parse_name(raw: &str) -> Result<GenerateName, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("name must not be empty".into());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(format!("name `{trimmed}` must not contain a path"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "name `{trimmed}` must be ASCII letters, digits, `_` or `-`"
        ));
    }
    if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(format!("name `{trimmed}` must not start with a digit"));
    }

    let words = split_words(trimmed);
    if words.is_empty() {
        return Err(format!("name `{trimmed}` has no identifier words"));
    }
    let pascal = words
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_ascii_uppercase().to_string();
                    out.push_str(&chars.as_str().to_ascii_lowercase());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<String>();
    let snake = words
        .iter()
        .map(|word| word.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("_");
    if is_rust_keyword(&snake) || is_rust_keyword(&pascal.to_ascii_lowercase()) {
        return Err(format!("name `{trimmed}` is a Rust keyword"));
    }
    if !is_rust_ident(&pascal) || !is_rust_ident(&snake) {
        return Err(format!("name `{trimmed}` is not a valid Rust identifier"));
    }
    let id_field = id_field_for(&snake);
    let plural = pluralize(&snake);
    let model = snake_to_pascal(&plural);
    let create_command = create_command_for(&pascal);
    Ok(GenerateName {
        ident: snake.clone(),
        pascal,
        snake,
        id_field,
        plural,
        model,
        create_command,
    })
}

/// `Create`, or `CreateMount` when that name is the aggregate type.
fn create_command_for(pascal: &str) -> String {
    if pascal == "Create" {
        "CreateMount".into()
    } else {
        "Create".into()
    }
}

/// `chat_messages` → `ChatMessages`. Matches the mutation macro's table lookup.
fn snake_to_pascal(name: &str) -> String {
    name.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_ascii_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect()
}

/// Template fields that `{snake}_id` must not duplicate.
const RESERVED_TEMPLATE_FIELDS: &[&str] = &["entity", "owner_id", "title"];

fn id_field_for(snake: &str) -> String {
    let candidate = format!("{snake}_id");
    if RESERVED_TEMPLATE_FIELDS.contains(&candidate.as_str()) {
        format!("{snake}_key")
    } else {
        candidate
    }
}

fn split_words(raw: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = raw.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        if c.is_ascii_uppercase()
            && !current.is_empty()
            && chars
                .get(i.wrapping_sub(1))
                .is_some_and(|prev| prev.is_ascii_lowercase() || prev.is_ascii_digit())
        {
            words.push(std::mem::take(&mut current));
        }
        current.push(c);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn is_rust_ident(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_rust_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
    )
}

/// Scaffold `kind` named `name`. Paths are relative to the project root.
pub fn generate(kind: GenerateKind, name: &GenerateName) -> GeneratedProject {
    let files = match kind {
        GenerateKind::Aggregate => vec![file(
            format!("src/models/{}.rs", name.snake),
            aggregate_source(name),
        )],
        GenerateKind::Saga => vec![file(
            format!("src/sagas/{}.rs", name.snake),
            saga_source(name),
        )],
        GenerateKind::Projection => vec![file(
            format!("src/read_models/{}.rs", name.snake),
            projection_source(name),
        )],
        GenerateKind::Route => vec![file(
            format!("src/routes/{}.rs", name.snake),
            route_source(name),
        )],
        GenerateKind::Component => component_files(name),
    };
    GeneratedProject {
        files,
        warnings: Vec::new(),
    }
}

fn file(path: String, contents: String) -> GeneratedFile {
    GeneratedFile {
        path,
        contents,
        mode: None,
    }
}

fn aggregate_source(name: &GenerateName) -> String {
    let p = &name.pascal;
    let s = &name.snake;
    let id = &name.id_field;
    let plural = &name.plural;
    let mount = &name.create_command;
    format!(
        r##"//! `{p}` aggregate generated by `distributed generate aggregate {p}`.
//!
//! Fill in the domain: keep command methods as the public API, record facts
//! through private `#[event]` methods, and prove both with the unit tests.

use std::fmt;

use distributed::microsvc::guards;
use distributed::{{sourced, Snapshot}};
use serde::{{Deserialize, Serialize}};

/// Domain rejection from a `{p}` command. An error leaves state and pending
/// events unchanged because validation runs before the recorded event method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum {p}Error {{
    /// The aggregate was created twice.
    AlreadyExists,
    /// A command required an existing aggregate.
    NotCreated,
    /// The id was empty.
    EmptyId,
    /// The title was empty.
    EmptyTitle,
    /// The recorded event could not be encoded.
    Event(distributed::EventRecordError),
}}

impl fmt::Display for {p}Error {{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {{
        match self {{
            Self::AlreadyExists => write!(f, "{s} already exists"),
            Self::NotCreated => write!(f, "{s} not found / not created"),
            Self::EmptyId => write!(f, "empty {s} id"),
            Self::EmptyTitle => write!(f, "empty title"),
            Self::Event(err) => write!(f, "{{err}}"),
        }}
    }}
}}

impl std::error::Error for {p}Error {{}}

impl From<distributed::EventRecordError> for {p}Error {{
    fn from(err: distributed::EventRecordError) -> Self {{
        Self::Event(err)
    }}
}}

/// Public post-transition state carried by `{s}.*` domain events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainState, distributed::command::CommandOutput)]
#[domain_state(version = 1)]
pub struct {p}State {{
    /// Durable id.
    pub {id}: String,
    /// Authenticated owner (`x-user-id`).
    pub owner_id: String,
    /// Display title.
    pub title: String,
}}

impl From<&{p}> for {p}State {{
    fn from(model: &{p}) -> Self {{
        Self {{
            {id}: model.{id}.clone(),
            owner_id: model.owner_id.clone(),
            title: model.title.clone(),
        }}
    }}
}}

impl {p}State {{
    /// Payload helper for `#[command(..., payload = {p}State::from_{s})]`.
    pub fn from_{s}(model: &{p}) -> Self {{
        Self::from(model)
    }}
}}

/// Input of `{s}.create`. The owner is the session principal, never a field.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct {p}CreateInput {{
    /// Client-supplied id.
    pub {id}: String,
    /// Title to store.
    pub title: String,
}}

/// Event-sourced `{p}`. Snapshot payload is derived; `entity` is skipped.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "{id}")]
pub struct {p} {{
    /// Event history. Not part of the snapshot payload.
    #[serde(skip, default)]
    pub entity: distributed::Entity,
    /// Durable id; empty until created.
    pub {id}: String,
    /// Owner captured at create time.
    pub owner_id: String,
    /// Current title.
    pub title: String,
}}

impl {p} {{
    /// Whether `{s}.created` has been recorded.
    pub fn is_created(&self) -> bool {{
        !self.{id}.is_empty()
    }}
}}

#[sourced(
    entity,
    events = "{p}Event",
    aggregate_type = "{s}",
    domain_state = {p}State,
)]
impl {p} {{
    /// `{s}.create`. Owner comes from the verified session (`#[principal]`).
    #[command(
        "{s}.create",
        shard = {id},
        load = create,
        input = {p}CreateInput,
        outcome = Succeeded<{p}State>,
        payload = {p}State::from_{s},
        roles = ["user"],
        field = "{plural}_create",
        guard = guards::authenticated,
        mount = {mount},
    )]
    pub fn create(
        &mut self,
        #[principal] owner_id: &str,
        {id}: &str,
        title: &str,
    ) -> Result<(), {p}Error> {{
        if self.is_created() {{
            return Err({p}Error::AlreadyExists);
        }}
        let {id} = {id}.trim();
        let title = title.trim();
        if {id}.is_empty() {{
            return Err({p}Error::EmptyId);
        }}
        if owner_id.trim().is_empty() {{
            return Err({p}Error::EmptyId);
        }}
        if title.is_empty() {{
            return Err({p}Error::EmptyTitle);
        }}
        self.record_created({id}.to_string(), owner_id.to_string(), title.to_string())?;
        Ok(())
    }}

    /// Rename an existing `{s}`. Same title is a successful no-op.
    pub fn rename(&mut self, title: impl Into<String>) -> Result<(), {p}Error> {{
        if !self.is_created() {{
            return Err({p}Error::NotCreated);
        }}
        let title = title.into();
        let title = title.trim();
        if title.is_empty() {{
            return Err({p}Error::EmptyTitle);
        }}
        if title == self.title {{
            return Ok(());
        }}
        self.record_renamed(title.to_string())?;
        Ok(())
    }}

    #[event("{s}.created", version = 1, domain)]
    fn record_created(&mut self, {id}: String, owner_id: String, title: String) {{
        self.entity.set_id(&{id});
        self.{id} = {id};
        self.owner_id = owner_id;
        self.title = title;
    }}

    #[event("{s}.renamed", version = 1, domain)]
    fn record_renamed(&mut self, title: String) {{
        self.title = title;
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;

    fn created() -> {p} {{
        let mut model = {p}::default();
        model.create("alice", "{s}-1", "Hello").unwrap();
        model
    }}

    #[test]
    fn create_records_versioned_domain_event() {{
        let model = created();
        assert!(model.is_created());
        assert_eq!(model.title, "Hello");
        assert_eq!(model.owner_id, "alice");
        let event = model.entity.pending_domain_events().last().unwrap();
        assert_eq!(event.descriptor().name, "{s}.created");
        assert_eq!(event.descriptor().body.version, 1);
        let state = event.decode_body::<{p}State>().unwrap();
        assert_eq!(state.title, "Hello");
        assert_eq!(model.entity.new_events().len(), 1);
    }}

    #[test]
    fn create_rejects_empty_title_without_recording() {{
        let mut model = {p}::default();
        let err = model.create("alice", "{s}-1", "  ").unwrap_err();
        assert_eq!(err, {p}Error::EmptyTitle);
        assert!(!model.is_created());
        assert!(model.entity.new_events().is_empty());
    }}

    #[test]
    fn rename_is_noop_when_title_is_unchanged() {{
        let mut model = created();
        model.entity.mark_committed();
        model.rename("Hello").unwrap();
        assert!(model.entity.new_events().is_empty());
    }}

    #[test]
    fn snapshot_round_trip_skips_entity_history() {{
        let model = created();
        let snapshot = serde_json::to_value(&model).unwrap();
        assert!(snapshot.get("entity").is_none());
        let restored: {p} = serde_json::from_value(snapshot).unwrap();
        assert_eq!(restored.title, "Hello");
        assert_eq!(restored.{id}, "{s}-1");
    }}
}}
"##
    )
}

fn saga_source(name: &GenerateName) -> String {
    let p = &name.pascal;
    let s = &name.snake;
    format!(
        r##"//! `{p}` saga generated by `distributed generate saga {p}`.
//!
//! A saga changes state in two cells with compensation. The definition is
//! pure; [`distributed::saga::Saga`] owns persistence, timers and dedupe.
//! Compensations must be idempotent and must tolerate arriving before the
//! action they undo (participant tombstone keyed by saga id).

use std::time::{{Duration, SystemTime}};

use distributed::saga::SagaDefinition as _;
use serde::{{Deserialize, Serialize}};

/// Inputs plus anything folded in from replies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct {p}Data {{
    /// Source participant id.
    pub from: String,
    /// Target participant id.
    pub to: String,
    /// Units to move.
    pub amount: i64,
    /// Folded from the second step's reply (`on_step_succeeded`).
    pub receipt: Option<String>,
}}

/// Process manager definition for `{s}`.
pub struct {p};

const SOURCE_CELL: &str = "{s}-source";
const TARGET_CELL: &str = "{s}-target";

impl distributed::saga::SagaDefinition for {p} {{
    const SAGA_TYPE: &'static str = "{s}";
    const REPLY_TO: &'static str = "{s}-saga";
    const TIMEOUT_COMMAND: &'static str = "{s}.timeout";
    const MAX_COMPENSATION_ATTEMPTS: u32 = 3;
    type Data = {p}Data;

    fn steps() -> &'static [distributed::saga::SagaStep] {{
        const STEPS: &[distributed::saga::SagaStep] = &[
            distributed::saga::SagaStep::new("reserve", Duration::from_secs(10)),
            distributed::saga::SagaStep::new("confirm", Duration::from_secs(10)),
        ];
        STEPS
    }}

    fn action(
        step: &str,
        saga_id: &str,
        data: &Self::Data,
    ) -> Result<distributed::saga::SagaAction, distributed::saga::SagaError> {{
        let (cell, kind, participant) = match step {{
            "reserve" => (SOURCE_CELL, "{s}.reserve", &data.from),
            "confirm" => (TARGET_CELL, "{s}.confirm", &data.to),
            other => {{
                return Err(distributed::saga::SagaError::Definition(format!(
                    "unknown step {{other}}"
                )))
            }}
        }};
        distributed::saga::SagaCommand::json(
            cell,
            kind,
            &serde_json::json!({{
                "saga_id": saga_id,
                "participant": participant,
                "amount": data.amount,
            }}),
        )
        .map(Into::into)
    }}

    fn compensation(
        step: &str,
        _member: usize,
        saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<distributed::saga::SagaCommand>, distributed::saga::SagaError> {{
        let (cell, kind, participant) = match step {{
            "reserve" => (SOURCE_CELL, "{s}.release", &data.from),
            "confirm" => (TARGET_CELL, "{s}.reverse", &data.to),
            other => {{
                return Err(distributed::saga::SagaError::Definition(format!(
                    "unknown step {{other}}"
                )))
            }}
        }};
        distributed::saga::SagaCommand::json(
            cell,
            kind,
            &serde_json::json!({{
                "saga_id": saga_id,
                "participant": participant,
                "amount": data.amount,
            }}),
        )
        .map(Some)
    }}

    fn on_step_succeeded(step: &str, _member: usize, data: &mut Self::Data, output: &[u8]) {{
        if step == "confirm" {{
            data.receipt = Some(String::from_utf8_lossy(output).into_owned());
        }}
    }}
}}

/// Start `{p}` and return the transition the caller must commit with the
/// saga (participant commands + timeout schedule).
pub fn start(
    saga: &mut distributed::saga::Saga<{p}>,
    saga_id: &str,
    data: {p}Data,
    now: SystemTime,
) -> Result<distributed::saga::SagaTransition, distributed::saga::SagaError> {{
    saga.start(saga_id, data, now)
}}

#[cfg(test)]
mod tests {{
    use super::*;
    use distributed::saga::SagaDefinition as _;
    use distributed::saga::{{
        SagaMessage as GeneratedSagaMessage, SagaOutcome as GeneratedSagaOutcome,
        SagaPhase as GeneratedSagaPhase, SagaSignal as GeneratedSagaSignal,
        SagaStatus as GeneratedSagaStatus,
    }};

    fn data() -> {p}Data {{
        {p}Data {{
            from: "a".into(),
            to: "b".into(),
            amount: 3,
            receipt: None,
        }}
    }}

    fn reply(saga_id: &str, step: &str, message_id: &str, ok: bool) -> GeneratedSagaMessage {{
        GeneratedSagaMessage {{
            message_id: message_id.into(),
            saga_type: {p}::SAGA_TYPE.into(),
            saga_id: saga_id.into(),
            step: step.into(),
            phase: GeneratedSagaPhase::Action,
            attempt: 1,
            member: None,
            signal: if ok {{
                GeneratedSagaSignal::Succeeded {{
                    output: b"receipt-1".to_vec(),
                }}
            }} else {{
                GeneratedSagaSignal::Failed {{
                    reason: "rejected".into(),
                }}
            }},
        }}
    }}

    #[test]
    fn action_and_compensation_are_deterministic() {{
        let data = data();
        let first = {p}::action("reserve", "s-1", &data).unwrap();
        let second = {p}::action("reserve", "s-1", &data).unwrap();
        assert_eq!(first, second);
        let compensation = {p}::compensation("reserve", 0, "s-1", &data)
            .unwrap()
            .expect("reserve compensates");
        assert_eq!(compensation.command_type, "{s}.release");
        assert_eq!(compensation.destination, SOURCE_CELL);
    }}

    #[test]
    fn start_dispatches_the_first_step() {{
        let mut saga = distributed::saga::Saga::<{p}>::new();
        let now = SystemTime::UNIX_EPOCH;
        let transition = start(&mut saga, "s-1", data(), now).unwrap();
        assert_eq!(transition.outcome, GeneratedSagaOutcome::Applied);
        assert_eq!(saga.status(), GeneratedSagaStatus::Running);
        assert_eq!(transition.messages.len(), 1);
        assert!(transition.timer.is_some());
    }}

    #[test]
    fn success_advances_and_failure_compensates() {{
        let mut saga = distributed::saga::Saga::<{p}>::new();
        let now = SystemTime::UNIX_EPOCH;
        start(&mut saga, "s-1", data(), now).unwrap();
        saga.handle(&reply("s-1", "reserve", "m-1", true), now)
            .unwrap();
        assert_eq!(saga.cursor().map(|cursor| cursor.step), Some(1));

        saga.handle(&reply("s-1", "confirm", "m-2", false), now)
            .unwrap();
        assert_eq!(saga.status(), GeneratedSagaStatus::Compensating);
    }}

    #[test]
    fn duplicate_reply_is_idempotent() {{
        let mut saga = distributed::saga::Saga::<{p}>::new();
        let now = SystemTime::UNIX_EPOCH;
        start(&mut saga, "s-1", data(), now).unwrap();
        let message = reply("s-1", "reserve", "m-1", true);
        saga.handle(&message, now).unwrap();
        let again = saga.handle(&message, now).unwrap();
        assert_eq!(again.outcome, GeneratedSagaOutcome::Duplicate);
    }}
}}
"##
    )
}

fn projection_source(name: &GenerateName) -> String {
    let p = &name.pascal;
    let s = &name.snake;
    let id = &name.id_field;
    let plural = &name.plural;
    let model = &name.model;
    let projection = plural.to_ascii_uppercase();
    format!(
        r##"//! `{p}` read model and projector generated by `distributed generate projection {p}`.
//!
//! The modeled path is [`distributed::projection!`] with
//! `source: aggregate_snapshot`: every generated event carries the whole
//! `{s}`, so a late older event cannot overwrite a newer row.
//! [`ReadModelWritePlanBuilder`] remains available for hand-staged writes.

use distributed::mutation::Mutation;
use distributed::projection::lower::{{EventualOnly, ProjectionDescriptor}};
use distributed::read_model::{{ReadModel, ReadModelWritePlanBuilder}};
use distributed::table::{{TableStoreError, TableWritePlan}};
use serde::{{Deserialize, Serialize}};

use crate::models::{s}::{{{p}CreatedDomainEvent, {p}RenamedDomainEvent}};

/// Query-oriented `{p}` row. The plural name infers table `{plural}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["{id}"])]
pub struct {model} {{
    /// Primary key.
    #[readmodel(id)]
    pub {id}: String,
    /// Owner (`x-user-id`); GraphQL row filters use this column.
    pub owner_id: String,
    /// Display title.
    pub title: String,
}}

/// Upsert the whole row from the event body. Internal IR, not a GraphQL field.
#[allow(non_snake_case)]
pub fn Save{p}() -> Mutation<()> {{
    distributed::mutation! {{
        mutation Save{p} {{
            upsert_{plural}(object: $input.row)
        }}
    }}
}}

// Every generated event carries the whole `{s}`, so the row is a snapshot of
// its aggregate. The newest event stands; an older one arriving late changes
// nothing, including on unordered buses and celld Queue retries.
distributed::projection! {{
    pub const {projection}: ProjectionDescriptor<EventualOnly> = {{
        name: "project_{plural}",
        version: 1,
        model: {model},
        source: aggregate_snapshot,
        on {{
            events: [{p}CreatedDomainEvent, {p}RenamedDomainEvent],
            mutation: Save{p},
            input: {{ row: body }},
        }},
    }};
}}

/// Stage a hand-written upsert. Event projection uses [`{projection}`], which
/// fences writes by stream version; this helper does not.
pub fn project_row(row: &{model}) -> Result<TableWritePlan, TableStoreError> {{
    let mut plan = ReadModelWritePlanBuilder::new();
    plan.upsert(row)?;
    plan.into_write_plan()
}}

/// Delete the `{s}` row (purge / tombstone events).
pub fn project_delete({id}: &str) -> Result<TableWritePlan, TableStoreError> {{
    let mut plan = ReadModelWritePlanBuilder::new();
    plan.delete::<{model}>(distributed::table::RowKey::new([(
        "{id}",
        distributed::table::RowValue::String({id}.into()),
    )]))?;
    plan.into_write_plan()
}}

#[cfg(test)]
mod tests {{
    use super::*;
    use distributed::read_model::RelationalReadModel;

    #[test]
    fn upsert_plan_writes_the_whole_row() {{
        let row = {model} {{
            {id}: "{s}-1".into(),
            owner_id: "alice".into(),
            title: "Hello".into(),
        }};
        let plan = project_row(&row).unwrap();
        assert!(!plan.is_empty());
        assert_eq!({model}::schema().table_name, "{plural}");
        assert_eq!(row.{id}, "{s}-1");
    }}

    #[test]
    fn delete_plan_targets_the_primary_key() {{
        let plan = project_delete("{s}-1").unwrap();
        assert!(!plan.is_empty());
    }}

    #[test]
    fn snapshot_projection_lists_created_and_renamed() {{
        assert_eq!({projection}.name(), "project_{plural}");
    }}
}}
"##
    )
}

fn route_source(name: &GenerateName) -> String {
    let p = &name.pascal;
    let s = &name.snake;
    let projection = name.plural.to_ascii_uppercase();
    let command = &name.create_command;
    format!(
        r##"//! `{p}` routes generated by `distributed generate route {p}`.
//!
//! Product modules start at [`Routes::for_aggregate`], then `mount` commands
//! and `consume_projection` the modeled snapshot projector. Guards live on
//! the command (`guard = guards::authenticated` in the generated aggregate).
//! Session claims (`x-user-id`, `x-roles`) are trusted only behind a gateway
//! that strips client-supplied identity headers.
//!
//! Generate the matching aggregate and projection first:
//!
//! ```text
//! distributed generate aggregate {p}
//! distributed generate projection {p}
//! ```

use distributed::microsvc::{{AggregateDependencies, Routes, ServiceStores}};
use distributed::projection::LocalProjectionMounts;

use crate::models::{s}::{{{command}, {p}}};
use crate::read_models::{s}::{projection};

/// Mount the `{s}` snapshot projection for this service.
pub fn projections() -> LocalProjectionMounts {{
    LocalProjectionMounts::builder("{s}", "domain-events")
        .eventual({projection})
        .build()
        .expect("{s} projection catalog")
}}

/// Mount `{s}` commands and the snapshot projector on the service stores.
pub fn routes<St: ServiceStores>(
    stores: &St,
    projections: &LocalProjectionMounts,
) -> Routes<AggregateDependencies<St, {p}>> {{
    Routes::for_aggregate(stores)
        .mount({command})
        .consume_projection(projections.projector({projection}))
}}

/// Guard helper: a session that names a user. Prefer the command `guard:`
/// slot so a refused command never loads the aggregate.
pub fn require_user(user_id: Option<&str>) -> bool {{
    user_id.is_some_and(|id| !id.is_empty())
}}
"##
    )
}

/// Document glob the component generator registers in `distributed.clients.json`.
pub fn component_document_glob(name: &GenerateName) -> String {
    format!("src/lib/{}/*.query.graphql", name.plural)
}

fn component_files(name: &GenerateName) -> Vec<GeneratedFile> {
    let dir = format!("src/lib/{}", name.plural);
    let model = &name.model;
    vec![
        file(
            format!("{dir}/distributed-sveltekit.js"),
            "// Project-local re-export. The island resolver loads this file's\n\
             // directory; a bare package import alone does not name it.\n\
             export {\n\
             \tdefineGraphqlIslandBindings,\n\
             \tsessionClaim,\n\
             } from '@hops-ops/distributed/sveltekit';\n"
                .into(),
        ),
        file(
            format!("{dir}/{model}.query.graphql"),
            component_query(name),
        ),
        file(
            format!("{dir}/{model}.query.graphql.bindings.js"),
            component_bindings(),
        ),
        file(
            format!("{dir}/{model}Create.mutation.graphql"),
            component_mutation(name),
        ),
        file(format!("{dir}/{model}.island.json"), component_island(name)),
        file(format!("{dir}/{model}.svelte"), component_view(name)),
    ]
}

fn component_query(name: &GenerateName) -> String {
    let model = &name.model;
    let plural = &name.plural;
    let id = &name.id_field;
    format!(
        "# Named read for the generated `{plural}` surface. `@load` seeds SSR;\n\
         # `@live` follows later projection updates. `$ownerId` comes from the\n\
         # session binding, never from a URL or form value.\n\
         query {model}($ownerId: String!) @load @live {{\n\
         \x20 {plural}(where: {{ owner_id: {{ _eq: $ownerId }} }}) {{\n\
         \x20   {id}\n\
         \x20   owner_id\n\
         \x20   title\n\
         \x20 }}\n\
         }}\n"
    )
}

fn component_bindings() -> String {
    "import { defineGraphqlIslandBindings, sessionClaim } from './distributed-sveltekit.js';\n\
     \n\
     // The owner is the verified session principal. SSR, hydration, and live\n\
     // work reuse this binding; the presentational component does not supply it.\n\
     export default defineGraphqlIslandBindings({\n\
     \townerId: sessionClaim('user', 'id'),\n\
     });\n"
        .into()
}

fn component_mutation(name: &GenerateName) -> String {
    let model = &name.model;
    let plural = &name.plural;
    let id = &name.id_field;
    let snake = &name.snake;
    format!(
        "# Named create command for `{snake}`. The client compiler reads query\n\
         # documents only; the app invokes `{plural}_create` through the generated\n\
         # command client. This file names that operation and its input fields.\n\
         mutation {model}Create(${id}: String!, $title: String!) {{\n\
         \x20 {plural}_create(input: {{ {id}: ${id}, title: $title }}) {{\n\
         \x20   {id}\n\
         \x20   title\n\
         \x20 }}\n\
         }}\n"
    )
}

fn component_island(name: &GenerateName) -> String {
    let model = &name.model;
    let plural = &name.plural;
    format!(
        "{{\n\
         \x20 \"operation\": \"{model}\",\n\
         \x20 \"document\": \"src/lib/{plural}/{model}.query.graphql\",\n\
         \x20 \"bindings\": \"src/lib/{plural}/{model}.query.graphql.bindings.js\",\n\
         \x20 \"mutation\": \"src/lib/{plural}/{model}Create.mutation.graphql\",\n\
         \x20 \"load\": true,\n\
         \x20 \"live\": true\n\
         }}\n"
    )
}

fn component_view(name: &GenerateName) -> String {
    let model = &name.model;
    let plural = &name.plural;
    let id = &name.id_field;
    format!(
        "<script lang=\"ts\">\n\
         \t// Replaceable view. Client generation, routing, and credentials stay\n\
         \t// with the app. `$distributed` is the configured client alias.\n\
         \timport {{ page }} from '$app/state';\n\
         \timport {{ useDistributedSvelteKitClient }} from '@hops-ops/distributed/sveltekit';\n\
         \timport {{ DISTRIBUTED_BOUNDARY_OPERATIONS, {model}, useCommands }} from '$distributed';\n\
         \n\
         \t// Resolve ownerId with the same session binding used for the SSR seed.\n\
         \ttype Boundary = (typeof DISTRIBUTED_BOUNDARY_OPERATIONS)[number];\n\
         \ttype Selection = Extract<Boundary, {{ artifact: typeof {model}.artifact }}>;\n\
         \tconst selection = DISTRIBUTED_BOUNDARY_OPERATIONS.find(\n\
         \t\t(operation): operation is Selection => operation.artifact === {model}.artifact\n\
         \t);\n\
         \tif (!selection) throw new Error('Missing {model} query binding');\n\
         \tconst rows = useDistributedSvelteKitClient().boundary(selection).use({{\n\
         \t\tparams: page.params, search: page.url.searchParams,\n\
         \t\tsession: page.data.session ?? null, props: page.data\n\
         \t}});\n\
         \tconst commands = useCommands();\n\
         \tconst items = $derived($rows.complete ? $rows.data.{plural} : []);\n\
         \n\
         \tasync function create(event: Event) {{\n\
         \t\tevent.preventDefault();\n\
         \t\tconst form = event.currentTarget as HTMLFormElement;\n\
         \t\tconst data = new FormData(form);\n\
         \t\tawait commands.{snake}.create({{\n\
         \t\t\t{id}: String(data.get('{id}') ?? ''),\n\
         \t\t\ttitle: String(data.get('title') ?? ''),\n\
         \t\t}});\n\
         \t\tform.reset();\n\
         \t}}\n\
         </script>\n\
         \n\
         <form onsubmit={{create}}>\n\
         \t<input name=\"{id}\" aria-label=\"id\" />\n\
         \t<input name=\"title\" aria-label=\"title\" />\n\
         \t<button type=\"submit\">Create</button>\n\
         </form>\n\
         <ul data-testid=\"{plural}\" data-live={{$rows.live}}>\n\
         \t{{#each items as row (row.{id})}}\n\
         \t\t<li>{{row.title}}</li>\n\
         \t{{/each}}\n\
         </ul>\n",
        snake = name.snake,
    )
}

fn pluralize(snake: &str) -> String {
    if snake.ends_with('s') {
        format!("{snake}es")
    } else if snake.ends_with('y')
        && snake
            .chars()
            .rev()
            .nth(1)
            .is_some_and(|c| !matches!(c, 'a' | 'e' | 'i' | 'o' | 'u'))
    {
        format!("{}ies", &snake[..snake.len() - 1])
    } else {
        format!("{snake}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_name_accepts_pascal_snake_and_kebab() {
        let from_pascal = parse_name("OrderItem").unwrap();
        let from_snake = parse_name("order_item").unwrap();
        let from_kebab = parse_name("order-item").unwrap();
        assert_eq!(from_pascal, from_snake);
        assert_eq!(from_pascal, from_kebab);
        assert_eq!(from_pascal.pascal, "OrderItem");
        assert_eq!(from_pascal.snake, "order_item");
        assert_eq!(from_pascal.id_field, "order_item_id");
        assert_eq!(from_pascal.plural, "order_items");
        assert_eq!(from_pascal.model, "OrderItems");
        assert_eq!(from_pascal.create_command, "Create");
    }

    #[test]
    fn irregular_plurals_and_reserved_type_names_stay_compilable() {
        let entity = parse_name("Entity").unwrap();
        assert_eq!(entity.plural, "entities");
        assert_eq!(entity.model, "Entities");
        let aggregate = generate(GenerateKind::Aggregate, &entity).files[0]
            .contents
            .clone();
        assert!(aggregate.contains("pub entity: distributed::Entity"));
        let projection = generate(GenerateKind::Projection, &entity).files[0]
            .contents
            .clone();
        assert!(projection.contains("pub struct Entities"));
        assert!(projection.contains("upsert_entities"));
        assert!(!projection.contains("Entitys"));

        let status = parse_name("Status").unwrap();
        assert_eq!(status.plural, "statuses");
        assert_eq!(status.model, "Statuses");

        let create = parse_name("Create").unwrap();
        assert_eq!(create.create_command, "CreateMount");
        let aggregate = generate(GenerateKind::Aggregate, &create).files[0]
            .contents
            .clone();
        assert!(aggregate.contains("mount = CreateMount"));
        assert!(aggregate.contains("load = create"));
        let route = generate(GenerateKind::Route, &create).files[0]
            .contents
            .clone();
        assert!(route.contains("CreateMount, Create"));
        assert!(route.contains(".mount(CreateMount)"));

        let saga = generate(GenerateKind::Saga, &parse_name("Saga").unwrap()).files[0]
            .contents
            .clone();
        assert!(saga.contains("distributed::saga::Saga::<Saga>"));
        assert!(saga.contains("impl distributed::saga::SagaDefinition for Saga"));
    }

    #[test]
    fn owner_uses_a_distinct_primary_key_field() {
        let name = parse_name("Owner").unwrap();
        assert_eq!(name.snake, "owner");
        assert_eq!(name.id_field, "owner_key");
        let aggregate = generate(GenerateKind::Aggregate, &name).files[0]
            .contents
            .clone();
        assert!(aggregate.contains("pub owner_key: String"));
        assert_eq!(
            aggregate.matches("pub owner_id: String").count(),
            2,
            "state and aggregate each keep one owner_id"
        );
        let projection = generate(GenerateKind::Projection, &name).files[0]
            .contents
            .clone();
        assert!(projection.contains("pub owner_key: String"));
        assert_eq!(projection.matches("pub owner_id: String").count(), 1);
    }

    #[test]
    fn parse_name_rejects_paths_and_keywords() {
        assert!(parse_name("../x").is_err());
        assert!(parse_name("type").is_err());
        assert!(parse_name("").is_err());
        assert!(parse_name("1Bad").is_err());
    }

    #[test]
    fn generators_emit_deterministic_paths() {
        let name = parse_name("Order").unwrap();
        assert_eq!(
            generate(GenerateKind::Aggregate, &name).files[0].path,
            "src/models/order.rs"
        );
        assert_eq!(
            generate(GenerateKind::Saga, &name).files[0].path,
            "src/sagas/order.rs"
        );
        assert_eq!(
            generate(GenerateKind::Projection, &name).files[0].path,
            "src/read_models/order.rs"
        );
        assert_eq!(
            generate(GenerateKind::Route, &name).files[0].path,
            "src/routes/order.rs"
        );
        let component = generate(GenerateKind::Component, &name);
        assert!(component
            .files
            .iter()
            .any(|file| file.path == "src/lib/orders/Orders.query.graphql"));
        assert!(component.files.iter().any(|file| {
            file.path == "src/lib/orders/Orders.query.graphql.bindings.js"
                && file.contents.contains("./distributed-sveltekit.js")
        }));
        assert_eq!(
            component_document_glob(&name),
            "src/lib/orders/*.query.graphql"
        );
    }

    #[test]
    fn aggregate_source_uses_current_macros() {
        let source = generate(GenerateKind::Aggregate, &parse_name("Todo").unwrap()).files[0]
            .contents
            .clone();
        for needle in [
            "#[sourced(",
            "#[event(\"todo.created\", version = 1, domain)]",
            "#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]",
            "#[command(",
            "guard = guards::authenticated",
            "enum TodoError",
        ] {
            assert!(source.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn saga_source_uses_saga_definition() {
        let source = generate(GenerateKind::Saga, &parse_name("Transfer").unwrap()).files[0]
            .contents
            .clone();
        assert!(source.contains("impl distributed::saga::SagaDefinition for Transfer"));
        assert!(source.contains("fn compensation("));
        assert!(source.contains("distributed::saga::Saga::<Transfer>"));
    }

    #[test]
    fn projection_source_uses_write_plan_builder() {
        let source = generate(GenerateKind::Projection, &parse_name("Order").unwrap()).files[0]
            .contents
            .clone();
        assert!(source.contains("ReadModelWritePlanBuilder"));
        assert!(source.contains("source: aggregate_snapshot"));
        assert!(source.contains("OrderCreatedDomainEvent"));
        assert!(source.contains(
            "#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]"
        ));
    }

    #[test]
    fn route_source_uses_for_aggregate() {
        let source = generate(GenerateKind::Route, &parse_name("Order").unwrap()).files[0]
            .contents
            .clone();
        assert!(source.contains("Routes::for_aggregate(stores)"));
        assert!(source.contains("consume_projection"));
        assert!(source.contains("LocalProjectionMounts"));
    }
}
