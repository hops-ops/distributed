//! Player identity: display name, handle, entitlements, and metadata.
//!
//! One [`PlayerProfile`] per `player_id` (`PlayerProfile:{player_id}`).
//! Player-facing commands carry `player_id` as the cell shard. The handler
//! checks that shard against the verified session principal.

#![allow(missing_docs)]

use std::collections::BTreeMap;

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{
    require_id, validate_display_name, validate_entitlement, validate_handle,
    validate_metadata_entry, ENTITLEMENTS_MAX, METADATA_MAX,
};

/// Aggregate type (cell `PlayerProfile:{player_id}`).
pub const PLAYER_PROFILE: &str = "PlayerProfile";
/// Register a profile for the session principal.
pub const REGISTER: &str = Register::COMMAND;
/// Change the display name.
pub const RENAME: &str = Rename::COMMAND;
/// Change the handle.
pub const SET_HANDLE: &str = SetHandle::COMMAND;
/// Grant an entitlement or badge (admin).
pub const GRANT_ENTITLEMENT: &str = GrantEntitlement::COMMAND;
/// Revoke an entitlement or badge (admin).
pub const REVOKE_ENTITLEMENT: &str = RevokeEntitlement::COMMAND;
/// Set one metadata entry.
pub const SET_METADATA: &str = SetMetadata::COMMAND;
/// Remove one metadata entry.
pub const REMOVE_METADATA: &str = RemoveMetadata::COMMAND;

/// One player's public identity.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct PlayerProfile {
    entity: Entity,
    player_id: String,
    display_name: String,
    handle: String,
    entitlements: Vec<String>,
    metadata: BTreeMap<String, String>,
}

/// Post-transition profile carried by every domain event: one
/// `player_profiles` read-model row.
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
pub struct PlayerProfileState {
    /// Principal (the cell's stream id).
    pub player_id: String,
    /// Display name.
    pub display_name: String,
    /// Unique handle (uniqueness is enforced by the host, not this cell).
    pub handle: String,
    /// Entitlements and badges.
    pub entitlements: Vec<String>,
    /// Free-form metadata as a JSON object string (read-model scalar).
    pub metadata_json: String,
}

impl From<&PlayerProfile> for PlayerProfileState {
    fn from(profile: &PlayerProfile) -> Self {
        Self {
            player_id: profile.player_id.clone(),
            display_name: profile.display_name.clone(),
            handle: profile.handle.clone(),
            entitlements: profile.entitlements.clone(),
            metadata_json: serde_json::to_string(&profile.metadata).unwrap_or_else(|_| "{}".into()),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "PlayerProfile",
    events = "PlayerProfileEvent",
    domain_state = PlayerProfileState
)]
impl PlayerProfile {
    /// Create the profile. A second register is a no-op that returns the
    /// current state (idempotent).
    #[command(
        "player_profile.register",
        shard = player_id,
        load = or_create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn register(
        &mut self,
        #[principal] principal: &str,
        input: RegisterProfileInput,
    ) -> Result<PlayerProfileState, String> {
        let player_id = require_actor(principal, &input.player_id)?;
        if !self.player_id.is_empty() {
            return Ok(self.state());
        }
        let display_name = validate_display_name(&input.display_name)?;
        let handle = validate_handle(&input.handle)?;
        self.registered(player_id, display_name, handle)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Change the display name. The same name is a no-op.
    #[command(
        "player_profile.rename",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn rename(
        &mut self,
        #[principal] principal: &str,
        input: RenameProfileInput,
    ) -> Result<PlayerProfileState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let display_name = validate_display_name(&input.display_name)?;
        if self.display_name == display_name {
            return Ok(self.state());
        }
        self.renamed(display_name).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Change the handle. The same handle is a no-op.
    #[command(
        "player_profile.set_handle",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_handle(
        &mut self,
        #[principal] principal: &str,
        input: SetHandleInput,
    ) -> Result<PlayerProfileState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let handle = validate_handle(&input.handle)?;
        if self.handle == handle {
            return Ok(self.state());
        }
        self.handle_changed(handle).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Grant an entitlement. Already held is a no-op.
    #[command(
        "player_profile.grant_entitlement",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn grant_entitlement(
        &mut self,
        #[principal] _admin: &str,
        input: EntitlementInput,
    ) -> Result<PlayerProfileState, String> {
        self.require_registered()?;
        let entitlement = validate_entitlement(&input.entitlement)?;
        if self.entitlements.iter().any(|held| held == &entitlement) {
            return Ok(self.state());
        }
        if self.entitlements.len() >= ENTITLEMENTS_MAX {
            return Err(format!("at most {ENTITLEMENTS_MAX} entitlements"));
        }
        self.entitlement_granted(entitlement)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Revoke an entitlement. Already absent is a no-op.
    #[command(
        "player_profile.revoke_entitlement",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn revoke_entitlement(
        &mut self,
        #[principal] _admin: &str,
        input: EntitlementInput,
    ) -> Result<PlayerProfileState, String> {
        self.require_registered()?;
        let entitlement = validate_entitlement(&input.entitlement)?;
        if !self.entitlements.iter().any(|held| held == &entitlement) {
            return Ok(self.state());
        }
        self.entitlement_revoked(entitlement)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Set one metadata key. The same value is a no-op.
    #[command(
        "player_profile.set_metadata",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn set_metadata(
        &mut self,
        #[principal] principal: &str,
        input: MetadataInput,
    ) -> Result<PlayerProfileState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let (key, value) = validate_metadata_entry(&input.key, &input.value)?;
        if self.metadata.get(&key) == Some(&value) {
            return Ok(self.state());
        }
        if !self.metadata.contains_key(&key) && self.metadata.len() >= METADATA_MAX {
            return Err(format!("at most {METADATA_MAX} metadata entries"));
        }
        self.metadata_set(key, value).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Remove one metadata key. Already absent is a no-op.
    #[command(
        "player_profile.remove_metadata",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn remove_metadata(
        &mut self,
        #[principal] principal: &str,
        input: RemoveMetadataInput,
    ) -> Result<PlayerProfileState, String> {
        require_actor(principal, &input.player_id)?;
        self.require_owner(principal)?;
        let key = input.key.trim().to_string();
        if key.is_empty() {
            return Err("metadata key must not be empty".into());
        }
        if !self.metadata.contains_key(&key) {
            return Ok(self.state());
        }
        self.metadata_removed(key).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("player_profile.registered", version = 1, domain)]
    fn registered(&mut self, player_id: String, display_name: String, handle: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
        self.display_name = display_name;
        self.handle = handle;
    }

    #[event("player_profile.renamed", version = 1, domain)]
    fn renamed(&mut self, display_name: String) {
        self.display_name = display_name;
    }

    #[event("player_profile.handle_changed", version = 1, domain)]
    fn handle_changed(&mut self, handle: String) {
        self.handle = handle;
    }

    #[event("player_profile.entitlement_granted", version = 1, domain)]
    fn entitlement_granted(&mut self, entitlement: String) {
        self.entitlements.push(entitlement);
        self.entitlements.sort();
    }

    #[event("player_profile.entitlement_revoked", version = 1, domain)]
    fn entitlement_revoked(&mut self, entitlement: String) {
        self.entitlements.retain(|held| held != &entitlement);
    }

    #[event("player_profile.metadata_set", version = 1, domain)]
    fn metadata_set(&mut self, key: String, value: String) {
        self.metadata.insert(key, value);
    }

    #[event("player_profile.metadata_removed", version = 1, domain)]
    fn metadata_removed(&mut self, key: String) {
        self.metadata.remove(&key);
    }
}

impl PlayerProfile {
    /// Principal (stream id).
    pub fn id(&self) -> &str {
        self.entity.id()
    }

    /// Outward state.
    pub fn state(&self) -> PlayerProfileState {
        PlayerProfileState::from(self)
    }

    fn require_registered(&self) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("profile is not registered".into())
        } else {
            Ok(())
        }
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        self.require_registered()?;
        if self.player_id != principal {
            Err("not your profile".into())
        } else {
            Ok(())
        }
    }
}

/// [`REGISTER`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RegisterProfileInput {
    /// Profile to create (the cell shard).
    pub player_id: String,
    /// Display name.
    pub display_name: String,
    /// Handle.
    pub handle: String,
}

/// [`RENAME`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RenameProfileInput {
    /// Profile to change (the cell shard).
    pub player_id: String,
    /// New display name.
    pub display_name: String,
}

/// [`SET_HANDLE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SetHandleInput {
    /// Profile to change (the cell shard).
    pub player_id: String,
    /// New handle.
    pub handle: String,
}

/// [`GRANT_ENTITLEMENT`] / [`REVOKE_ENTITLEMENT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct EntitlementInput {
    /// Profile to change (the cell shard).
    pub player_id: String,
    /// Entitlement or badge id.
    pub entitlement: String,
}

/// [`SET_METADATA`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MetadataInput {
    /// Profile to change (the cell shard).
    pub player_id: String,
    /// Metadata key.
    pub key: String,
    /// Metadata value.
    pub value: String,
}

/// [`REMOVE_METADATA`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RemoveMetadataInput {
    /// Profile to change (the cell shard).
    pub player_id: String,
    /// Metadata key.
    pub key: String,
}

fn require_actor(principal: &str, player_id: &str) -> Result<String, String> {
    let player_id = require_id("player_id", player_id)?;
    if principal == player_id {
        Ok(player_id)
    } else {
        Err("not your profile".into())
    }
}

/// Install every player-profile command on service routes.
pub fn install_player_profile<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = PlayerProfile> + Send + Sync + 'static,
{
    routes
        .mount(Register)
        .mount(Rename)
        .mount(SetHandle)
        .mount(GrantEntitlement)
        .mount(RevokeEntitlement)
        .mount(SetMetadata)
        .mount(RemoveMetadata)
}

/// Mount every player-profile command on a `PlayerProfile` cell.
pub fn mount_player_profile(cell: AggregateCell<PlayerProfile>) -> AggregateCell<PlayerProfile> {
    cell.mount(Register)
        .mount(Rename)
        .mount(SetHandle)
        .mount(GrantEntitlement)
        .mount(RevokeEntitlement)
        .mount(SetMetadata)
        .mount(RemoveMetadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_records_identity_and_is_idempotent() {
        let mut profile = PlayerProfile::default();
        let first = profile
            .register(
                "p1",
                RegisterProfileInput {
                    player_id: "p1".into(),
                    display_name: "Ada".into(),
                    handle: "ada".into(),
                },
            )
            .unwrap();
        assert_eq!(first.player_id, "p1");
        assert_eq!(first.handle, "ada");
        let second = profile
            .register(
                "p1",
                RegisterProfileInput {
                    player_id: "p1".into(),
                    display_name: "Other".into(),
                    handle: "other".into(),
                },
            )
            .unwrap();
        assert_eq!(second.display_name, "Ada");
        assert_eq!(profile.state(), first);
    }

    #[test]
    fn rename_rejects_another_principal() {
        let mut profile = PlayerProfile::default();
        profile
            .register(
                "p1",
                RegisterProfileInput {
                    player_id: "p1".into(),
                    display_name: "Ada".into(),
                    handle: "ada".into(),
                },
            )
            .unwrap();
        let err = profile
            .rename(
                "p2",
                RenameProfileInput {
                    player_id: "p1".into(),
                    display_name: "Eve".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err, "not your profile");
    }
}
