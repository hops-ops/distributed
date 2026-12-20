//! Mute / block lists and whisper / chat settings.
//!
//! One [`CommunicationPreferences`] per `player_id`. Commands carry
//! `player_id` as the cell shard and check it against the session principal.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::require_id;
use crate::social::policy::{can_add, require_other, whisper_allowed, SocialSafety};

/// Aggregate type (cell `CommunicationPreferences:{player_id}`).
pub const COMMUNICATION_PREFERENCES: &str = "CommunicationPreferences";
/// Create default preferences.
pub const INITIALIZE: &str = Initialize::COMMAND;
/// Mute a player.
pub const MUTE: &str = Mute::COMMAND;
/// Unmute a player.
pub const UNMUTE: &str = Unmute::COMMAND;
/// Block a player.
pub const BLOCK: &str = Block::COMMAND;
/// Unblock a player.
pub const UNBLOCK: &str = Unblock::COMMAND;
/// Change whisper / chat settings.
pub const SET_CHAT: &str = SetChat::COMMAND;

/// One player's communication preferences.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct CommunicationPreferences {
    entity: Entity,
    player_id: String,
    muted: Vec<String>,
    blocked: Vec<String>,
    allow_whispers: bool,
    allow_party_chat: bool,
    allow_guild_chat: bool,
}

/// Post-transition preferences: one `communication_preferences` row.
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
pub struct CommunicationPreferencesState {
    /// Principal.
    pub player_id: String,
    /// Muted player ids.
    pub muted: Vec<String>,
    /// Blocked player ids.
    pub blocked: Vec<String>,
    /// Incoming whispers accepted.
    pub allow_whispers: bool,
    /// Party chat accepted.
    pub allow_party_chat: bool,
    /// Guild chat accepted.
    pub allow_guild_chat: bool,
}

impl From<&CommunicationPreferences> for CommunicationPreferencesState {
    fn from(prefs: &CommunicationPreferences) -> Self {
        Self {
            player_id: prefs.player_id.clone(),
            muted: prefs.muted.clone(),
            blocked: prefs.blocked.clone(),
            allow_whispers: prefs.allow_whispers,
            allow_party_chat: prefs.allow_party_chat,
            allow_guild_chat: prefs.allow_guild_chat,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "CommunicationPreferences",
    events = "CommunicationPreferencesEvent",
    domain_state = CommunicationPreferencesState
)]
impl CommunicationPreferences {
    /// Create default preferences (whispers and chat allowed). Idempotent.
    #[command(
        "communication_preferences.initialize",
        shard = player_id,
        load = or_create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn initialize(
        &mut self,
        #[principal] principal: &str,
        input: EmptyInput,
    ) -> Result<CommunicationPreferencesState, String> {
        let player_id = require_actor(principal, &input.player_id)?;
        if !self.player_id.is_empty() {
            return Ok(self.state());
        }
        self.initialized(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Mute `target_id`. Already muted is a no-op.
    #[command(
        "communication_preferences.mute",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn mute(
        &mut self,
        #[principal] principal: &str,
        input: TargetInput,
    ) -> Result<CommunicationPreferencesState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let target = require_other(principal, &input.target_id)?;
        if self.muted.iter().any(|id| id == &target) {
            return Ok(self.state());
        }
        can_add(&self.muted, &target)
            .map_err(|_| format!("at most {} muted players", crate::error::LIST_MAX))?;
        self.muted_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unmute `target_id`. Already unmuted is a no-op.
    #[command(
        "communication_preferences.unmute",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unmute(
        &mut self,
        #[principal] principal: &str,
        input: TargetInput,
    ) -> Result<CommunicationPreferencesState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !self.muted.iter().any(|id| id == &target) {
            return Ok(self.state());
        }
        self.unmuted_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Block `target_id`. Already blocked is a no-op.
    #[command(
        "communication_preferences.block",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn block(
        &mut self,
        #[principal] principal: &str,
        input: TargetInput,
    ) -> Result<CommunicationPreferencesState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let target = require_other(principal, &input.target_id)?;
        if self.blocked.iter().any(|id| id == &target) {
            return Ok(self.state());
        }
        can_add(&self.blocked, &target)
            .map_err(|_| format!("at most {} blocked players", crate::error::LIST_MAX))?;
        self.blocked_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unblock `target_id`. Already unblocked is a no-op.
    #[command(
        "communication_preferences.unblock",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unblock(
        &mut self,
        #[principal] principal: &str,
        input: TargetInput,
    ) -> Result<CommunicationPreferencesState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let target = require_id("target_id", &input.target_id)?;
        if !self.blocked.iter().any(|id| id == &target) {
            return Ok(self.state());
        }
        self.unblocked_player(target).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Replace whisper / chat flags. Unchanged flags are a no-op.
    #[command(
        "communication_preferences.set_chat",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_chat(
        &mut self,
        #[principal] principal: &str,
        input: ChatSettingsInput,
    ) -> Result<CommunicationPreferencesState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        if self.allow_whispers == input.allow_whispers
            && self.allow_party_chat == input.allow_party_chat
            && self.allow_guild_chat == input.allow_guild_chat
        {
            return Ok(self.state());
        }
        self.chat_settings_changed(
            input.allow_whispers,
            input.allow_party_chat,
            input.allow_guild_chat,
        )
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("communication_preferences.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
        self.allow_whispers = true;
        self.allow_party_chat = true;
        self.allow_guild_chat = true;
    }

    #[event("communication_preferences.muted", version = 1, domain)]
    fn muted_player(&mut self, target_id: String) {
        self.muted.push(target_id);
        self.muted.sort();
    }

    #[event("communication_preferences.unmuted", version = 1, domain)]
    fn unmuted_player(&mut self, target_id: String) {
        self.muted.retain(|id| id != &target_id);
    }

    #[event("communication_preferences.blocked", version = 1, domain)]
    fn blocked_player(&mut self, target_id: String) {
        self.blocked.push(target_id);
        self.blocked.sort();
    }

    #[event("communication_preferences.unblocked", version = 1, domain)]
    fn unblocked_player(&mut self, target_id: String) {
        self.blocked.retain(|id| id != &target_id);
    }

    #[event("communication_preferences.chat_settings_changed", version = 1, domain)]
    fn chat_settings_changed(
        &mut self,
        allow_whispers: bool,
        allow_party_chat: bool,
        allow_guild_chat: bool,
    ) {
        self.allow_whispers = allow_whispers;
        self.allow_party_chat = allow_party_chat;
        self.allow_guild_chat = allow_guild_chat;
    }
}

impl CommunicationPreferences {
    /// Outward state.
    pub fn state(&self) -> CommunicationPreferencesState {
        CommunicationPreferencesState::from(self)
    }

    /// Whisper admission consults the relationship policy, not a second block list.
    pub fn allows_whisper(&self, sender_id: &str, safety: &SocialSafety) -> bool {
        whisper_allowed(safety, sender_id, self.allow_whispers)
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            return Err("preferences are not initialized".into());
        }
        if self.player_id != principal {
            return Err("not your preferences".into());
        }
        Ok(())
    }
}

/// Preferences owner (the cell shard).
#[derive(Debug, Clone, Default, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct EmptyInput {
    /// Player whose preferences to initialize.
    pub player_id: String,
}

/// Mute / block target.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct TargetInput {
    /// Preferences owner (the cell shard).
    pub player_id: String,
    /// Player to mute or block.
    pub target_id: String,
}

/// Whisper / chat flags.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ChatSettingsInput {
    /// Preferences owner (the cell shard).
    pub player_id: String,
    /// Incoming whispers accepted.
    pub allow_whispers: bool,
    /// Party chat accepted.
    pub allow_party_chat: bool,
    /// Guild chat accepted.
    pub allow_guild_chat: bool,
}

fn require_actor(principal: &str, player_id: &str) -> Result<String, String> {
    let player_id = require_id("player_id", player_id)?;
    if principal == player_id {
        Ok(player_id)
    } else {
        Err("not your preferences".into())
    }
}

/// Install every communication-preferences command on service routes.
pub fn install_communication_preferences<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = CommunicationPreferences> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(Mute)
        .mount(Unmute)
        .mount(Block)
        .mount(Unblock)
        .mount(SetChat)
}

/// Mount every communication-preferences command.
pub fn mount_communication_preferences(
    cell: AggregateCell<CommunicationPreferences>,
) -> AggregateCell<CommunicationPreferences> {
    cell.mount(Initialize)
        .mount(Mute)
        .mount(Unmute)
        .mount(Block)
        .mount(Unblock)
        .mount(SetChat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> CommunicationPreferences {
        let mut prefs = CommunicationPreferences::default();
        prefs
            .initialize(
                "p1",
                EmptyInput {
                    player_id: "p1".into(),
                },
            )
            .unwrap();
        prefs
    }

    #[test]
    fn mute_is_idempotent_and_cannot_target_self() {
        let mut prefs = ready();
        prefs
            .mute(
                "p1",
                TargetInput {
                    player_id: "p1".into(),
                    target_id: "p2".into(),
                },
            )
            .unwrap();
        prefs
            .mute(
                "p1",
                TargetInput {
                    player_id: "p1".into(),
                    target_id: "p2".into(),
                },
            )
            .unwrap();
        assert_eq!(prefs.state().muted, vec!["p2"]);
        let err = prefs
            .mute(
                "p1",
                TargetInput {
                    player_id: "p1".into(),
                    target_id: "p1".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "cannot target yourself");
    }
}
