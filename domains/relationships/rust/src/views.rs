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

use crate::communication::{
    CommunicationPreferencesBlockedDomainEvent,
    CommunicationPreferencesChatSettingsChangedDomainEvent,
    CommunicationPreferencesInitializedDomainEvent, CommunicationPreferencesMutedDomainEvent,
    CommunicationPreferencesUnblockedDomainEvent, CommunicationPreferencesUnmutedDomainEvent,
};
use crate::roles::PLAYER_ROLE;
use crate::social::player_mail::{
    PlayerMailAttachmentsClaimedDomainEvent, PlayerMailDeletedDomainEvent,
    PlayerMailDeliveredDomainEvent, PlayerMailExpiredDomainEvent, PlayerMailInitializedDomainEvent,
    PlayerMailReadDomainEvent,
};
use crate::social::relationship::{
    RelationshipBlockedDomainEvent, RelationshipFriendRecordedDomainEvent,
    RelationshipFriendRemovedDomainEvent, RelationshipFriendRequestAcceptedDomainEvent,
    RelationshipFriendRequestDeclinedDomainEvent, RelationshipFriendRequestReceivedDomainEvent,
    RelationshipFriendRequestSentDomainEvent, RelationshipInitializedDomainEvent,
    RelationshipMutedDomainEvent, RelationshipOutgoingCancelledDomainEvent,
    RelationshipPeerClearedDomainEvent, RelationshipUnblockedDomainEvent,
    RelationshipUnmutedDomainEvent,
};

/// One `communication_preferences` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("communication_preferences")]
pub struct CommunicationPreferences {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Muted players.
    pub muted: Vec<String>,
    /// Blocked players.
    pub blocked: Vec<String>,
    /// Whispers accepted.
    pub allow_whispers: bool,
    /// Party chat accepted.
    pub allow_party_chat: bool,
    /// Guild chat accepted.
    pub allow_guild_chat: bool,
}

/// One `relationships` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("relationships")]
pub struct Relationships {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Friends.
    pub friends: Vec<String>,
    /// Incoming requests.
    pub incoming: Vec<String>,
    /// Outgoing requests.
    pub outgoing: Vec<String>,
    /// Blocked players.
    pub blocked: Vec<String>,
    /// Muted players.
    pub muted: Vec<String>,
}

/// One `player_mail` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_mail")]
pub struct PlayerMail {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Message count.
    pub message_count: i64,
    /// Unread count.
    pub unread_count: i64,
    /// Unclaimed attachment count.
    pub unclaimed_count: i64,
    /// Inbox JSON.
    pub messages_json: String,
    /// Last claimed mail id.
    pub last_claimed_mail_id: String,
    /// Last claim grants JSON.
    pub last_claim_grants_json: String,
}

impl AuthorizedReadModel for CommunicationPreferences {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Relationships {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for PlayerMail {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

/// Upsert a [`CommunicationPreferences`] row.
#[allow(non_snake_case)]
pub fn SaveCommunicationPreferences() -> Mutation<()> {
    mutation_file!("src/social/mutations/save_communication_preferences.mutation.graphql")
}

/// Upsert a [`Relationships`] row.
#[allow(non_snake_case)]
pub fn SaveRelationship() -> Mutation<()> {
    mutation_file!("src/social/mutations/save_relationship.mutation.graphql")
}

/// Upsert a [`PlayerMail`] row.
#[allow(non_snake_case)]
pub fn SavePlayerMail() -> Mutation<()> {
    mutation_file!("src/social/mutations/save_player_mail.mutation.graphql")
}

distributed::projection! {
    pub const COMMUNICATION_PREFERENCES: ProjectionDescriptor<EventualOnly> = {
        name: "project_communication_preferences",
        version: 1,
        model: CommunicationPreferences,
        source: aggregate_snapshot,
        on {
            events: [
                CommunicationPreferencesInitializedDomainEvent,
                CommunicationPreferencesMutedDomainEvent,
                CommunicationPreferencesUnmutedDomainEvent,
                CommunicationPreferencesBlockedDomainEvent,
                CommunicationPreferencesUnblockedDomainEvent,
                CommunicationPreferencesChatSettingsChangedDomainEvent,
            ],
            mutation: SaveCommunicationPreferences,
            input: { preferences: body },
        },
    };
}

distributed::projection! {
    pub const RELATIONSHIPS: ProjectionDescriptor<EventualOnly> = {
        name: "project_relationships",
        version: 1,
        model: Relationships,
        source: aggregate_snapshot,
        on {
            events: [
                RelationshipInitializedDomainEvent,
                RelationshipFriendRequestSentDomainEvent,
                RelationshipFriendRequestReceivedDomainEvent,
                RelationshipFriendRequestAcceptedDomainEvent,
                RelationshipFriendRequestDeclinedDomainEvent,
                RelationshipFriendRemovedDomainEvent,
                RelationshipFriendRecordedDomainEvent,
                RelationshipPeerClearedDomainEvent,
                RelationshipOutgoingCancelledDomainEvent,
                RelationshipBlockedDomainEvent,
                RelationshipUnblockedDomainEvent,
                RelationshipMutedDomainEvent,
                RelationshipUnmutedDomainEvent,
            ],
            mutation: SaveRelationship,
            input: { relationship: body },
        },
    };
}

distributed::projection! {
    pub const PLAYER_MAIL: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_mail",
        version: 1,
        model: PlayerMail,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerMailInitializedDomainEvent,
                PlayerMailDeliveredDomainEvent,
                PlayerMailReadDomainEvent,
                PlayerMailAttachmentsClaimedDomainEvent,
                PlayerMailDeletedDomainEvent,
                PlayerMailExpiredDomainEvent,
            ],
            mutation: SavePlayerMail,
            input: { mail: body },
        },
    };
}
