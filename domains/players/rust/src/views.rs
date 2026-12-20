//! Authorized rows and projection descriptors.

#![allow(missing_docs)]

use distributed::graphql::claim;
use distributed::graphql::col;
use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::play_session::{
    PlaySessionDisconnectedDomainEvent, PlaySessionHeartbeatDomainEvent,
    PlaySessionLoggedInDomainEvent,
};
use crate::player_profile::{
    PlayerProfileEntitlementGrantedDomainEvent, PlayerProfileEntitlementRevokedDomainEvent,
    PlayerProfileHandleChangedDomainEvent, PlayerProfileMetadataRemovedDomainEvent,
    PlayerProfileMetadataSetDomainEvent, PlayerProfileRegisteredDomainEvent,
    PlayerProfileRenamedDomainEvent,
};
use crate::roles::PLAYER_ROLE;

/// One `player_profiles` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_profiles")]
pub struct PlayerProfiles {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Display name.
    pub display_name: String,
    /// Handle.
    pub handle: String,
    /// Entitlements and badges.
    pub entitlements: Vec<String>,
    /// Metadata JSON object.
    pub metadata_json: String,
}

/// One `play_sessions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("play_sessions")]
pub struct PlaySessions {
    /// Session id.
    #[id("session_id")]
    pub session_id: String,
    /// Owning player.
    pub player_id: String,
    /// `connected` or `disconnected`.
    pub status: String,
    /// Login time (Unix ms).
    pub started_at_ms: i64,
    /// Last heartbeat (Unix ms).
    pub last_heartbeat_ms: i64,
    /// Disconnect time, or 0.
    pub ended_at_ms: i64,
}

impl AuthorizedReadModel for PlayerProfiles {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for PlaySessions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

/// Upsert a [`PlayerProfiles`] row.
#[allow(non_snake_case)]
pub fn SavePlayerProfile() -> Mutation<()> {
    mutation_file!("src/players/mutations/save_player_profile.mutation.graphql")
}

/// Upsert a [`PlaySessions`] row.
#[allow(non_snake_case)]
pub fn SavePlaySession() -> Mutation<()> {
    mutation_file!("src/players/mutations/save_play_session.mutation.graphql")
}

distributed::projection! {
    pub const PLAYER_PROFILES: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_profiles",
        version: 1,
        model: PlayerProfiles,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerProfileRegisteredDomainEvent,
                PlayerProfileRenamedDomainEvent,
                PlayerProfileHandleChangedDomainEvent,
                PlayerProfileEntitlementGrantedDomainEvent,
                PlayerProfileEntitlementRevokedDomainEvent,
                PlayerProfileMetadataSetDomainEvent,
                PlayerProfileMetadataRemovedDomainEvent,
            ],
            mutation: SavePlayerProfile,
            input: { profile: body },
        },
    };
}

distributed::projection! {
    pub const PLAY_SESSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_play_sessions",
        version: 1,
        model: PlaySessions,
        source: aggregate_snapshot,
        on {
            events: [
                PlaySessionLoggedInDomainEvent,
                PlaySessionHeartbeatDomainEvent,
                PlaySessionDisconnectedDomainEvent,
            ],
            mutation: SavePlaySession,
            input: { session: body },
        },
    };
}
