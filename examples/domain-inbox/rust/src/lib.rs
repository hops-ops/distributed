//! Sample inbox domain: send, mark read and archive messages.
//!
//! The workbench fixture host mirrors these rules so package components can
//! run without a database. The `inbox-preview` binary serves the same
//! commands and read model from a real Distributed service.

use distributed::domain_event::DomainState;
use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions, ReadModels};
use distributed::microsvc::{AggregateDependencies, Routes, Service, ServiceStores};
use distributed::mutation::Mutation;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::ReadModel;
use distributed::{sourced, Entity};
use distributed_domain_support::validation::{
    require_id, require_text, MAIL_BODY_MAX, MAIL_SUBJECT_MAX,
};
use serde::{Deserialize, Serialize};

pub const APPLICATION: &str = "inbox";

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct InboxMessage {
    entity: Entity,
    recipient_id: String,
    sender_id: String,
    subject: String,
    body: String,
    unread: bool,
    archived: bool,
    sent_at: String,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct InboxMessageState {
    pub message_id: String,
    pub recipient_id: String,
    pub sender_id: String,
    pub subject: String,
    pub body: String,
    pub unread: bool,
    pub archived: bool,
    pub sent_at: String,
}

impl From<&InboxMessage> for InboxMessageState {
    fn from(message: &InboxMessage) -> Self {
        Self {
            message_id: message.entity.id().to_string(),
            recipient_id: message.recipient_id.clone(),
            sender_id: message.sender_id.clone(),
            subject: message.subject.clone(),
            body: message.body.clone(),
            unread: message.unread,
            archived: message.archived,
            sent_at: message.sent_at.clone(),
        }
    }
}

impl InboxMessageState {
    pub fn from_message(message: &InboxMessage) -> Self {
        Self::from(message)
    }
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct SendMessageInput {
    pub message_id: String,
    pub recipient_id: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct MarkReadInput {
    pub message_id: String,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ArchiveMessageInput {
    pub message_id: String,
}

#[sourced(entity, aggregate_type = "inbox_message", domain_state = InboxMessageState)]
#[allow(clippy::too_many_arguments)]
impl InboxMessage {
    #[command(
        "inbox.send",
        shard = message_id,
        load = create,
        outcome = Succeeded<InboxMessageState>,
        payload = InboxMessageState::from_message,
        roles = ["user"],
        field = "inbox_send",
    )]
    pub fn send(
        &mut self,
        #[principal] sender_id: &str,
        input: SendMessageInput,
    ) -> Result<(), String> {
        let message_id = require_id("message_id", &input.message_id)?;
        let recipient_id = require_id("recipient_id", &input.recipient_id)?;
        let sender_id = require_id("sender_id", sender_id)?;
        let subject = require_text("subject", &input.subject, MAIL_SUBJECT_MAX)?;
        let body = require_text("body", &input.body, MAIL_BODY_MAX)?;
        if recipient_id == sender_id {
            return Err("a message needs a different recipient".into());
        }
        self.sent(
            message_id,
            recipient_id,
            sender_id,
            subject,
            body,
            true,
            false,
            "just now".into(),
        )
        .map_err(|error| error.to_string())
    }

    #[command(
        "inbox.mark_read",
        shard = message_id,
        load = required,
        input = MarkReadInput,
        outcome = Succeeded<InboxMessageState>,
        payload = InboxMessageState::from_message,
        roles = ["user"],
        field = "inbox_mark_read",
    )]
    pub fn mark_read(&mut self, #[principal] actor: &str, message_id: &str) -> Result<(), String> {
        require_id("message_id", message_id)?;
        if self.recipient_id != actor {
            return Err("only the recipient can mark a message read".into());
        }
        if !self.unread {
            return Ok(());
        }
        self.read().map_err(|error| error.to_string())
    }

    #[command(
        "inbox.archive",
        shard = message_id,
        load = required,
        input = ArchiveMessageInput,
        outcome = Succeeded<InboxMessageState>,
        payload = InboxMessageState::from_message,
        roles = ["user"],
        field = "inbox_archive",
    )]
    pub fn archive(&mut self, #[principal] actor: &str, message_id: &str) -> Result<(), String> {
        require_id("message_id", message_id)?;
        if self.recipient_id != actor {
            return Err("only the recipient can archive a message".into());
        }
        if self.archived {
            return Ok(());
        }
        self.archived_event().map_err(|error| error.to_string())
    }

    #[event("inbox.sent", version = 1, domain)]
    fn sent(
        &mut self,
        message_id: String,
        recipient_id: String,
        sender_id: String,
        subject: String,
        body: String,
        unread: bool,
        archived: bool,
        sent_at: String,
    ) {
        self.entity.set_id(&message_id);
        self.recipient_id = recipient_id;
        self.sender_id = sender_id;
        self.subject = subject;
        self.body = body;
        self.unread = unread;
        self.archived = archived;
        self.sent_at = sent_at;
    }

    #[event("inbox.read", version = 1, domain)]
    fn read(&mut self) {
        self.unread = false;
    }

    #[event("inbox.archived", version = 1, domain)]
    fn archived_event(&mut self) {
        self.archived = true;
        self.unread = false;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["message_id"])]
pub struct InboxMessages {
    #[readmodel(id)]
    pub message_id: String,
    pub recipient_id: String,
    pub sender_id: String,
    pub subject: String,
    pub body: String,
    pub unread: bool,
    pub archived: bool,
    pub sent_at: String,
}

impl AuthorizedReadModel for InboxMessages {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            "user",
            read()
                .all_columns()
                .rows(col("recipient_id").eq(claim("x-user-id"))),
        )
    }
}

#[allow(non_snake_case)]
pub fn SaveInboxMessage() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveInboxMessage {
            upsert_inbox_messages(object: $input.message)
        }
    }
}

distributed::projection! {
    pub const INBOX: ProjectionDescriptor<EventualOnly> = {
        name: "project_inbox",
        version: 1,
        model: InboxMessages,
        source: aggregate_snapshot,
        on {
            events: [InboxMessageSentDomainEvent, InboxMessageReadDomainEvent, InboxMessageArchivedDomainEvent],
            mutation: SaveInboxMessage,
            input: { message: body },
        },
    };
}

pub fn read_models() -> ReadModels {
    ReadModels::new(APPLICATION).model::<InboxMessages>()
}

pub fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(INBOX)
        .build()
        .expect("inbox projection catalog")
}

pub fn inbox_routes<St: ServiceStores>(
    stores: &St,
    projections: &LocalProjectionMounts,
) -> Routes<AggregateDependencies<St, InboxMessage>> {
    Routes::for_aggregate(stores)
        .mount(Send)
        .mount(MarkRead)
        .mount(Archive)
        .consume_projection(projections.projector(INBOX))
}

pub fn build_service<St: ServiceStores>(stores: &St) -> Service {
    Service::new()
        .named(APPLICATION)
        .routes(inbox_routes(stores, &projections()))
        .with_http_command_routes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_rejects_empty_subject_and_self_delivery() {
        let mut message = InboxMessage::default();
        assert!(message
            .send(
                "alice",
                SendMessageInput {
                    message_id: "m1".into(),
                    recipient_id: "bob".into(),
                    subject: "  ".into(),
                    body: "Hello".into(),
                },
            )
            .unwrap_err()
            .contains("subject"));
        assert!(message
            .send(
                "alice",
                SendMessageInput {
                    message_id: "m1".into(),
                    recipient_id: "alice".into(),
                    subject: "Hello".into(),
                    body: "Body".into(),
                },
            )
            .unwrap_err()
            .contains("recipient"));
    }

    #[test]
    fn recipient_can_mark_read_and_archive() {
        let mut message = InboxMessage::default();
        message
            .send(
                "bob",
                SendMessageInput {
                    message_id: "m1".into(),
                    recipient_id: "alice".into(),
                    subject: "Standup".into(),
                    body: "Notes from standup".into(),
                },
            )
            .unwrap();
        assert!(message.unread);
        message.mark_read("bob", "m1").unwrap_err();
        message.mark_read("alice", "m1").unwrap();
        assert!(!message.unread);
        message.archive("alice", "m1").unwrap();
        assert!(message.archived);
    }
}
