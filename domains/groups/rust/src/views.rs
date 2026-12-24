//! Authorized rows and projection descriptors.

#![allow(missing_docs)]

use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::guild::{
    GuildCreatedDomainEvent, GuildDisbandedDomainEvent, GuildInviteAcceptedDomainEvent,
    GuildInviteDeclinedDomainEvent, GuildInvitedDomainEvent, GuildKickedDomainEvent,
    GuildLeftDomainEvent, GuildRoleChangedDomainEvent,
};
use crate::party::{
    PartyCreatedDomainEvent, PartyDisbandedDomainEvent, PartyInviteAcceptedDomainEvent,
    PartyInviteDeclinedDomainEvent, PartyInviteRevokedDomainEvent, PartyInvitedDomainEvent,
    PartyKickedDomainEvent, PartyLeaderLeftDomainEvent, PartyLeaderTransferredDomainEvent,
    PartyLeftDomainEvent, PartyReadyChangedDomainEvent,
};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// One `guilds` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("guilds")]
pub struct Guilds {
    /// Guild id.
    #[id("guild_id")]
    pub guild_id: String,
    /// Display name.
    pub name: String,
    /// `active` or `disbanded`.
    pub status: String,
    /// Leader.
    pub leader_id: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// Member count.
    pub member_count: i64,
}

/// One `parties` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("parties")]
pub struct Parties {
    /// Party id.
    #[id("party_id")]
    pub party_id: String,
    /// `active` or `disbanded`.
    pub status: String,
    /// Leader.
    pub leader_id: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Ready members.
    pub ready_ids: Vec<String>,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// Member count.
    pub member_count: i64,
    /// Every member is ready.
    pub all_ready: bool,
}

impl AuthorizedReadModel for Guilds {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Parties {
    /// Parties are private groups. Players may list discovery fields only;
    /// roster, pending invites, and ready state stay off the public surface.
    /// Moderators and admins see the full row.
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read().columns(["party_id", "status", "leader_id", "member_count"]),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

/// Upsert a [`Guilds`] row.
#[allow(non_snake_case)]
pub fn SaveGuild() -> Mutation<()> {
    mutation_file!("src/groups/mutations/save_guild.mutation.graphql")
}

/// Upsert a [`Parties`] row.
#[allow(non_snake_case)]
pub fn SaveParty() -> Mutation<()> {
    mutation_file!("src/groups/mutations/save_party.mutation.graphql")
}

distributed::projection! {
    pub const GUILDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_guilds",
        version: 1,
        model: Guilds,
        source: aggregate_snapshot,
        on {
            events: [
                GuildCreatedDomainEvent,
                GuildInvitedDomainEvent,
                GuildInviteAcceptedDomainEvent,
                GuildInviteDeclinedDomainEvent,
                GuildLeftDomainEvent,
                GuildKickedDomainEvent,
                GuildRoleChangedDomainEvent,
                GuildDisbandedDomainEvent,
            ],
            mutation: SaveGuild,
            input: { guild: body },
        },
    };
}

distributed::projection! {
    pub const PARTIES: ProjectionDescriptor<EventualOnly> = {
        name: "project_parties",
        version: 1,
        model: Parties,
        source: aggregate_snapshot,
        on {
            events: [
                PartyCreatedDomainEvent,
                PartyInvitedDomainEvent,
                PartyInviteAcceptedDomainEvent,
                PartyInviteDeclinedDomainEvent,
                PartyInviteRevokedDomainEvent,
                PartyLeftDomainEvent,
                PartyLeaderLeftDomainEvent,
                PartyKickedDomainEvent,
                PartyLeaderTransferredDomainEvent,
                PartyReadyChangedDomainEvent,
                PartyDisbandedDomainEvent,
            ],
            mutation: SaveParty,
            input: { party: body },
        },
    };
}
