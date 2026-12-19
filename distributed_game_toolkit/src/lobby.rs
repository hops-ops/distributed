//! Pre-match and custom-game lobbies.
//!
//! One [`Lobby`] per `lobby_id`. The founder is the host. When the host
//! leaves, the next remaining member becomes host. Private join codes,
//! visibility, ready state, map/rule voting, and a backfill toggle live
//! here. [`LaunchMatch`] emits the handoff payload for server allocation.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_id, validate_join_code, LOBBY_SLOTS_MAX, VOTE_OPTIONS_MAX};

/// Aggregate type (cell `Lobby:{lobby_id}`).
pub const LOBBY: &str = "Lobby";
/// Create a lobby.
pub const CREATE: &str = Create::COMMAND;
/// Join a lobby.
pub const JOIN: &str = Join::COMMAND;
/// Leave a lobby.
pub const LEAVE: &str = Leave::COMMAND;
/// Invite a player (host).
pub const INVITE: &str = Invite::COMMAND;
/// Kick a player (host).
pub const KICK: &str = Kick::COMMAND;
/// Set the caller's ready flag.
pub const SET_READY: &str = SetReady::COMMAND;
/// Change visibility (host).
pub const SET_VISIBILITY: &str = SetVisibility::COMMAND;
/// Rotate the private join code (host).
pub const SET_JOIN_CODE: &str = SetJoinCode::COMMAND;
/// Vote for a map.
pub const VOTE_MAP: &str = VoteMap::COMMAND;
/// Vote for a rule set.
pub const VOTE_RULE: &str = VoteRule::COMMAND;
/// Toggle backfill (host).
pub const SET_BACKFILL: &str = SetBackfill::COMMAND;
/// Launch the match (host).
pub const LAUNCH_MATCH: &str = LaunchMatch::COMMAND;
/// Close the lobby (host).
pub const CLOSE: &str = Close::COMMAND;

/// Anyone may join.
pub const VISIBILITY_PUBLIC: &str = "Public";
/// Join requires an invite or the private join code.
pub const VISIBILITY_FRIENDS_ONLY: &str = "FriendsOnly";
/// Join requires an invite or the private join code.
pub const VISIBILITY_INVITE_ONLY: &str = "InviteOnly";

/// Pre-match lobby that feeds ranked or casual queues.
pub const KIND_PRE_MATCH: &str = "pre_match";
/// Custom-game room.
pub const KIND_CUSTOM: &str = "custom";

/// Lobby is open.
pub const STATUS_OPEN: &str = "open";
/// Match has been launched.
pub const STATUS_LAUNCHED: &str = "launched";
/// Lobby is closed.
pub const STATUS_CLOSED: &str = "closed";

/// One lobby member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyMember {
    /// Player id.
    pub player_id: String,
    /// Ready for launch.
    pub ready: bool,
}

/// One map or rule vote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyVote {
    /// Voter.
    pub player_id: String,
    /// Chosen option.
    pub choice: String,
}

/// Launch payload handed to server allocation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyLaunch {
    /// Lobby id.
    pub lobby_id: String,
    /// Host at launch.
    pub host_id: String,
    /// Roster.
    pub roster: Vec<String>,
    /// Winning map, or empty.
    pub map_id: String,
    /// Winning rule set, or empty.
    pub rule_id: String,
    /// Whether the match accepts backfill.
    pub backfill: bool,
    /// [`KIND_PRE_MATCH`] or [`KIND_CUSTOM`].
    pub kind: String,
}

/// Fields recorded when a lobby is created.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyCreated {
    /// Lobby id.
    pub lobby_id: String,
    /// Kind.
    pub kind: String,
    /// Founder / first host.
    pub founder: String,
    /// Visibility.
    pub visibility: String,
    /// Private join code.
    pub join_code: String,
    /// Slot cap.
    pub max_slots: u32,
    /// Map vote options.
    pub map_options: Vec<String>,
    /// Rule vote options.
    pub rule_options: Vec<String>,
    /// Backfill enabled.
    pub backfill: bool,
}

/// One lobby.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Lobby {
    entity: Entity,
    lobby_id: String,
    kind: String,
    status: String,
    host_id: String,
    visibility: String,
    join_code: String,
    max_slots: u32,
    members: Vec<LobbyMember>,
    invites: Vec<String>,
    map_options: Vec<String>,
    rule_options: Vec<String>,
    map_votes: Vec<LobbyVote>,
    rule_votes: Vec<LobbyVote>,
    backfill: bool,
    launch: Option<LobbyLaunch>,
}

/// Post-transition lobby: one `lobbies` read-model row.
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
pub struct LobbyState {
    /// Lobby id.
    pub lobby_id: String,
    /// [`KIND_PRE_MATCH`] or [`KIND_CUSTOM`].
    pub kind: String,
    /// [`STATUS_OPEN`], [`STATUS_LAUNCHED`], or [`STATUS_CLOSED`].
    pub status: String,
    /// Current host.
    pub host_id: String,
    /// Visibility.
    pub visibility: String,
    /// True when a private join code is set. The code itself stays on the cell.
    pub has_join_code: bool,
    /// Slot cap.
    pub max_slots: u32,
    /// Member ids.
    pub member_ids: Vec<String>,
    /// Ready member ids.
    pub ready_ids: Vec<String>,
    /// Every member is ready.
    pub all_ready: bool,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// Plurality map, or empty.
    pub selected_map: String,
    /// Plurality rule set, or empty.
    pub selected_rule: String,
    /// Backfill enabled.
    pub backfill: bool,
    /// Launch roster after [`LAUNCH_MATCH`].
    pub launch_roster: Vec<String>,
    /// Map chosen at launch.
    pub launch_map: String,
    /// Rule set chosen at launch.
    pub launch_rule: String,
}

impl From<&Lobby> for LobbyState {
    fn from(lobby: &Lobby) -> Self {
        let ready_ids: Vec<String> = lobby
            .members
            .iter()
            .filter(|member| member.ready)
            .map(|member| member.player_id.clone())
            .collect();
        Self {
            lobby_id: lobby.lobby_id.clone(),
            kind: lobby.kind.clone(),
            status: lobby.status.clone(),
            host_id: lobby.host_id.clone(),
            visibility: lobby.visibility.clone(),
            has_join_code: !lobby.join_code.is_empty(),
            max_slots: lobby.max_slots,
            member_ids: lobby
                .members
                .iter()
                .map(|member| member.player_id.clone())
                .collect(),
            ready_ids: ready_ids.clone(),
            all_ready: !lobby.members.is_empty() && ready_ids.len() == lobby.members.len(),
            invite_ids: lobby.invites.clone(),
            selected_map: plurality(&lobby.map_votes),
            selected_rule: plurality(&lobby.rule_votes),
            backfill: lobby.backfill,
            launch_roster: lobby
                .launch
                .as_ref()
                .map(|launch| launch.roster.clone())
                .unwrap_or_default(),
            launch_map: lobby
                .launch
                .as_ref()
                .map(|launch| launch.map_id.clone())
                .unwrap_or_default(),
            launch_rule: lobby
                .launch
                .as_ref()
                .map(|launch| launch.rule_id.clone())
                .unwrap_or_default(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "Lobby",
    events = "LobbyEvent",
    domain_state = LobbyState
)]
impl Lobby {
    /// Create the lobby with the session principal as host.
    #[command(
        "lobby.create",
        shard = lobby_id,
        load = create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn create(
        &mut self,
        #[principal] founder: &str,
        input: CreateLobbyInput,
    ) -> Result<LobbyState, String> {
        if !self.lobby_id.is_empty() {
            return Err("lobby already exists".into());
        }
        let lobby_id = require_id("lobby_id", &input.lobby_id)?;
        let founder = require_id("founder", founder)?;
        let kind = parse_kind(&input.kind)?;
        let visibility = parse_visibility(&input.visibility)?;
        if input.max_slots == 0 || input.max_slots > LOBBY_SLOTS_MAX {
            return Err(format!("max_slots must be 1..={LOBBY_SLOTS_MAX}"));
        }
        let join_code = if input.join_code.trim().is_empty() {
            generate_join_code()
        } else {
            validate_join_code(&input.join_code)?
        };
        let map_options = normalize_options("map", &input.map_options)?;
        let rule_options = normalize_options("rule", &input.rule_options)?;
        self.created(LobbyCreated {
            lobby_id,
            kind,
            founder,
            visibility,
            join_code,
            max_slots: input.max_slots,
            map_options,
            rule_options,
            backfill: input.backfill,
        })
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Join the lobby. Public lobbies need no code. Other visibilities need
    /// an invite or the private join code.
    #[command(
        "lobby.join",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn join(
        &mut self,
        #[principal] actor: &str,
        input: JoinLobbyInput,
    ) -> Result<LobbyState, String> {
        self.require_open()?;
        let actor = require_id("player_id", actor)?;
        if self.is_member(&actor) {
            return Ok(self.state());
        }
        if self.members.len() as u32 >= self.max_slots {
            return Err("lobby is full".into());
        }
        if !self.may_join(&actor, &input.join_code)? {
            return Err("join code or invite required".into());
        }
        self.joined(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Leave the lobby. The host leaving migrates host to the next member,
    /// or closes the lobby when nobody remains.
    #[command(
        "lobby.leave",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn leave(
        &mut self,
        #[principal] actor: &str,
        input: LobbyIdInput,
    ) -> Result<LobbyState, String> {
        let _ = input;
        self.require_open()?;
        let actor = require_id("player_id", actor)?;
        if !self.is_member(&actor) {
            return Ok(self.state());
        }
        if actor == self.host_id {
            if self.members.len() == 1 {
                self.closed().map_err(|e| e.to_string())?;
            } else {
                let next = self
                    .members
                    .iter()
                    .find(|member| member.player_id != actor)
                    .map(|member| member.player_id.clone())
                    .ok_or_else(|| "lobby has no successor".to_string())?;
                self.host_left(actor, next).map_err(|e| e.to_string())?;
            }
        } else {
            self.left(actor).map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    /// Invite a player. Host only. Already invited is a no-op.
    #[command(
        "lobby.invite",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn invite(
        &mut self,
        #[principal] actor: &str,
        input: LobbyTargetInput,
    ) -> Result<LobbyState, String> {
        self.require_host(actor)?;
        let player_id = require_id("player_id", &input.player_id)?;
        if self.is_member(&player_id) {
            return Err("already a member".into());
        }
        if self.invites.iter().any(|id| id == &player_id) {
            return Ok(self.state());
        }
        self.invited(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Kick a member. Host only.
    #[command(
        "lobby.kick",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn kick(
        &mut self,
        #[principal] actor: &str,
        input: LobbyTargetInput,
    ) -> Result<LobbyState, String> {
        self.require_host(actor)?;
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

    /// Set the caller's ready flag.
    #[command(
        "lobby.set_ready",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_ready(
        &mut self,
        #[principal] actor: &str,
        input: LobbyReadyInput,
    ) -> Result<LobbyState, String> {
        self.require_open()?;
        let actor = require_id("player_id", actor)?;
        let Some(member) = self.members.iter().find(|member| member.player_id == actor) else {
            return Err("not a member".into());
        };
        if member.ready == input.ready {
            return Ok(self.state());
        }
        self.ready_changed(actor, input.ready)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Change visibility. Host only.
    #[command(
        "lobby.set_visibility",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_visibility(
        &mut self,
        #[principal] actor: &str,
        input: LobbyVisibilityInput,
    ) -> Result<LobbyState, String> {
        self.require_host(actor)?;
        let visibility = parse_visibility(&input.visibility)?;
        if self.visibility == visibility {
            return Ok(self.state());
        }
        self.visibility_changed(visibility)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Rotate the private join code. Host only.
    #[command(
        "lobby.set_join_code",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_join_code(
        &mut self,
        #[principal] actor: &str,
        input: LobbyJoinCodeInput,
    ) -> Result<LobbyState, String> {
        self.require_host(actor)?;
        let join_code = validate_join_code(&input.join_code)?;
        if self.join_code == join_code {
            return Ok(self.state());
        }
        self.join_code_changed(join_code)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Vote for a map option.
    #[command(
        "lobby.vote_map",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn vote_map(
        &mut self,
        #[principal] actor: &str,
        input: LobbyVoteInput,
    ) -> Result<LobbyState, String> {
        self.require_open()?;
        let actor = require_id("player_id", actor)?;
        if !self.is_member(&actor) {
            return Err("not a member".into());
        }
        let choice = require_id("choice", &input.choice)?;
        if !self.map_options.iter().any(|option| option == &choice) {
            return Err("unknown map option".into());
        }
        if self
            .map_votes
            .iter()
            .any(|vote| vote.player_id == actor && vote.choice == choice)
        {
            return Ok(self.state());
        }
        self.map_voted(actor, choice).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Vote for a rule option.
    #[command(
        "lobby.vote_rule",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn vote_rule(
        &mut self,
        #[principal] actor: &str,
        input: LobbyVoteInput,
    ) -> Result<LobbyState, String> {
        self.require_open()?;
        let actor = require_id("player_id", actor)?;
        if !self.is_member(&actor) {
            return Err("not a member".into());
        }
        let choice = require_id("choice", &input.choice)?;
        if !self.rule_options.iter().any(|option| option == &choice) {
            return Err("unknown rule option".into());
        }
        if self
            .rule_votes
            .iter()
            .any(|vote| vote.player_id == actor && vote.choice == choice)
        {
            return Ok(self.state());
        }
        self.rule_voted(actor, choice).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Toggle backfill. Host only.
    #[command(
        "lobby.set_backfill",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_backfill(
        &mut self,
        #[principal] actor: &str,
        input: LobbyBackfillInput,
    ) -> Result<LobbyState, String> {
        self.require_host(actor)?;
        if self.backfill == input.backfill {
            return Ok(self.state());
        }
        self.backfill_changed(input.backfill)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Launch the match. Host only. Every member must be ready.
    #[command(
        "lobby.launch_match",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn launch_match(
        &mut self,
        #[principal] actor: &str,
        input: LobbyIdInput,
    ) -> Result<LobbyState, String> {
        let _ = input;
        if self.status == STATUS_LAUNCHED {
            return Ok(self.state());
        }
        self.require_host(actor)?;
        if self.members.is_empty() {
            return Err("lobby is empty".into());
        }
        if !self.members.iter().all(|member| member.ready) {
            return Err("every member must be ready".into());
        }
        let launch = LobbyLaunch {
            lobby_id: self.lobby_id.clone(),
            host_id: self.host_id.clone(),
            roster: self
                .members
                .iter()
                .map(|member| member.player_id.clone())
                .collect(),
            map_id: plurality(&self.map_votes),
            rule_id: plurality(&self.rule_votes),
            backfill: self.backfill,
            kind: self.kind.clone(),
        };
        self.match_launched(launch).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Close the lobby. Host only. Already closed is a no-op.
    #[command(
        "lobby.close",
        shard = lobby_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn close(
        &mut self,
        #[principal] actor: &str,
        input: LobbyIdInput,
    ) -> Result<LobbyState, String> {
        let _ = input;
        if self.status == STATUS_CLOSED {
            return Ok(self.state());
        }
        self.require_host(actor)?;
        self.closed().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("lobby.created", version = 1, domain)]
    fn created(&mut self, created: LobbyCreated) {
        self.entity.set_id(&created.lobby_id);
        self.lobby_id = created.lobby_id;
        self.kind = created.kind;
        self.status = STATUS_OPEN.to_string();
        self.host_id = created.founder.clone();
        self.visibility = created.visibility;
        self.join_code = created.join_code;
        self.max_slots = created.max_slots;
        self.members = vec![LobbyMember {
            player_id: created.founder,
            ready: false,
        }];
        self.invites.clear();
        self.map_options = created.map_options;
        self.rule_options = created.rule_options;
        self.map_votes.clear();
        self.rule_votes.clear();
        self.backfill = created.backfill;
        self.launch = None;
    }

    #[event("lobby.joined", version = 1, domain)]
    fn joined(&mut self, player_id: String) {
        self.invites.retain(|id| id != &player_id);
        self.members.push(LobbyMember {
            player_id,
            ready: false,
        });
    }

    #[event("lobby.left", version = 1, domain)]
    fn left(&mut self, player_id: String) {
        self.drop_member(&player_id);
    }

    #[event("lobby.host_left", version = 1, domain)]
    fn host_left(&mut self, player_id: String, successor: String) {
        self.drop_member(&player_id);
        self.host_id = successor;
    }

    #[event("lobby.invited", version = 1, domain)]
    fn invited(&mut self, player_id: String) {
        self.invites.push(player_id);
        self.invites.sort();
    }

    #[event("lobby.kicked", version = 1, domain)]
    fn kicked(&mut self, player_id: String) {
        self.drop_member(&player_id);
    }

    #[event("lobby.ready_changed", version = 1, domain)]
    fn ready_changed(&mut self, player_id: String, ready: bool) {
        if let Some(member) = self
            .members
            .iter_mut()
            .find(|member| member.player_id == player_id)
        {
            member.ready = ready;
        }
    }

    #[event("lobby.visibility_changed", version = 1, domain)]
    fn visibility_changed(&mut self, visibility: String) {
        self.visibility = visibility;
    }

    #[event("lobby.join_code_changed", version = 1, domain)]
    fn join_code_changed(&mut self, join_code: String) {
        self.join_code = join_code;
    }

    #[event("lobby.map_voted", version = 1, domain)]
    fn map_voted(&mut self, player_id: String, choice: String) {
        self.map_votes.retain(|vote| vote.player_id != player_id);
        self.map_votes.push(LobbyVote { player_id, choice });
    }

    #[event("lobby.rule_voted", version = 1, domain)]
    fn rule_voted(&mut self, player_id: String, choice: String) {
        self.rule_votes.retain(|vote| vote.player_id != player_id);
        self.rule_votes.push(LobbyVote { player_id, choice });
    }

    #[event("lobby.backfill_changed", version = 1, domain)]
    fn backfill_changed(&mut self, backfill: bool) {
        self.backfill = backfill;
    }

    #[event("lobby.match_launched", version = 1, domain)]
    fn match_launched(&mut self, launch: LobbyLaunch) {
        self.status = STATUS_LAUNCHED.to_string();
        self.launch = Some(launch);
    }

    #[event("lobby.closed", version = 1, domain)]
    fn closed(&mut self) {
        self.status = STATUS_CLOSED.to_string();
        self.host_id.clear();
        self.members.clear();
        self.invites.clear();
        self.map_votes.clear();
        self.rule_votes.clear();
    }
}

impl Lobby {
    /// Outward state.
    pub fn state(&self) -> LobbyState {
        LobbyState::from(self)
    }

    /// Private join code. Not projected onto the read model.
    pub fn join_code(&self) -> &str {
        &self.join_code
    }

    /// Launch payload after a successful [`LAUNCH_MATCH`].
    pub fn launch(&self) -> Option<&LobbyLaunch> {
        self.launch.as_ref()
    }

    fn require_open(&self) -> Result<(), String> {
        if self.status != STATUS_OPEN {
            Err("lobby is not open".into())
        } else {
            Ok(())
        }
    }

    fn is_member(&self, player_id: &str) -> bool {
        self.members
            .iter()
            .any(|member| member.player_id == player_id)
    }

    fn require_host(&self, actor: &str) -> Result<(), String> {
        self.require_open()?;
        if self.host_id != actor {
            Err("only the host may do that".into())
        } else {
            Ok(())
        }
    }

    fn may_join(&self, actor: &str, join_code: &str) -> Result<bool, String> {
        if self.visibility == VISIBILITY_PUBLIC {
            return Ok(true);
        }
        if self.invites.iter().any(|id| id == actor) {
            return Ok(true);
        }
        if join_code.trim().is_empty() {
            return Ok(false);
        }
        Ok(validate_join_code(join_code)? == self.join_code)
    }

    fn drop_member(&mut self, player_id: &str) {
        self.members.retain(|member| member.player_id != player_id);
        self.map_votes.retain(|vote| vote.player_id != player_id);
        self.rule_votes.retain(|vote| vote.player_id != player_id);
    }
}

fn parse_kind(value: &str) -> Result<String, String> {
    match value.trim() {
        "" | KIND_CUSTOM => Ok(KIND_CUSTOM.to_string()),
        KIND_PRE_MATCH => Ok(KIND_PRE_MATCH.to_string()),
        other => Err(format!("unknown lobby kind {other}")),
    }
}

fn parse_visibility(value: &str) -> Result<String, String> {
    match value.trim() {
        "" | VISIBILITY_PUBLIC => Ok(VISIBILITY_PUBLIC.to_string()),
        VISIBILITY_FRIENDS_ONLY => Ok(VISIBILITY_FRIENDS_ONLY.to_string()),
        VISIBILITY_INVITE_ONLY => Ok(VISIBILITY_INVITE_ONLY.to_string()),
        other => Err(format!("unknown visibility {other}")),
    }
}

fn normalize_options(field: &str, options: &[String]) -> Result<Vec<String>, String> {
    if options.len() > VOTE_OPTIONS_MAX {
        return Err(format!("at most {VOTE_OPTIONS_MAX} {field} options"));
    }
    let mut normalized = Vec::new();
    for option in options {
        let option = require_id(field, option)?;
        if !normalized.iter().any(|held| held == &option) {
            normalized.push(option);
        }
    }
    Ok(normalized)
}

fn generate_join_code() -> String {
    uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn plurality(votes: &[LobbyVote]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for vote in votes {
        if let Some((_, count)) = counts.iter_mut().find(|(choice, _)| choice == &vote.choice) {
            *count += 1;
        } else {
            counts.push((vote.choice.clone(), 1));
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    counts
        .first()
        .map(|(choice, _)| choice.clone())
        .unwrap_or_default()
}

/// [`CREATE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreateLobbyInput {
    /// Lobby id (the cell shard).
    pub lobby_id: String,
    /// [`KIND_PRE_MATCH`] or [`KIND_CUSTOM`]. Empty means custom.
    pub kind: String,
    /// Visibility. Empty means [`VISIBILITY_PUBLIC`].
    pub visibility: String,
    /// Private join code. Empty derives a code from `lobby_id`.
    pub join_code: String,
    /// Slot cap.
    pub max_slots: u32,
    /// Map vote options.
    pub map_options: Vec<String>,
    /// Rule vote options.
    pub rule_options: Vec<String>,
    /// Backfill enabled.
    pub backfill: bool,
}

/// Lobby shard only.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyIdInput {
    /// Lobby id.
    pub lobby_id: String,
}

/// Join with an optional private code.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct JoinLobbyInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Private join code. Empty when joining a public lobby or by invite.
    pub join_code: String,
}

/// Lobby plus a target player.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyTargetInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Target player.
    pub player_id: String,
}

/// [`SET_READY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyReadyInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Ready flag.
    pub ready: bool,
}

/// [`SET_VISIBILITY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyVisibilityInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Visibility.
    pub visibility: String,
}

/// [`SET_JOIN_CODE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyJoinCodeInput {
    /// Lobby id.
    pub lobby_id: String,
    /// New private join code.
    pub join_code: String,
}

/// Map or rule vote.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyVoteInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Chosen option.
    pub choice: String,
}

/// [`SET_BACKFILL`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LobbyBackfillInput {
    /// Lobby id.
    pub lobby_id: String,
    /// Backfill enabled.
    pub backfill: bool,
}

/// Install every lobby command on service routes.
pub fn install_lobby<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Lobby> + Send + Sync + 'static,
{
    routes
        .mount(Create)
        .mount(Join)
        .mount(Leave)
        .mount(Invite)
        .mount(Kick)
        .mount(SetReady)
        .mount(SetVisibility)
        .mount(SetJoinCode)
        .mount(VoteMap)
        .mount(VoteRule)
        .mount(SetBackfill)
        .mount(LaunchMatch)
        .mount(Close)
}

/// Mount every lobby command.
pub fn mount_lobby(cell: AggregateCell<Lobby>) -> AggregateCell<Lobby> {
    cell.mount(Create)
        .mount(Join)
        .mount(Leave)
        .mount(Invite)
        .mount(Kick)
        .mount(SetReady)
        .mount(SetVisibility)
        .mount(SetJoinCode)
        .mount(VoteMap)
        .mount(VoteRule)
        .mount(SetBackfill)
        .mount(LaunchMatch)
        .mount(Close)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_input() -> CreateLobbyInput {
        CreateLobbyInput {
            lobby_id: "lobby-1".into(),
            kind: KIND_CUSTOM.into(),
            visibility: VISIBILITY_INVITE_ONLY.into(),
            join_code: "JOIN42".into(),
            max_slots: 4,
            map_options: vec!["dust".into(), "forge".into()],
            rule_options: vec!["standard".into(), "hardcore".into()],
            backfill: false,
        }
    }

    fn open_lobby() -> Lobby {
        let mut lobby = Lobby::default();
        lobby.create("p1", create_input()).unwrap();
        lobby
    }

    #[test]
    fn host_leave_migrates_to_the_next_member() {
        let mut lobby = open_lobby();
        lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: "JOIN42".into(),
                },
            )
            .unwrap();
        lobby
            .leave(
                "p1",
                LobbyIdInput {
                    lobby_id: "lobby-1".into(),
                },
            )
            .unwrap();
        assert_eq!(lobby.state().host_id, "p2");
        assert_eq!(lobby.state().member_ids, vec!["p2"]);
    }

    #[test]
    fn invite_only_join_requires_code_or_invite() {
        let mut lobby = open_lobby();
        let denied = lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: String::new(),
                },
            )
            .unwrap_err();
        assert!(denied.contains("join code"), "{denied}");
        lobby
            .invite(
                "p1",
                LobbyTargetInput {
                    lobby_id: "lobby-1".into(),
                    player_id: "p3".into(),
                },
            )
            .unwrap();
        lobby
            .join(
                "p3",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: String::new(),
                },
            )
            .unwrap();
        assert!(lobby.state().member_ids.contains(&"p3".into()));
    }

    #[test]
    fn map_and_rule_votes_pick_the_plurality_winner() {
        let mut lobby = open_lobby();
        lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: "JOIN42".into(),
                },
            )
            .unwrap();
        lobby
            .vote_map(
                "p1",
                LobbyVoteInput {
                    lobby_id: "lobby-1".into(),
                    choice: "dust".into(),
                },
            )
            .unwrap();
        lobby
            .vote_map(
                "p2",
                LobbyVoteInput {
                    lobby_id: "lobby-1".into(),
                    choice: "forge".into(),
                },
            )
            .unwrap();
        lobby
            .vote_map(
                "p1",
                LobbyVoteInput {
                    lobby_id: "lobby-1".into(),
                    choice: "forge".into(),
                },
            )
            .unwrap();
        lobby
            .vote_rule(
                "p2",
                LobbyVoteInput {
                    lobby_id: "lobby-1".into(),
                    choice: "hardcore".into(),
                },
            )
            .unwrap();
        assert_eq!(lobby.state().selected_map, "forge");
        assert_eq!(lobby.state().selected_rule, "hardcore");
    }

    #[test]
    fn launch_requires_ready_members_and_records_the_handoff() {
        let mut lobby = open_lobby();
        lobby
            .set_backfill(
                "p1",
                LobbyBackfillInput {
                    lobby_id: "lobby-1".into(),
                    backfill: true,
                },
            )
            .unwrap();
        let not_ready = lobby
            .launch_match(
                "p1",
                LobbyIdInput {
                    lobby_id: "lobby-1".into(),
                },
            )
            .unwrap_err();
        assert!(not_ready.contains("ready"), "{not_ready}");
        lobby
            .vote_map(
                "p1",
                LobbyVoteInput {
                    lobby_id: "lobby-1".into(),
                    choice: "dust".into(),
                },
            )
            .unwrap();
        lobby
            .set_ready(
                "p1",
                LobbyReadyInput {
                    lobby_id: "lobby-1".into(),
                    ready: true,
                },
            )
            .unwrap();
        lobby
            .launch_match(
                "p1",
                LobbyIdInput {
                    lobby_id: "lobby-1".into(),
                },
            )
            .unwrap();
        assert_eq!(lobby.state().launch_map, "dust");
        assert!(lobby.state().backfill);
        assert_eq!(lobby.state().status, STATUS_LAUNCHED);
        assert_eq!(
            lobby.launch().map(|launch| launch.map_id.as_str()),
            Some("dust")
        );
    }

    #[test]
    fn knowing_the_lobby_id_is_not_enough_to_join_a_private_lobby() {
        let mut lobby = Lobby::default();
        let mut input = create_input();
        input.join_code.clear();
        lobby.create("p1", input).unwrap();
        let derived_from_id = "LOBBY1";
        let denied = lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: derived_from_id.into(),
                },
            )
            .unwrap_err();
        assert!(denied.contains("join code"), "{denied}");
        lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: lobby.join_code().to_string(),
                },
            )
            .unwrap();
        assert_ne!(lobby.join_code(), derived_from_id);
        assert_eq!(lobby.join_code().len(), 6);
    }

    #[test]
    fn only_the_host_launches() {
        let mut lobby = open_lobby();
        lobby
            .join(
                "p2",
                JoinLobbyInput {
                    lobby_id: "lobby-1".into(),
                    join_code: "JOIN42".into(),
                },
            )
            .unwrap();
        let err = lobby
            .launch_match(
                "p2",
                LobbyIdInput {
                    lobby_id: "lobby-1".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "only the host may do that");
    }
}
