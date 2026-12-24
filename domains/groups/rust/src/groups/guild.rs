//! Guild membership, roles, invites, and disband.
//!
//! One [`Guild`] per `guild_id`. The founder becomes `leader`. Officers may
//! invite and kick members; only the leader may change roles or disband.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_id, validate_group_name, GUILD_MEMBERS_MAX};

/// Aggregate type (cell `Guild:{guild_id}`).
pub const GUILD: &str = "Guild";
/// Create a guild.
pub const CREATE: &str = Create::COMMAND;
/// Invite a player.
pub const INVITE: &str = Invite::COMMAND;
/// Accept an invite (invitee).
pub const ACCEPT: &str = Accept::COMMAND;
/// Decline an invite (invitee).
pub const DECLINE: &str = Decline::COMMAND;
/// Leave the guild.
pub const LEAVE: &str = Leave::COMMAND;
/// Kick a member.
pub const KICK: &str = Kick::COMMAND;
/// Change a member's role (leader).
pub const SET_ROLE: &str = SetRole::COMMAND;
/// Disband the guild (leader).
pub const DISBAND: &str = Disband::COMMAND;

/// Guild role: founder.
pub const ROLE_LEADER: &str = "leader";
/// Guild role: may invite and kick members.
pub const ROLE_OFFICER: &str = "officer";
/// Guild role: ordinary member.
pub const ROLE_MEMBER: &str = "member";

/// Guild status: active.
pub const STATUS_ACTIVE: &str = "active";
/// Guild status: disbanded.
pub const STATUS_DISBANDED: &str = "disbanded";

/// One guild member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildMember {
    /// Player id.
    pub player_id: String,
    /// [`ROLE_LEADER`], [`ROLE_OFFICER`], or [`ROLE_MEMBER`].
    pub role: String,
}

/// One guild.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Guild {
    entity: Entity,
    guild_id: String,
    name: String,
    status: String,
    members: Vec<GuildMember>,
    invites: Vec<String>,
}

/// Post-transition guild: one `guilds` read-model row.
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
pub struct GuildState {
    /// Guild id.
    pub guild_id: String,
    /// Display name.
    pub name: String,
    /// [`STATUS_ACTIVE`] or [`STATUS_DISBANDED`].
    pub status: String,
    /// Leader player id (empty when disbanded and empty).
    pub leader_id: String,
    /// Member player ids.
    pub member_ids: Vec<String>,
    /// Pending invitee ids.
    pub invite_ids: Vec<String>,
    /// Member count.
    pub member_count: u32,
}

impl From<&Guild> for GuildState {
    fn from(guild: &Guild) -> Self {
        Self {
            guild_id: guild.guild_id.clone(),
            name: guild.name.clone(),
            status: guild.status.clone(),
            leader_id: guild
                .members
                .iter()
                .find(|m| m.role == ROLE_LEADER)
                .map(|m| m.player_id.clone())
                .unwrap_or_default(),
            member_ids: guild.members.iter().map(|m| m.player_id.clone()).collect(),
            invite_ids: guild.invites.clone(),
            member_count: guild.members.len() as u32,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "Guild",
    events = "GuildEvent",
    domain_state = GuildState
)]
impl Guild {
    /// Create the guild with the session principal as leader.
    #[command(
        "guild.create",
        shard = guild_id,
        load = create,
        input = CreateGuildInput,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn create(
        &mut self,
        guild_id: &str,
        #[principal] founder: &str,
        name: &str,
    ) -> Result<GuildState, String> {
        if !self.guild_id.is_empty() {
            return Err("guild already exists".into());
        }
        let guild_id = require_id("guild_id", guild_id)?;
        let founder = require_id("founder", founder)?;
        let name = validate_group_name(name)?;
        self.created(guild_id, name, founder)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Invite `player_id`. Already invited is a no-op.
    #[command(
        "guild.invite",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn invite(
        &mut self,
        #[principal] actor: &str,
        input: GuildTargetInput,
    ) -> Result<GuildState, String> {
        self.require_active()?;
        self.require_officer(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if self.is_member(&player_id) {
            return Err("already a member".into());
        }
        if self.invites.iter().any(|id| id == &player_id) {
            return Ok(self.state());
        }
        if self.members.len() + self.invites.len() >= GUILD_MEMBERS_MAX {
            return Err(format!("guild is full ({GUILD_MEMBERS_MAX})"));
        }
        self.invited(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Accept a pending invite. The invitee is the session principal.
    #[command(
        "guild.accept",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn accept(
        &mut self,
        #[principal] actor: &str,
        input: GuildIdInput,
    ) -> Result<GuildState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        if self.is_member(&actor) {
            return Ok(self.state());
        }
        if !self.invites.iter().any(|id| id == &actor) {
            return Err("no invite".into());
        }
        if self.members.len() >= GUILD_MEMBERS_MAX {
            return Err(format!("guild is full ({GUILD_MEMBERS_MAX})"));
        }
        self.invite_accepted(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Decline a pending invite. Already declined is a no-op.
    #[command(
        "guild.decline",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn decline(
        &mut self,
        #[principal] actor: &str,
        input: GuildIdInput,
    ) -> Result<GuildState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        if !self.invites.iter().any(|id| id == &actor) {
            return Ok(self.state());
        }
        self.invite_declined(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Leave the guild. The leader must disband or transfer first; transfer
    /// is not a separate command: the leader leaving is rejected.
    #[command(
        "guild.leave",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn leave(
        &mut self,
        #[principal] actor: &str,
        input: GuildIdInput,
    ) -> Result<GuildState, String> {
        let _ = input;
        self.require_active()?;
        let actor = require_id("player_id", actor)?;
        let Some(member) = self.member(&actor) else {
            return Ok(self.state());
        };
        if member.role == ROLE_LEADER {
            return Err("the leader must disband the guild".into());
        }
        self.left(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Kick a member. Officers cannot kick the leader or another officer.
    #[command(
        "guild.kick",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn kick(
        &mut self,
        #[principal] actor: &str,
        input: GuildTargetInput,
    ) -> Result<GuildState, String> {
        self.require_active()?;
        self.require_officer(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if player_id == actor {
            return Err("cannot kick yourself".into());
        }
        let Some(target) = self.member(&player_id) else {
            return Ok(self.state());
        };
        if target.role == ROLE_LEADER {
            return Err("cannot kick the leader".into());
        }
        if target.role == ROLE_OFFICER && self.role_of(actor) != Some(ROLE_LEADER) {
            return Err("only the leader may kick an officer".into());
        }
        self.kicked(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Set a member's role to officer or member. Leader only.
    #[command(
        "guild.set_role",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_role(
        &mut self,
        #[principal] actor: &str,
        input: SetGuildRoleInput,
    ) -> Result<GuildState, String> {
        self.require_active()?;
        if self.role_of(actor) != Some(ROLE_LEADER) {
            return Err("only the leader may change roles".into());
        }
        let player_id = require_id("player_id", &input.player_id)?;
        if player_id == actor {
            return Err("cannot change the leader's role".into());
        }
        let role = match input.role.as_str() {
            ROLE_OFFICER | ROLE_MEMBER => input.role.clone(),
            _ => return Err("role must be officer or member".into()),
        };
        let Some(member) = self.member(&player_id) else {
            return Err("not a member".into());
        };
        if member.role == role {
            return Ok(self.state());
        }
        self.role_changed(player_id, role)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Disband the guild. Already disbanded is a no-op.
    #[command(
        "guild.disband",
        shard = guild_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn disband(
        &mut self,
        #[principal] actor: &str,
        input: GuildIdInput,
    ) -> Result<GuildState, String> {
        let _ = input;
        if self.status == STATUS_DISBANDED {
            return Ok(self.state());
        }
        self.require_active()?;
        if self.role_of(actor) != Some(ROLE_LEADER) {
            return Err("only the leader may disband the guild".into());
        }
        self.disbanded().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("guild.created", version = 1, domain)]
    fn created(&mut self, guild_id: String, name: String, founder: String) {
        self.entity.set_id(&guild_id);
        self.guild_id = guild_id;
        self.name = name;
        self.status = STATUS_ACTIVE.to_string();
        self.members = vec![GuildMember {
            player_id: founder,
            role: ROLE_LEADER.to_string(),
        }];
        self.invites.clear();
    }

    #[event("guild.invited", version = 1, domain)]
    fn invited(&mut self, player_id: String) {
        self.invites.push(player_id);
        self.invites.sort();
    }

    #[event("guild.invite_accepted", version = 1, domain)]
    fn invite_accepted(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
        self.members.push(GuildMember {
            player_id,
            role: ROLE_MEMBER.to_string(),
        });
    }

    #[event("guild.invite_declined", version = 1, domain)]
    fn invite_declined(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
    }

    #[event("guild.left", version = 1, domain)]
    fn left(&mut self, player_id: String) {
        self.members.retain(|m| m.player_id != player_id);
    }

    #[event("guild.kicked", version = 1, domain)]
    fn kicked(&mut self, player_id: String) {
        self.members.retain(|m| m.player_id != player_id);
    }

    #[event("guild.role_changed", version = 1, domain)]
    fn role_changed(&mut self, player_id: String, role: String) {
        if let Some(member) = self.members.iter_mut().find(|m| m.player_id == player_id) {
            member.role = role;
        }
    }

    #[event("guild.disbanded", version = 1, domain)]
    fn disbanded(&mut self) {
        self.status = STATUS_DISBANDED.to_string();
        self.members.clear();
        self.invites.clear();
    }
}

impl Guild {
    /// Outward state.
    pub fn state(&self) -> GuildState {
        GuildState::from(self)
    }

    fn require_active(&self) -> Result<(), String> {
        if self.status != STATUS_ACTIVE {
            Err("guild is not active".into())
        } else {
            Ok(())
        }
    }

    fn member(&self, player_id: &str) -> Option<&GuildMember> {
        self.members.iter().find(|m| m.player_id == player_id)
    }

    fn is_member(&self, player_id: &str) -> bool {
        self.member(player_id).is_some()
    }

    fn role_of(&self, player_id: &str) -> Option<&str> {
        self.member(player_id).map(|m| m.role.as_str())
    }

    fn require_officer(&self, actor: &str) -> Result<(), String> {
        match self.role_of(actor) {
            Some(ROLE_LEADER | ROLE_OFFICER) => Ok(()),
            Some(_) => Err("officer role required".into()),
            None => Err("not a member".into()),
        }
    }
}

/// [`CREATE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreateGuildInput {
    /// Guild id (the cell shard).
    pub guild_id: String,
    /// Display name.
    pub name: String,
}

/// Guild shard only.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct GuildIdInput {
    /// Guild id.
    pub guild_id: String,
}

/// Guild plus a target player.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct GuildTargetInput {
    /// Guild id.
    pub guild_id: String,
    /// Target player.
    pub player_id: String,
}

/// [`SET_ROLE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SetGuildRoleInput {
    /// Guild id.
    pub guild_id: String,
    /// Member to change.
    pub player_id: String,
    /// `officer` or `member`.
    pub role: String,
}

/// Install every guild command on service routes.
pub fn install_guild<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Guild> + Send + Sync + 'static,
{
    routes
        .mount(Create)
        .mount(Invite)
        .mount(Accept)
        .mount(Decline)
        .mount(Leave)
        .mount(Kick)
        .mount(SetRole)
        .mount(Disband)
}

/// Mount every guild command.
pub fn mount_guild(cell: AggregateCell<Guild>) -> AggregateCell<Guild> {
    cell.mount(Create)
        .mount(Invite)
        .mount(Accept)
        .mount(Decline)
        .mount(Leave)
        .mount(Kick)
        .mount(SetRole)
        .mount(Disband)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn founded() -> Guild {
        let mut guild = Guild::default();
        guild.create("g1", "leader", "Raiders").unwrap();
        guild
    }

    #[test]
    fn invite_accept_and_officer_kick_follow_roles() {
        let mut guild = founded();
        guild
            .invite(
                "leader",
                GuildTargetInput {
                    guild_id: "g1".into(),
                    player_id: "p2".into(),
                },
            )
            .unwrap();
        guild
            .accept(
                "p2",
                GuildIdInput {
                    guild_id: "g1".into(),
                },
            )
            .unwrap();
        assert!(guild.state().member_ids.contains(&"p2".into()));
        let err = guild
            .kick(
                "p2",
                GuildTargetInput {
                    guild_id: "g1".into(),
                    player_id: "leader".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "officer role required");
    }

    #[test]
    fn leader_cannot_leave_without_disbanding() {
        let mut guild = founded();
        let err = guild
            .leave(
                "leader",
                GuildIdInput {
                    guild_id: "g1".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "the leader must disband the guild");
        guild
            .disband(
                "leader",
                GuildIdInput {
                    guild_id: "g1".into(),
                },
            )
            .unwrap();
        assert_eq!(guild.state().status, STATUS_DISBANDED);
    }
}
