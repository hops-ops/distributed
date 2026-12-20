//! Persistent inbox: system / GM mail and player-to-player mail.
//!
//! One [`PlayerMail`] per recipient (`PlayerMail:{player_id}`). Attachment
//! claims are idempotent: the grant event is emitted once.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
    TRANSPORT_ROLE,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected, saga_reply_message};
use crate::error::{
    clip_text, contains_id, require_id, require_text, MAIL_ATTACHMENTS_MAX, MAIL_BODY_MAX,
    MAIL_MAX, MAIL_SUBJECT_MAX,
};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `PlayerMail:{player_id}`).
pub const PLAYER_MAIL: &str = "PlayerMail";
/// Create an empty inbox.
pub const INITIALIZE: &str = "player_mail.initialize";
/// Deliver a message into this inbox.
pub const DELIVER: &str = "player_mail.deliver";
/// Mark a message read.
pub const READ: &str = "player_mail.read";
/// Claim attachments (idempotent).
pub const CLAIM: &str = "player_mail.claim";
/// Delete a message.
pub const DELETE: &str = "player_mail.delete";
/// Drop expired messages.
pub const EXPIRE: &str = "player_mail.expire";

/// System mail (no player sender).
pub const KIND_SYSTEM: &str = "system";
/// GM / moderator mail.
pub const KIND_GM: &str = "gm";
/// Player-to-player mail.
pub const KIND_PLAYER: &str = "player";

/// One attachment: an item stack or a currency grant.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct MailAttachment {
    /// `item` or `currency`.
    pub kind: String,
    /// Item or currency id.
    pub id: String,
    /// Quantity (at least 1).
    pub quantity: u32,
}

/// One inbox message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailMessage {
    /// Mail id.
    pub mail_id: String,
    /// [`KIND_SYSTEM`], [`KIND_GM`], or [`KIND_PLAYER`].
    pub kind: String,
    /// Sender player id, or empty for system mail.
    pub from_id: String,
    /// Subject.
    pub subject: String,
    /// Body.
    pub body: String,
    /// Optional attachments.
    pub attachments: Vec<MailAttachment>,
    /// Delivery time (Unix ms).
    pub sent_at_ms: u64,
    /// Expiry (Unix ms), or 0 for no expiry.
    pub expires_at_ms: u64,
    /// Recipient has read it.
    pub read: bool,
    /// Attachments have been claimed.
    pub claimed: bool,
}

/// One player's inbox.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct PlayerMail {
    entity: Entity,
    player_id: String,
    messages: Vec<MailMessage>,
    last_claimed_mail_id: String,
    last_claim_grants: Vec<MailAttachment>,
}

/// Post-transition inbox: one `player_mail` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct PlayerMailState {
    /// Principal.
    pub player_id: String,
    /// Messages still in the inbox.
    pub message_count: u32,
    /// Unread messages.
    pub unread_count: u32,
    /// Messages with unclaimed attachments.
    pub unclaimed_count: u32,
    /// Inbox JSON (read-model scalar).
    pub messages_json: String,
    /// Last claimed mail id (empty when the last transition was not a claim).
    pub last_claimed_mail_id: String,
    /// Attachments granted by the last claim, JSON array.
    pub last_claim_grants_json: String,
}

impl From<&PlayerMail> for PlayerMailState {
    fn from(mail: &PlayerMail) -> Self {
        mail.state()
    }
}

impl PlayerMail {
    /// Outward state, including the last durable claim fact.
    pub fn state(&self) -> PlayerMailState {
        PlayerMailState {
            player_id: self.player_id.clone(),
            message_count: self.messages.len() as u32,
            unread_count: self.messages.iter().filter(|m| !m.read).count() as u32,
            unclaimed_count: self
                .messages
                .iter()
                .filter(|m| !m.attachments.is_empty() && !m.claimed)
                .count() as u32,
            messages_json: serde_json::to_string(&self.messages).unwrap_or_else(|_| "[]".into()),
            last_claimed_mail_id: self.last_claimed_mail_id.clone(),
            last_claim_grants_json: serde_json::to_string(&self.last_claim_grants)
                .unwrap_or_else(|_| "[]".into()),
        }
    }

    /// Inbox messages.
    pub fn messages(&self) -> &[MailMessage] {
        &self.messages
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            return Err("inbox is not initialized".into());
        }
        if self.player_id != principal {
            return Err("not your inbox".into());
        }
        Ok(())
    }

    fn message_mut(&mut self, mail_id: &str) -> Option<&mut MailMessage> {
        self.messages.iter_mut().find(|m| m.mail_id == mail_id)
    }

    fn message(&self, mail_id: &str) -> Option<&MailMessage> {
        self.messages.iter().find(|m| m.mail_id == mail_id)
    }

    /// Claim attachments once. Returns `false` when the mail was already claimed.
    pub fn claim(&mut self, principal: &str, mail_id: &str, now: u64) -> Result<bool, String> {
        self.require_owner(principal)?;
        let Some(message) = self.message(mail_id) else {
            return Err("no such mail".into());
        };
        if message.expires_at_ms != 0 && message.expires_at_ms <= now {
            return Err("mail has expired".into());
        }
        if message.attachments.is_empty() {
            return Err("mail has no attachments".into());
        }
        if message.claimed {
            return Ok(false);
        }
        self.attachments_claimed(mail_id.to_string())
            .map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[sourced(
    entity,
    aggregate_type = "PlayerMail",
    events = "PlayerMailEvent",
    domain_state = PlayerMailState
)]
impl PlayerMail {
    #[event("player_mail.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
    }

    #[event("player_mail.delivered", version = 1, domain)]
    fn delivered(&mut self, message: MailMessage) {
        self.messages.push(message);
    }

    #[event("player_mail.read", version = 1, domain)]
    fn marked_read(&mut self, mail_id: String) {
        if let Some(message) = self.message_mut(&mail_id) {
            message.read = true;
        }
    }

    #[event("player_mail.attachments_claimed", version = 1, domain)]
    fn attachments_claimed(&mut self, mail_id: String) {
        if let Some(message) = self.messages.iter_mut().find(|m| m.mail_id == mail_id) {
            self.last_claimed_mail_id = mail_id;
            self.last_claim_grants = message.attachments.clone();
            message.claimed = true;
            message.read = true;
        }
    }

    #[event("player_mail.deleted", version = 1, domain)]
    fn deleted(&mut self, mail_id: String) {
        self.messages.retain(|m| m.mail_id != mail_id);
    }

    #[event("player_mail.expired", version = 1, domain)]
    fn expired(&mut self, mail_ids: Vec<String>) {
        self.messages
            .retain(|m| !contains_id(&mail_ids, &m.mail_id));
    }
}

/// Empty initialize input; shard is the recipient.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MailboxInput {
    /// Inbox owner (the cell shard).
    pub player_id: String,
}

/// [`DELIVER`] input.
#[derive(Debug, Clone, Default, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct DeliverMailInput {
    /// Recipient (the cell shard).
    pub player_id: String,
    /// Mail id (idempotency key).
    pub mail_id: String,
    /// [`KIND_SYSTEM`], [`KIND_GM`], or [`KIND_PLAYER`].
    pub kind: String,
    /// Subject.
    pub subject: String,
    /// Body.
    pub body: String,
    /// Optional attachments.
    pub attachments: Vec<MailAttachment>,
    /// Expiry (Unix ms), or 0.
    pub expires_at_ms: u64,
}

/// [`READ`] / [`CLAIM`] / [`DELETE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MailIdInput {
    /// Inbox owner.
    pub player_id: String,
    /// Mail id.
    pub mail_id: String,
}

/// [`CLAIM`] output: state plus the grants emitted once.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct ClaimMailInput {
    /// Inbox owner.
    pub player_id: String,
    /// Mail id.
    pub mail_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, PlayerMail>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
        || ctx.session().has_role(MODERATOR_ROLE)
        || ctx.session().has_role(ADMIN_ROLE)
        || ctx.session().has_role(TRANSPORT_ROLE)
}

fn is_gm(ctx: &CausalCommandContext<'_, PlayerMail>) -> bool {
    ctx.session().has_role(MODERATOR_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn validate_attachments(attachments: &[MailAttachment]) -> Result<Vec<MailAttachment>, String> {
    if attachments.len() > MAIL_ATTACHMENTS_MAX {
        return Err(format!("at most {MAIL_ATTACHMENTS_MAX} attachments"));
    }
    let mut out = Vec::with_capacity(attachments.len());
    for attachment in attachments {
        let kind = attachment.kind.trim();
        if kind != "item" && kind != "currency" {
            return Err("attachment kind must be item or currency".into());
        }
        let id = require_id("attachment.id", &attachment.id)?;
        if attachment.quantity == 0 {
            return Err("attachment quantity must be at least 1".into());
        }
        out.push(MailAttachment {
            kind: kind.to_string(),
            id,
            quantity: attachment.quantity,
        });
    }
    Ok(out)
}

async fn load_or_create(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    player_id: &str,
) -> Result<distributed::microsvc::AggregateCheckout<PlayerMail>, HandlerError> {
    let repo = ctx.repo();
    match repo.get(player_id).await? {
        Some(mail) => Ok(mail),
        None => Ok(repo.create()),
    }
}

async fn handle_initialize(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: MailboxInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let principal = ctx.user_id()?.to_string();
    if principal != player_id && !is_gm(ctx) {
        return Err(rejected("not your inbox"));
    }
    let repo = ctx.repo();
    let mut mail = load_or_create(ctx, &player_id).await?;
    if !mail.player_id.is_empty() {
        let state = mail.state();
        return repo.commit(mail)?.succeeded(state);
    }
    mail.initialized(player_id).map_err(rejected)?;
    let state = mail.state();
    repo.publish_events().commit(mail)?.succeeded(state)
}

async fn handle_deliver(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: DeliverMailInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let mail_id = require_id("mail_id", &input.mail_id).map_err(rejected)?;
    let kind = input.kind.trim().to_string();
    if kind != KIND_SYSTEM && kind != KIND_GM && kind != KIND_PLAYER {
        return Err(rejected("kind must be system, gm, or player"));
    }
    if (kind == KIND_SYSTEM || kind == KIND_GM)
        && !is_gm(ctx)
        && !ctx.session().has_role(TRANSPORT_ROLE)
    {
        return Err(rejected("system and GM mail require a moderator"));
    }
    let sender = ctx.user_id()?.to_string();
    if kind == KIND_PLAYER && sender == player_id {
        return Err(rejected("cannot mail yourself"));
    }
    let subject = require_text("subject", &input.subject, MAIL_SUBJECT_MAX).map_err(rejected)?;
    let body = clip_text(&input.body, MAIL_BODY_MAX);
    let attachments = validate_attachments(&input.attachments).map_err(rejected)?;
    let now = now_ms(ctx)?;
    if input.expires_at_ms != 0 && input.expires_at_ms <= now {
        return Err(rejected("mail is already expired"));
    }
    let repo = ctx.repo();
    let mut mail = load_or_create(ctx, &player_id).await?;
    if mail.player_id.is_empty() {
        mail.initialized(player_id.clone()).map_err(rejected)?;
    }
    if mail.message(mail_id.as_str()).is_some() {
        let state = mail.state();
        if let Some(reply) = saga_reply_message(ctx, &state, None)? {
            return repo.outbox(reply).commit(mail)?.succeeded(state);
        }
        return repo.commit(mail)?.succeeded(state);
    }
    if mail.messages.len() >= MAIL_MAX {
        let reason = format!("inbox is full ({MAIL_MAX})");
        let state = mail.state();
        if let Some(reply) = saga_reply_message(ctx, &state, Some(reason.clone()))? {
            return repo.outbox(reply).commit(mail)?.succeeded(state);
        }
        return Err(rejected(reason));
    }
    let from_id = if kind == KIND_SYSTEM {
        String::new()
    } else {
        sender
    };
    mail.delivered(MailMessage {
        mail_id,
        kind,
        from_id,
        subject,
        body,
        attachments,
        sent_at_ms: now,
        expires_at_ms: input.expires_at_ms,
        read: false,
        claimed: false,
    })
    .map_err(rejected)?;
    let state = mail.state();
    if let Some(reply) = saga_reply_message(ctx, &state, None)? {
        repo.publish_events()
            .outbox(reply)
            .commit(mail)?
            .succeeded(state)
    } else {
        repo.publish_events().commit(mail)?.succeeded(state)
    }
}

async fn handle_read(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: MailIdInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    mutate_owned(
        ctx,
        input,
        |mail, mail_id, now| {
            let Some(message) = mail.message(mail_id) else {
                return Err("no such mail".into());
            };
            if message.expires_at_ms != 0 && message.expires_at_ms <= now {
                return Err("mail has expired".into());
            }
            if message.read {
                return Ok(None);
            }
            Ok(Some(mail_id.to_string()))
        },
        |mail, mail_id| mail.marked_read(mail_id),
    )
    .await
}

async fn handle_claim(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: ClaimMailInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let mail_id = require_id("mail_id", &input.mail_id).map_err(rejected)?;
    let principal = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut mail = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no inbox"))?;
    let claimed = mail.claim(&principal, &mail_id, now).map_err(rejected)?;
    let state = mail.state();
    if claimed {
        repo.publish_events().commit(mail)?.succeeded(state)
    } else {
        repo.commit(mail)?.succeeded(state)
    }
}

async fn handle_delete(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: MailIdInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    mutate_owned(
        ctx,
        input,
        |mail, mail_id, _now| {
            if mail.message(mail_id).is_none() {
                return Ok(None);
            }
            Ok(Some(mail_id.to_string()))
        },
        |mail, mail_id| mail.deleted(mail_id),
    )
    .await
}

async fn handle_expire(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: MailboxInput,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let principal = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut mail = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no inbox"))?;
    if mail.player_id != principal && !is_gm(ctx) {
        return Err(rejected("not your inbox"));
    }
    let expired: Vec<String> = mail
        .messages
        .iter()
        .filter(|m| m.expires_at_ms != 0 && m.expires_at_ms <= now)
        .map(|m| m.mail_id.clone())
        .collect();
    if expired.is_empty() {
        let state = mail.state();
        return repo.commit(mail)?.succeeded(state);
    }
    mail.expired(expired).map_err(rejected)?;
    let state = mail.state();
    repo.publish_events().commit(mail)?.succeeded(state)
}

async fn mutate_owned(
    ctx: &CausalCommandContext<'_, PlayerMail>,
    input: MailIdInput,
    decide: impl FnOnce(&PlayerMail, &str, u64) -> Result<Option<String>, String>,
    apply: impl FnOnce(&mut PlayerMail, String) -> Result<(), distributed::EventRecordError>,
) -> Result<PreparedCommand<Succeeded<PlayerMailState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let mail_id = require_id("mail_id", &input.mail_id).map_err(rejected)?;
    let principal = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut mail = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no inbox"))?;
    mail.require_owner(&principal).map_err(rejected)?;
    match decide(&mail, &mail_id, now).map_err(rejected)? {
        None => {
            let state = mail.state();
            repo.commit(mail)?.succeeded(state)
        }
        Some(id) => {
            apply(&mut mail, id).map_err(rejected)?;
            let state = mail.state();
            repo.publish_events().commit(mail)?.succeeded(state)
        }
    }
}

macro_rules! mail_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = PlayerMail> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<PlayerMailState>>($command).roles($roles),
                    )
                    .shard_by(|input: &$input| input.player_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

mail_command!(
    Initialize,
    INITIALIZE,
    MailboxInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE],
    is_player,
    handle_initialize
);
mail_command!(
    Deliver,
    DELIVER,
    DeliverMailInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE, TRANSPORT_ROLE],
    is_player,
    handle_deliver
);
mail_command!(
    ReadMail,
    READ,
    MailIdInput,
    [PLAYER_ROLE],
    |ctx: &CausalCommandContext<'_, PlayerMail>| ctx.session().has_role(PLAYER_ROLE),
    handle_read
);
mail_command!(
    ClaimAttachments,
    CLAIM,
    ClaimMailInput,
    [PLAYER_ROLE],
    |ctx: &CausalCommandContext<'_, PlayerMail>| ctx.session().has_role(PLAYER_ROLE),
    handle_claim
);
mail_command!(
    DeleteMail,
    DELETE,
    MailIdInput,
    [PLAYER_ROLE],
    |ctx: &CausalCommandContext<'_, PlayerMail>| ctx.session().has_role(PLAYER_ROLE),
    handle_delete
);
mail_command!(
    ExpireMail,
    EXPIRE,
    MailboxInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE],
    is_player,
    handle_expire
);

/// Install every player-mail command on service routes.
pub fn install_player_mail<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = PlayerMail> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(Deliver)
        .mount(ReadMail)
        .mount(ClaimAttachments)
        .mount(DeleteMail)
        .mount(ExpireMail)
}

/// Mount every player-mail command.
pub fn mount_player_mail(cell: AggregateCell<PlayerMail>) -> AggregateCell<PlayerMail> {
    cell.mount(Initialize)
        .mount(Deliver)
        .mount(ReadMail)
        .mount(ClaimAttachments)
        .mount(DeleteMail)
        .mount(ExpireMail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox() -> PlayerMail {
        let mut mail = PlayerMail::default();
        mail.initialized("p1".into()).unwrap();
        mail
    }

    fn gift(mail_id: &str) -> MailMessage {
        MailMessage {
            mail_id: mail_id.into(),
            kind: KIND_SYSTEM.into(),
            from_id: String::new(),
            subject: "Gift".into(),
            body: "Enjoy".into(),
            attachments: vec![MailAttachment {
                kind: "currency".into(),
                id: "gold".into(),
                quantity: 10,
            }],
            sent_at_ms: 1,
            expires_at_ms: 0,
            read: false,
            claimed: false,
        }
    }

    #[test]
    fn claim_attachments_is_idempotent_and_emits_grants_once() {
        let mut mail = inbox();
        mail.delivered(gift("m1")).unwrap();
        mail.attachments_claimed("m1".into()).unwrap();
        let first = mail.state();
        assert_eq!(first.last_claimed_mail_id, "m1");
        assert!(first.last_claim_grants_json.contains("gold"));
        assert!(mail.message("m1").unwrap().claimed);
        assert_eq!(mail.messages().len(), 1);
    }

    #[test]
    fn expiry_removes_stale_mail() {
        let mut mail = inbox();
        let mut stale = gift("old");
        stale.expires_at_ms = 10;
        mail.delivered(stale).unwrap();
        mail.delivered(gift("keep")).unwrap();
        mail.expired(vec!["old".into()]).unwrap();
        assert_eq!(mail.messages().len(), 1);
        assert_eq!(mail.messages()[0].mail_id, "keep");
    }
}
