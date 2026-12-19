//! Shared fixture: one command, one query, one read-model resource.

use std::sync::{Arc, Mutex};

use distributed::command::{
    typed_command, CommandInput, CommandOutput, PreparedCommand, Succeeded,
};
use distributed::microsvc::{CausalCommandContext, HandlerError, Routes, Service};
use distributed::{AggregateRepository, InMemoryRepository};
use distributed_mcp::{
    BearerApiKeyAuthenticator, CommandTool, InputSchema, McpServer, QueryFn, QueryTool,
    RbacPrincipal, ReadModelResource, ResourceContents, ResourceDescriptor, ResourceFn,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Default)]
pub struct Note {
    entity: distributed::Entity,
}

impl distributed::Aggregate for Note {
    type ReplayError = String;

    fn aggregate_type() -> &'static str {
        "note"
    }

    fn entity(&self) -> &distributed::Entity {
        &self.entity
    }

    fn entity_mut(&mut self) -> &mut distributed::Entity {
        &mut self.entity
    }

    fn replay_event(&mut self, _event: &distributed::EventRecord) -> Result<(), Self::ReplayError> {
        Ok(())
    }
}

#[derive(Clone, Deserialize, CommandInput)]
pub struct CreateNote {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Serialize, CommandOutput)]
pub struct NoteCreated {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct NoteRow {
    pub id: String,
    pub title: String,
}

pub type Notes = Arc<Mutex<Vec<NoteRow>>>;

static CREATED_IDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[allow(dead_code)]
pub fn created_count(id: &str) -> usize {
    CREATED_IDS
        .lock()
        .expect("created ids")
        .iter()
        .filter(|created| created.as_str() == id)
        .count()
}

async fn create_note(
    _context: &CausalCommandContext<'_, Note>,
    input: CreateNote,
) -> Result<PreparedCommand<Succeeded<NoteCreated>>, HandlerError> {
    CREATED_IDS
        .lock()
        .expect("created ids")
        .push(input.id.clone());
    Ok(PreparedCommand::prepare(NoteCreated {
        id: input.id,
        title: input.title,
    })
    .unwrap())
}

pub fn notes_store() -> Notes {
    Arc::new(Mutex::new(Vec::new()))
}

pub fn service() -> Service {
    Service::new().named("notes").routes(
        Routes::new()
            .with_repo(AggregateRepository::<InMemoryRepository, Note>::new(
                InMemoryRepository::new(),
            ))
            .typed_command(
                typed_command::<CreateNote, Succeeded<NoteCreated>>("note.create")
                    .roles(["writer"]),
            )
            .handle(create_note),
    )
}

pub fn authenticator() -> BearerApiKeyAuthenticator {
    BearerApiKeyAuthenticator::new()
        .bearer(
            "writer-token",
            RbacPrincipal::new("alice", ["writer"])
                .unwrap()
                .with_scopes(["notes:read"]),
        )
        .bearer(
            "reader-token",
            RbacPrincipal::new("bob", ["reader"])
                .unwrap()
                .with_scopes(["notes:read"]),
        )
        .api_key(
            "machine-key",
            distributed_mcp::MachineUserPrincipal::new("bot-1", ["notes:read"]).unwrap(),
        )
}

pub fn server(notes: Notes) -> McpServer {
    let query_notes = Arc::clone(&notes);
    let list_notes = Arc::clone(&notes);
    let read_notes = Arc::clone(&notes);
    McpServer::builder("notes")
        .authenticator(authenticator())
        .command_host(service())
        .command(
            CommandTool::new("note_create", "note.create")
                .description("Create a note")
                .input_schema(
                    InputSchema::from_value(json!({
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "title": { "type": "string" }
                        },
                        "required": ["id", "title"]
                    }))
                    .unwrap(),
                )
                .require(["writer"]),
        )
        .query(
            QueryTool::new(
                "notes_list",
                QueryFn(move |_arguments: Value, _principal| {
                    let query_notes = Arc::clone(&query_notes);
                    async move {
                        let rows = query_notes.lock().expect("notes lock").clone();
                        Ok(json!({ "notes": rows }))
                    }
                }),
            )
            .description("List notes")
            .input_schema(
                InputSchema::from_value(json!({
                    "type": "object",
                    "properties": {
                        "owner_id": { "type": "string" }
                    }
                }))
                .unwrap(),
            )
            .require(["notes:read"]),
        )
        .resource(
            ReadModelResource::new(
                "notes",
                "distributed://notes/{id}",
                ResourceFn::new(
                    move |_principal| {
                        let list_notes = Arc::clone(&list_notes);
                        async move {
                            let rows = list_notes.lock().expect("notes lock").clone();
                            Ok(rows
                                .into_iter()
                                .map(|row| ResourceDescriptor {
                                    uri: format!("distributed://notes/{}", row.id),
                                    name: row.id,
                                    description: Some(row.title),
                                    mime_type: Some("application/json".into()),
                                })
                                .collect())
                        }
                    },
                    move |uri: String, _principal| {
                        let read_notes = Arc::clone(&read_notes);
                        async move {
                            let id = uri.rsplit('/').next().unwrap_or("");
                            let rows = read_notes.lock().expect("notes lock");
                            let row = rows.iter().find(|row| row.id == id).ok_or_else(|| {
                                distributed_mcp::McpError::NotFound(format!("note `{id}`"))
                            })?;
                            Ok(ResourceContents {
                                uri,
                                mime_type: Some("application/json".into()),
                                text: serde_json::to_string(row).unwrap(),
                            })
                        }
                    },
                ),
            )
            .description("Note rows")
            .require(["notes:read"]),
        )
        .build()
        .expect("mcp server")
}

pub fn rpc(id: i64, method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    })
}
