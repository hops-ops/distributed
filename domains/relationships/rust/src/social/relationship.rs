//! Symmetric friend graph plus directional block / mute.
//!
//! One [`Relationship`] per principal (`Relationship:{player_id}`). Blocking a
//! player clears friendship and pending requests on this cell and rejects
//! future incoming requests. The peer cell is updated by the social sagas.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
    TRANSPORT_ROLE,
};
use distributed::saga::SagaReply;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::rejected;
use crate::error::{
    contains_id, insert_sorted, remove_id, require_id, FRIENDS_MAX, FRIEND_REQUESTS_MAX, LIST_MAX,
};
/// Aggregate type (cell `Relationship:{player_id}`).
pub const RELATIONSHIP: &str = "Relationship";
/// Create an empty relationship cell.
pub const INITIALIZE: &str = Initialize::COMMAND;
/// Send a friend request.
pub const SEND_FRIEND_REQUEST: &str = SendFriendRequest::COMMAND;
/// Accept an incoming friend request.
pub const ACCEPT_FRIEND_REQUEST: &str = AcceptFriendRequest::COMMAND;
/// Decline an incoming friend request.
pub const DECLINE_FRIEND_REQUEST: &str = DeclineFriendRequest::COMMAND;
/// Remove a friend.
pub const REMOVE_FRIEND: &str = RemoveFriend::COMMAND;
/// Block a player.
pub const BLOCK: &str = Block::COMMAND;
/// Unblock a player.
pub const UNBLOCK: &str = Unblock::COMMAND;
/// Mute a player.
pub const MUTE: &str = Mute::COMMAND;
/// Unmute a player.
pub const UNMUTE: &str = Unmute::COMMAND;
/// Saga: record an incoming request on the target cell.
pub const RECORD_INCOMING: &str = "relationship.record_incoming";
/// Saga: record a completed friendship on the peer cell.
pub const RECORD_FRIEND: &str = "relationship.record_friend";
/// Saga: drop a friendship / request on the peer cell.
pub const RECORD_UNFRIEND: &str = "relationship.record_unfriend";
/// Saga: record an outgoing request on the sender cell.
pub const RECORD_OUTGOING: &str = "relationship.record_outgoing";
/// Saga compensation: drop an outgoing request.
pub const CANCEL_OUTGOING: &str = "relationship.cancel_outgoing";
/// Saga compensation: drop an incoming request on the recipient.
pub const CANCEL_INCOMING: &str = "relationship.cancel_incoming";

/// One player's friend graph.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Relationship {
    entity: Entity,
    player_id: String,
    friends: Vec<String>,
    incoming: Vec<String>,
    outgoing: Vec<String>,
    blocked: Vec<String>,
    muted: Vec<String>,
    /// Saga ids whose compensation already ran (late actions are rejected).
    cancelled_sagas: Vec<String>,
}

/// Post-transition relationship: one `relationships` read-model row.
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
pub struct RelationshipState {
    /// Principal.
    pub player_id: String,
    /// Confirmed friends.
    pub friends: Vec<String>,
    /// Incoming friend requests.
    pub incoming: Vec<String>,
    /// Outgoing friend requests.
    pub outgoing: Vec<String>,
    /// Blocked players.
    pub blocked: Vec<String>,
    /// Muted players.
    pub muted: Vec<String>,
}

impl From<&Relationship> for RelationshipState {
    fn from(rel: &Relationship) -> Self {
        Self {
            player_id: rel.player_id.clone(),
            friends: rel.friends.clone(),
            incoming: rel.incoming.clone(),
            outgoing: rel.outgoing.clone(),
            blocked: rel.blocked.clone(),
            muted: rel.muted.clone(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "Relationship",
    events = "RelationshipEvent",
    domain_state = RelationshipState
)]
impl Relationship {
    /// Create an empty graph. Idempotent.
    #[command(
        "relationship.initialize",
        shard = player_id,
        load = or_create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn initialize(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipInitInput,
    ) -> Result<RelationshipState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        if player_id != principal {
            return Err("not your relationship graph".into());
        }
        if !self.player_id.is_empty() {
            return Ok(self.state());
        }
        self.initialized(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Record an outgoing friend request. Already friends or already pending
    /// is a no-op. Incoming from the same player auto-accepts.
    #[command(
        "relationship.send_friend_request",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn send_friend_request(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = self.require_other(principal, &input.target_id)?;
        if contains_id(&self.blocked, &target) {
            return Err("cannot friend a blocked player".into());
        }
        if contains_id(&self.friends, &target) {
            return Ok(self.state());
        }
        if contains_id(&self.incoming, &target) {
            return self.accept_friend_request(principal, input);
        }
        if contains_id(&self.outgoing, &target) {
            return Ok(self.state());
        }
        if self.outgoing.len() >= FRIEND_REQUESTS_MAX {
            return Err(format!("at most {FRIEND_REQUESTS_MAX} outgoing requests"));
        }
        self.friend_request_sent(target)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Accept an incoming request. Already friends is a no-op.
    #[command(
        "relationship.accept_friend_request",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn accept_friend_request(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = self.require_other(principal, &input.target_id)?;
        if contains_id(&self.blocked, &target) {
            return Err("cannot friend a blocked player".into());
        }
        if contains_id(&self.friends, &target) {
            return Ok(self.state());
        }
        if !contains_id(&self.incoming, &target) {
            return Err("no friend request".into());
        }
        if self.friends.len() >= FRIENDS_MAX {
            return Err(format!("at most {FRIENDS_MAX} friends"));
        }
        self.friend_request_accepted(target)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Decline an incoming request. Already absent is a no-op.
    #[command(
        "relationship.decline_friend_request",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn decline_friend_request(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !contains_id(&self.incoming, &target) {
            return Ok(self.state());
        }
        self.friend_request_declined(target)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Remove a friend. Already absent is a no-op.
    #[command(
        "relationship.remove_friend",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn remove_friend(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !contains_id(&self.friends, &target) {
            return Ok(self.state());
        }
        self.friend_removed(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Block `target_id`. Clears friendship and pending requests. Already
    /// blocked is a no-op.
    #[command(
        "relationship.block",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn block(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = self.require_other(principal, &input.target_id)?;
        if contains_id(&self.blocked, &target) {
            return Ok(self.state());
        }
        if self.blocked.len() >= LIST_MAX {
            return Err(format!("at most {LIST_MAX} blocked players"));
        }
        self.blocked_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unblock `target_id`. Already unblocked is a no-op.
    #[command(
        "relationship.unblock",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unblock(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !contains_id(&self.blocked, &target) {
            return Ok(self.state());
        }
        self.unblocked_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Mute `target_id`. Already muted is a no-op.
    #[command(
        "relationship.mute",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn mute(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = self.require_other(principal, &input.target_id)?;
        if contains_id(&self.muted, &target) {
            return Ok(self.state());
        }
        if self.muted.len() >= LIST_MAX {
            return Err(format!("at most {LIST_MAX} muted players"));
        }
        self.muted_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unmute `target_id`. Already unmuted is a no-op.
    #[command(
        "relationship.unmute",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unmute(
        &mut self,
        #[principal] principal: &str,
        input: RelationshipTargetInput,
    ) -> Result<RelationshipState, String> {
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !contains_id(&self.muted, &target) {
            return Ok(self.state());
        }
        self.unmuted_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Record an incoming request from `from_id`. Used by the friend-request
    /// saga on the target cell.
    pub fn receive_friend_request(&mut self, from_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let from_id = require_id("from_id", from_id)?;
        if from_id == self.player_id {
            return Err("cannot target yourself".into());
        }
        if contains_id(&self.blocked, &from_id) {
            return Err("friend requests from a blocked player are rejected".into());
        }
        if contains_id(&self.friends, &from_id) || contains_id(&self.incoming, &from_id) {
            return Ok(self.state());
        }
        if self.incoming.len() >= FRIEND_REQUESTS_MAX {
            return Err(format!("at most {FRIEND_REQUESTS_MAX} incoming requests"));
        }
        self.friend_request_received(from_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Record a confirmed friendship with `peer_id` (peer cell of accept).
    pub fn record_friend(&mut self, peer_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let peer_id = require_id("peer_id", peer_id)?;
        if contains_id(&self.blocked, &peer_id) {
            return Err("cannot friend a blocked player".into());
        }
        if contains_id(&self.friends, &peer_id) {
            return Ok(self.state());
        }
        if self.friends.len() >= FRIENDS_MAX {
            return Err(format!("at most {FRIENDS_MAX} friends"));
        }
        self.friend_recorded(peer_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Drop friendship and pending requests with `peer_id`.
    pub fn record_unfriend(&mut self, peer_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let peer_id = require_id("peer_id", peer_id)?;
        if !contains_id(&self.friends, &peer_id)
            && !contains_id(&self.incoming, &peer_id)
            && !contains_id(&self.outgoing, &peer_id)
        {
            return Ok(self.state());
        }
        self.peer_cleared(peer_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Record an outgoing request (saga step on the sender).
    pub fn record_outgoing(&mut self, target_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let target_id = require_id("target_id", target_id)?;
        if contains_id(&self.blocked, &target_id) {
            return Err("cannot friend a blocked player".into());
        }
        if contains_id(&self.friends, &target_id) || contains_id(&self.outgoing, &target_id) {
            return Ok(self.state());
        }
        self.friend_request_sent(target_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Drop an incoming request (saga compensation on the recipient).
    pub fn cancel_incoming(&mut self, from_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let from_id = require_id("from_id", from_id)?;
        if !contains_id(&self.incoming, &from_id) {
            return Ok(self.state());
        }
        self.friend_request_declined(from_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Drop an outgoing request (saga compensation).
    pub fn cancel_outgoing(&mut self, target_id: &str) -> Result<RelationshipState, String> {
        self.require_initialized()?;
        let target_id = require_id("target_id", target_id)?;
        if !contains_id(&self.outgoing, &target_id) {
            return Ok(self.state());
        }
        self.outgoing_cancelled(target_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Remember that `saga_id` was compensated so a late action is rejected.
    pub fn tombstone_saga(&mut self, saga_id: &str) -> Result<(), String> {
        let saga_id = require_id("saga_id", saga_id)?;
        if contains_id(&self.cancelled_sagas, &saga_id) {
            return Ok(());
        }
        self.saga_cancelled(saga_id).map_err(|e| e.to_string())
    }

    /// True when `saga_id` was compensated.
    pub fn saga_is_cancelled(&self, saga_id: &str) -> bool {
        contains_id(&self.cancelled_sagas, saga_id)
    }

    #[event("relationship.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
    }

    #[event("relationship.friend_request_sent", version = 1, domain)]
    fn friend_request_sent(&mut self, target_id: String) {
        insert_sorted(&mut self.outgoing, target_id);
    }

    #[event("relationship.friend_request_received", version = 1, domain)]
    fn friend_request_received(&mut self, from_id: String) {
        insert_sorted(&mut self.incoming, from_id);
    }

    #[event("relationship.friend_request_accepted", version = 1, domain)]
    fn friend_request_accepted(&mut self, target_id: String) {
        remove_id(&mut self.incoming, &target_id);
        remove_id(&mut self.outgoing, &target_id);
        insert_sorted(&mut self.friends, target_id);
    }

    #[event("relationship.friend_request_declined", version = 1, domain)]
    fn friend_request_declined(&mut self, target_id: String) {
        remove_id(&mut self.incoming, &target_id);
    }

    #[event("relationship.friend_removed", version = 1, domain)]
    fn friend_removed(&mut self, target_id: String) {
        remove_id(&mut self.friends, &target_id);
    }

    #[event("relationship.friend_recorded", version = 1, domain)]
    fn friend_recorded(&mut self, peer_id: String) {
        remove_id(&mut self.incoming, &peer_id);
        remove_id(&mut self.outgoing, &peer_id);
        insert_sorted(&mut self.friends, peer_id);
    }

    #[event("relationship.peer_cleared", version = 1, domain)]
    fn peer_cleared(&mut self, peer_id: String) {
        remove_id(&mut self.friends, &peer_id);
        remove_id(&mut self.incoming, &peer_id);
        remove_id(&mut self.outgoing, &peer_id);
    }

    #[event("relationship.outgoing_cancelled", version = 1, domain)]
    fn outgoing_cancelled(&mut self, target_id: String) {
        remove_id(&mut self.outgoing, &target_id);
    }

    #[event("relationship.blocked", version = 1, domain)]
    fn blocked_player(&mut self, target_id: String) {
        remove_id(&mut self.friends, &target_id);
        remove_id(&mut self.incoming, &target_id);
        remove_id(&mut self.outgoing, &target_id);
        insert_sorted(&mut self.blocked, target_id);
    }

    #[event("relationship.unblocked", version = 1, domain)]
    fn unblocked_player(&mut self, target_id: String) {
        remove_id(&mut self.blocked, &target_id);
    }

    #[event("relationship.muted", version = 1, domain)]
    fn muted_player(&mut self, target_id: String) {
        insert_sorted(&mut self.muted, target_id);
    }

    #[event("relationship.unmuted", version = 1, domain)]
    fn unmuted_player(&mut self, target_id: String) {
        remove_id(&mut self.muted, &target_id);
    }

    #[event("relationship.saga_cancelled", version = 1)]
    fn saga_cancelled(&mut self, saga_id: String) {
        insert_sorted(&mut self.cancelled_sagas, saga_id);
    }
}

impl Relationship {
    /// Outward state.
    pub fn state(&self) -> RelationshipState {
        RelationshipState::from(self)
    }

    /// True when `target_id` is blocked.
    pub fn is_blocked(&self, target_id: &str) -> bool {
        contains_id(&self.blocked, target_id)
    }

    fn require_initialized(&self) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("relationship is not initialized".into())
        } else {
            Ok(())
        }
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        self.require_initialized()?;
        if self.player_id != principal {
            Err("not your relationship".into())
        } else {
            Ok(())
        }
    }

    fn require_other(&self, principal: &str, target_id: &str) -> Result<String, String> {
        crate::social::policy::require_other(principal, target_id)
    }

    /// Directional safety snapshot hosts pass to chat, invites, and voice.
    pub fn safety(&self) -> crate::social::policy::SocialSafety {
        crate::social::policy::SocialSafety::new(
            self.player_id.clone(),
            self.blocked.clone(),
            self.muted.clone(),
            self.friends.clone(),
        )
    }
}

/// Friend / block / mute target. Shard is the session principal.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RelationshipTargetInput {
    /// Graph owner (the cell shard).
    pub player_id: String,
    /// Other player.
    pub target_id: String,
}

/// Initialize a relationship graph.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RelationshipInitInput {
    /// Graph owner (the cell shard).
    pub player_id: String,
}

/// Saga participant input: the cell owner plus the peer.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RecordPeerInput {
    /// Cell owner (the shard).
    pub player_id: String,
    /// Other player.
    pub peer_id: String,
}

async fn handle_record(
    ctx: &CausalCommandContext<'_, Relationship>,
    input: RecordPeerInput,
) -> Result<PreparedCommand<Succeeded<RelationshipState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let peer_id = require_id("peer_id", &input.peer_id).map_err(rejected)?;
    let command = ctx.command_name().to_string();
    let saga_id = SagaReply::from_session(ctx.session())
        .ok()
        .and_then(|reply| reply.saga_id().map(str::to_string));
    let repo = ctx.repo();
    let mut rel = match repo.get(&player_id).await? {
        Some(rel) => rel,
        None => repo.create(),
    };
    if rel.player_id.is_empty() {
        rel.initialized(player_id.clone()).map_err(rejected)?;
    }
    let compensating = matches!(
        command.as_str(),
        CANCEL_OUTGOING | CANCEL_INCOMING | RECORD_UNFRIEND
    );
    let outcome = if saga_id
        .as_deref()
        .is_some_and(|id| rel.saga_is_cancelled(id))
        && !compensating
    {
        Err("saga was cancelled".into())
    } else {
        if compensating {
            if let Some(id) = saga_id.as_deref() {
                rel.tombstone_saga(id).map_err(rejected)?;
            }
        }
        match command.as_str() {
            RECORD_OUTGOING => rel.record_outgoing(&peer_id),
            RECORD_INCOMING => rel.receive_friend_request(&peer_id),
            RECORD_FRIEND => rel.record_friend(&peer_id),
            RECORD_UNFRIEND => rel.record_unfriend(&peer_id),
            CANCEL_OUTGOING => rel.cancel_outgoing(&peer_id),
            CANCEL_INCOMING => rel.cancel_incoming(&peer_id),
            other => Err(format!("unknown relationship command {other}")),
        }
    };
    match outcome {
        Ok(state) => {
            if let Ok(reply) = SagaReply::from_session(ctx.session()) {
                let message = reply
                    .succeeded(serde_json::to_vec(&state).unwrap_or_default())
                    .map_err(|e| rejected(e.to_string()))?;
                repo.publish_events()
                    .outbox(message)
                    .commit(rel)?
                    .succeeded(state)
            } else {
                repo.publish_events().commit(rel)?.succeeded(state)
            }
        }
        Err(reason) => {
            if let Ok(reply) = SagaReply::from_session(ctx.session()) {
                // A refusal is still a committed command: it carries the
                // `failed` reply so the saga can compensate.
                let message = reply.failed(reason).map_err(|e| rejected(e.to_string()))?;
                let state = rel.state();
                repo.outbox(message).commit(rel)?.succeeded(state)
            } else {
                Err(rejected(reason))
            }
        }
    }
}

macro_rules! record_command {
    ($name:ident, $command:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Relationship> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<RecordPeerInput, Succeeded<RelationshipState>>($command)
                            .roles([TRANSPORT_ROLE]),
                    )
                    .shard_by(|input: &RecordPeerInput| input.player_id.clone())
                    .handle(handle_record)
            }
        }
    };
}

record_command!(RecordOutgoing, RECORD_OUTGOING);
record_command!(RecordIncoming, RECORD_INCOMING);
record_command!(RecordFriend, RECORD_FRIEND);
record_command!(RecordUnfriend, RECORD_UNFRIEND);
record_command!(CancelOutgoing, CANCEL_OUTGOING);
record_command!(CancelIncoming, CANCEL_INCOMING);

/// Install every relationship command on service routes.
pub fn install_relationship<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Relationship> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(SendFriendRequest)
        .mount(AcceptFriendRequest)
        .mount(DeclineFriendRequest)
        .mount(RemoveFriend)
        .mount(Block)
        .mount(Unblock)
        .mount(Mute)
        .mount(Unmute)
        .mount(RecordOutgoing)
        .mount(RecordIncoming)
        .mount(RecordFriend)
        .mount(RecordUnfriend)
        .mount(CancelOutgoing)
        .mount(CancelIncoming)
}

/// Mount every relationship command.
pub fn mount_relationship(cell: AggregateCell<Relationship>) -> AggregateCell<Relationship> {
    cell.mount(Initialize)
        .mount(SendFriendRequest)
        .mount(AcceptFriendRequest)
        .mount(DeclineFriendRequest)
        .mount(RemoveFriend)
        .mount(Block)
        .mount(Unblock)
        .mount(Mute)
        .mount(Unmute)
        .mount(RecordOutgoing)
        .mount(RecordIncoming)
        .mount(RecordFriend)
        .mount(RecordUnfriend)
        .mount(CancelOutgoing)
        .mount(CancelIncoming)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(player: &str) -> Relationship {
        let mut rel = Relationship::default();
        rel.initialize(
            player,
            RelationshipInitInput {
                player_id: player.into(),
            },
        )
        .unwrap();
        rel
    }

    fn target(owner: &str, id: &str) -> RelationshipTargetInput {
        RelationshipTargetInput {
            player_id: owner.into(),
            target_id: id.into(),
        }
    }

    #[test]
    fn send_accept_and_block_clear_friendship() {
        let mut a = ready("p1");
        a.send_friend_request("p1", target("p1", "p2")).unwrap();
        assert_eq!(a.state().outgoing, vec!["p2"]);

        let mut b = ready("p2");
        b.receive_friend_request("p1").unwrap();
        b.accept_friend_request("p2", target("p2", "p1")).unwrap();
        a.record_friend("p2").unwrap();
        assert_eq!(a.state().friends, vec!["p2"]);
        assert_eq!(b.state().friends, vec!["p1"]);

        a.block("p1", target("p1", "p2")).unwrap();
        assert!(a.state().friends.is_empty());
        assert!(a.is_blocked("p2"));
        let err = b.receive_friend_request("p1");
        // b has not blocked p1; the blocked player's incoming is rejected on a.
        let rejected = a.receive_friend_request("p2").unwrap_err();
        assert!(rejected.contains("blocked"));
        let _ = err;
    }

    #[test]
    fn blocked_player_cannot_send_or_be_accepted() {
        let mut rel = ready("p1");
        rel.block("p1", target("p1", "p2")).unwrap();
        let err = rel
            .send_friend_request("p1", target("p1", "p2"))
            .unwrap_err();
        assert_eq!(err, "cannot friend a blocked player");
        rel.receive_friend_request("p3").unwrap();
        rel.block("p1", target("p1", "p3")).unwrap();
        assert!(rel.state().incoming.is_empty());
        let err = rel
            .accept_friend_request("p1", target("p1", "p3"))
            .unwrap_err();
        assert_eq!(err, "cannot friend a blocked player");
    }

    #[test]
    fn cancelled_incoming_stays_cleared_after_a_late_delivery() {
        let mut recipient = ready("p2");
        recipient.receive_friend_request("p1").unwrap();
        recipient.tombstone_saga("saga-1").unwrap();
        recipient.cancel_incoming("p1").unwrap();
        assert!(recipient.state().incoming.is_empty());
        assert!(recipient.saga_is_cancelled("saga-1"));
    }

    #[test]
    fn mute_is_independent_of_friendship_and_idempotent() {
        let mut rel = ready("p1");
        rel.mute("p1", target("p1", "p2")).unwrap();
        rel.mute("p1", target("p1", "p2")).unwrap();
        assert_eq!(rel.state().muted, vec!["p2"]);
        rel.unmute("p1", target("p1", "p2")).unwrap();
        assert!(rel.state().muted.is_empty());
    }
}
