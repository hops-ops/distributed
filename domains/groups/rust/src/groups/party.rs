//! Party leader, members, invites, and ready state.
//!
//! One [`Party`] per `party_id`. The founder is the leader. Only the leader
//! invites, revokes invites, kicks, transfers leadership, or disbands.
//! Invitees may accept or decline. Pending invites count against the member
//! cap until they are accepted, declined, or revoked.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_id, PARTY_MEMBERS_MAX};

/// Aggregate type (cell `Party:{party_id}`).
pub const PARTY: &str = "Party";
/// Create a party.
pub const CREATE: &str = Create::COMMAND;
/// Invite a player.
pub const INVITE: &str = Invite::COMMAND;
/// Accept an invite.
pub const ACCEPT: &str = Accept::COMMAND;
/// Decline an invite (invitee).
pub const DECLINE: &str = Decline::COMMAND;
/// Revoke a pending invite (leader).
pub const REVOKE: &str = Revoke::COMMAND;
/// Leave the party.
pub const LEAVE: &str = Leave::COMMAND;
/// Kick a member (leader).
pub const KICK: &str = Kick::COMMAND;
/// Transfer leadership.
pub const TRANSFER_LEADER: &str = TransferLeader::COMMAND;
/// Set the caller's ready flag.
pub const SET_READY: &str = SetReady::COMMAND;
/// Disband the party (leader).
pub const DISBAND: &str = Disband::COMMAND;

/// Party status: active.
pub const STATUS_ACTIVE: &str = "active";
/// Party status: disbanded.
pub const STATUS_DISBANDED: &str = "disbanded";

/// One party member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyMember {
    /// Player id.
    pub player_id: String,
    /// Ready for the next activity.
    pub ready: bool,
}

/// One party.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Party {
    entity: Entity,
    party_id: String,
    status: String,
    leader_id: String,
    members: Vec<PartyMember>,
    invites: Vec<String>,
}

/// Post-transition party: one `parties` read-model row.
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
pub struct PartyState {
    /// Party id.
    pub party_id: String,
    /// [`STATUS_ACTIVE`] or [`STATUS_DISBANDED`].
    pub status: String,
    /// Leader player id.
    pub leader_id: String,
    /// Member player ids.
    pub member_ids: Vec<String>,
    /// Members who have readied.
    pub ready_ids: Vec<String>,
    /// Pending invitee ids.
    pub invite_ids: Vec<String>,
    /// Member count (discovery field).
    pub member_count: u32,
    /// True when every member is ready and the party is non-empty.
    pub all_ready: bool,
}

impl From<&Party> for PartyState {
    fn from(party: &Party) -> Self {
        let ready_ids: Vec<String> = party
            .members
            .iter()
            .filter(|m| m.ready)
            .map(|m| m.player_id.clone())
            .collect();
        Self {
            party_id: party.party_id.clone(),
            status: party.status.clone(),
            leader_id: party.leader_id.clone(),
            member_ids: party.members.iter().map(|m| m.player_id.clone()).collect(),
            ready_ids: ready_ids.clone(),
            invite_ids: party.invites.clone(),
            member_count: party.members.len() as u32,
            all_ready: !party.members.is_empty() && ready_ids.len() == party.members.len(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "Party",
    events = "PartyEvent",
    domain_state = PartyState
)]
impl Party {
    /// Create the party with the session principal as leader.
    #[command(
        "party.create",
        shard = party_id,
        load = create,
        input = CreatePartyInput,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn create(
        &mut self,
        party_id: &str,
        #[principal] founder: &str,
    ) -> Result<PartyState, String> {
        if !self.party_id.is_empty() {
            return Err("party already exists".into());
        }
        let party_id = require_id("party_id", party_id)?;
        let founder = require_id("founder", founder)?;
        self.created(party_id, founder).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Invite `player_id`. Leader only. Already invited is a no-op.
    #[command(
        "party.invite",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn invite(
        &mut self,
        #[principal] actor: &str,
        input: PartyTargetInput,
    ) -> Result<PartyState, String> {
        self.require_leader(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if self.is_member(&player_id) {
            return Err("already a member".into());
        }
        if self.invites.iter().any(|id| id == &player_id) {
            return Ok(self.state());
        }
        if self.members.len() + self.invites.len() >= PARTY_MEMBERS_MAX {
            return Err(format!("party is full ({PARTY_MEMBERS_MAX})"));
        }
        self.invited(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Accept a pending invite.
    #[command(
        "party.accept",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn accept(
        &mut self,
        #[principal] actor: &str,
        input: PartyIdInput,
    ) -> Result<PartyState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        if self.is_member(&actor) {
            return Ok(self.state());
        }
        if !self.invites.iter().any(|id| id == &actor) {
            return Err("no invite".into());
        }
        if self.members.len() >= PARTY_MEMBERS_MAX {
            return Err(format!("party is full ({PARTY_MEMBERS_MAX})"));
        }
        self.invite_accepted(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Decline a pending invite. Already declined is a no-op.
    #[command(
        "party.decline",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn decline(
        &mut self,
        #[principal] actor: &str,
        input: PartyIdInput,
    ) -> Result<PartyState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        if !self.invites.iter().any(|id| id == &actor) {
            return Ok(self.state());
        }
        self.invite_declined(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Revoke a pending invite. Leader only. Already gone is a no-op.
    #[command(
        "party.revoke",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn revoke(
        &mut self,
        #[principal] actor: &str,
        input: PartyTargetInput,
    ) -> Result<PartyState, String> {
        self.require_leader(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if !self.invites.iter().any(|id| id == &player_id) {
            return Ok(self.state());
        }
        self.invite_revoked(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Leave the party. The leader leaving disbands when alone, otherwise
    /// leadership passes to the next member.
    #[command(
        "party.leave",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn leave(
        &mut self,
        #[principal] actor: &str,
        input: PartyIdInput,
    ) -> Result<PartyState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        if !self.is_member(&actor) {
            return Ok(self.state());
        }
        if actor == self.leader_id {
            if self.members.len() == 1 {
                self.disbanded().map_err(|e| e.to_string())?;
            } else {
                let next = self
                    .members
                    .iter()
                    .find(|m| m.player_id != actor)
                    .map(|m| m.player_id.clone())
                    .ok_or_else(|| "party has no successor".to_string())?;
                self.leader_left(actor, next).map_err(|e| e.to_string())?;
            }
        } else {
            self.left(actor).map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    /// Kick a member. Leader only.
    #[command(
        "party.kick",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn kick(
        &mut self,
        #[principal] actor: &str,
        input: PartyTargetInput,
    ) -> Result<PartyState, String> {
        self.require_leader(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if player_id == actor {
            return Err("cannot kick yourself".into());
        }
        if !self.is_member(&player_id) {
            return Ok(self.state());
        }
        self.kicked(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Transfer leadership to another member.
    #[command(
        "party.transfer_leader",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn transfer_leader(
        &mut self,
        #[principal] actor: &str,
        input: PartyTargetInput,
    ) -> Result<PartyState, String> {
        self.require_leader(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if player_id == actor {
            return Ok(self.state());
        }
        if !self.is_member(&player_id) {
            return Err("not a member".into());
        }
        self.leader_transferred(player_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Set the caller's ready flag. Unchanged is a no-op.
    #[command(
        "party.set_ready",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_ready(
        &mut self,
        #[principal] actor: &str,
        input: SetReadyInput,
    ) -> Result<PartyState, String> {
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        let Some(member) = self.members.iter().find(|m| m.player_id == actor) else {
            return Err("not a member".into());
        };
        if member.ready == input.ready {
            return Ok(self.state());
        }
        self.ready_changed(actor, input.ready)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Disband the party. Already disbanded is a no-op.
    #[command(
        "party.disband",
        shard = party_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn disband(
        &mut self,
        #[principal] actor: &str,
        input: PartyIdInput,
    ) -> Result<PartyState, String> {
        let _ = input;
        if self.status == STATUS_DISBANDED {
            return Ok(self.state());
        }
        self.require_leader(actor)?;
        self.disbanded().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("party.created", version = 1, domain)]
    fn created(&mut self, party_id: String, founder: String) {
        self.entity.set_id(&party_id);
        self.party_id = party_id;
        self.status = STATUS_ACTIVE.to_string();
        self.leader_id = founder.clone();
        self.members = vec![PartyMember {
            player_id: founder,
            ready: false,
        }];
        self.invites.clear();
    }

    #[event("party.invited", version = 1, domain)]
    fn invited(&mut self, player_id: String) {
        self.invites.push(player_id);
        self.invites.sort();
    }

    #[event("party.invite_accepted", version = 1, domain)]
    fn invite_accepted(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
        self.members.push(PartyMember {
            player_id,
            ready: false,
        });
    }

    #[event("party.invite_declined", version = 1, domain)]
    fn invite_declined(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
    }

    #[event("party.invite_revoked", version = 1, domain)]
    fn invite_revoked(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
    }

    #[event("party.left", version = 1, domain)]
    fn left(&mut self, player_id: String) {
        self.members.retain(|m| m.player_id != player_id);
    }

    #[event("party.leader_left", version = 1, domain)]
    fn leader_left(&mut self, player_id: String, successor: String) {
        self.members.retain(|m| m.player_id != player_id);
        self.leader_id = successor;
    }

    #[event("party.kicked", version = 1, domain)]
    fn kicked(&mut self, player_id: String) {
        self.members.retain(|m| m.player_id != player_id);
    }

    #[event("party.leader_transferred", version = 1, domain)]
    fn leader_transferred(&mut self, player_id: String) {
        self.leader_id = player_id;
    }

    #[event("party.ready_changed", version = 1, domain)]
    fn ready_changed(&mut self, player_id: String, ready: bool) {
        if let Some(member) = self.members.iter_mut().find(|m| m.player_id == player_id) {
            member.ready = ready;
        }
    }

    #[event("party.disbanded", version = 1, domain)]
    fn disbanded(&mut self) {
        self.status = STATUS_DISBANDED.to_string();
        self.leader_id.clear();
        self.members.clear();
        self.invites.clear();
    }
}

impl Party {
    /// Outward state.
    pub fn state(&self) -> PartyState {
        PartyState::from(self)
    }

    fn require_active(&self) -> Result<(), String> {
        if self.status != STATUS_ACTIVE {
            Err("party is not active".into())
        } else {
            Ok(())
        }
    }

    fn is_member(&self, player_id: &str) -> bool {
        self.members.iter().any(|m| m.player_id == player_id)
    }

    fn require_leader(&self, actor: &str) -> Result<(), String> {
        self.require_active()?;
        if self.leader_id != actor {
            Err("only the leader may do that".into())
        } else {
            Ok(())
        }
    }
}

/// [`CREATE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreatePartyInput {
    /// Party id (the cell shard).
    pub party_id: String,
}

/// Party shard only.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PartyIdInput {
    /// Party id.
    pub party_id: String,
}

/// Party plus a target player.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PartyTargetInput {
    /// Party id.
    pub party_id: String,
    /// Target player.
    pub player_id: String,
}

/// [`SET_READY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SetReadyInput {
    /// Party id.
    pub party_id: String,
    /// Ready flag.
    pub ready: bool,
}

/// Install every party command on service routes.
pub fn install_party<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Party> + Send + Sync + 'static,
{
    routes
        .mount(Create)
        .mount(Invite)
        .mount(Accept)
        .mount(Decline)
        .mount(Revoke)
        .mount(Leave)
        .mount(Kick)
        .mount(TransferLeader)
        .mount(SetReady)
        .mount(Disband)
}

/// Mount every party command.
pub fn mount_party(cell: AggregateCell<Party>) -> AggregateCell<Party> {
    cell.mount(Create)
        .mount(Invite)
        .mount(Accept)
        .mount(Decline)
        .mount(Revoke)
        .mount(Leave)
        .mount(Kick)
        .mount(TransferLeader)
        .mount(SetReady)
        .mount(Disband)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_state_requires_every_member() {
        let mut party = Party::default();
        party.create("party-1", "p1").unwrap();
        party
            .invite(
                "p1",
                PartyTargetInput {
                    party_id: "party-1".into(),
                    player_id: "p2".into(),
                },
            )
            .unwrap();
        party
            .accept(
                "p2",
                PartyIdInput {
                    party_id: "party-1".into(),
                },
            )
            .unwrap();
        party
            .set_ready(
                "p1",
                SetReadyInput {
                    party_id: "party-1".into(),
                    ready: true,
                },
            )
            .unwrap();
        assert!(!party.state().all_ready);
        party
            .set_ready(
                "p2",
                SetReadyInput {
                    party_id: "party-1".into(),
                    ready: true,
                },
            )
            .unwrap();
        assert!(party.state().all_ready);
    }

    #[test]
    fn declining_or_revoking_an_invite_frees_a_reserved_slot() {
        let mut party = Party::default();
        party.create("party-1", "p1").unwrap();
        for i in 2..=PARTY_MEMBERS_MAX {
            party
                .invite(
                    "p1",
                    PartyTargetInput {
                        party_id: "party-1".into(),
                        player_id: format!("p{i}"),
                    },
                )
                .unwrap();
        }
        let full = party
            .invite(
                "p1",
                PartyTargetInput {
                    party_id: "party-1".into(),
                    player_id: "overflow".into(),
                },
            )
            .unwrap_err();
        assert!(full.contains("party is full"));
        party
            .decline(
                "p2",
                PartyIdInput {
                    party_id: "party-1".into(),
                },
            )
            .unwrap();
        party
            .invite(
                "p1",
                PartyTargetInput {
                    party_id: "party-1".into(),
                    player_id: "p9".into(),
                },
            )
            .unwrap();
        party
            .revoke(
                "p1",
                PartyTargetInput {
                    party_id: "party-1".into(),
                    player_id: "p3".into(),
                },
            )
            .unwrap();
        assert!(!party
            .state()
            .invite_ids
            .iter()
            .any(|id| id == "p2" || id == "p3"));
        assert!(party.state().invite_ids.iter().any(|id| id == "p9"));
    }

    #[test]
    fn only_the_leader_invites() {
        let mut party = Party::default();
        party.create("party-1", "p1").unwrap();
        let err = party
            .invite(
                "p2",
                PartyTargetInput {
                    party_id: "party-1".into(),
                    player_id: "p3".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "only the leader may do that");
    }
}
