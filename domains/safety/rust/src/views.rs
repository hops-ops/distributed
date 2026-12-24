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

use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};
use crate::sanctions::player_report::{
    PlayerReportResolvedDomainEvent, PlayerReportSubmittedDomainEvent,
};
use crate::sanctions::sanction::{
    SanctionAppealedDomainEvent, SanctionAppliedDomainEvent, SanctionExpiredDomainEvent,
    SanctionInitializedDomainEvent, SanctionRevokedDomainEvent,
};

/// One `player_reports` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_reports")]
pub struct PlayerReports {
    /// Report id.
    #[id("report_id")]
    pub report_id: String,
    /// Reporter.
    pub reporter_id: String,
    /// Subject.
    pub subject_id: String,
    /// Category.
    pub category: String,
    /// Dedup key.
    pub dedup_key: String,
    /// Status.
    pub status: String,
    /// Evidence JSON.
    pub evidence_json: String,
    /// Resolution.
    pub resolution: String,
    /// Resolver.
    pub resolver_id: String,
}

/// One `sanctions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("sanctions")]
pub struct Sanctions {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Active kinds.
    pub active_kinds: Vec<String>,
    /// Mute active.
    pub muted: bool,
    /// Queue cooldown active.
    pub queue_cooldown: bool,
    /// Ban active.
    pub banned: bool,
    /// Records JSON.
    pub records_json: String,
    /// Trail length.
    pub trail_len: i64,
}

impl AuthorizedReadModel for PlayerReports {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Sanctions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read()
                    .all_columns()
                    .rows(col("player_id").eq(claim("x-user-id"))),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

/// Upsert a [`PlayerReports`] row.
#[allow(non_snake_case)]
pub fn SavePlayerReport() -> Mutation<()> {
    mutation_file!("src/safety/mutations/save_player_report.mutation.graphql")
}

/// Upsert a [`Sanctions`] row.
#[allow(non_snake_case)]
pub fn SaveSanction() -> Mutation<()> {
    mutation_file!("src/safety/mutations/save_sanction.mutation.graphql")
}

distributed::projection! {
    pub const PLAYER_REPORTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_reports",
        version: 1,
        model: PlayerReports,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerReportSubmittedDomainEvent,
                PlayerReportResolvedDomainEvent,
            ],
            mutation: SavePlayerReport,
            input: { report: body },
        },
    };
}

distributed::projection! {
    pub const SANCTIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_sanctions",
        version: 1,
        model: Sanctions,
        source: aggregate_snapshot,
        on {
            events: [
                SanctionInitializedDomainEvent,
                SanctionAppliedDomainEvent,
                SanctionAppealedDomainEvent,
                SanctionRevokedDomainEvent,
                SanctionExpiredDomainEvent,
            ],
            mutation: SaveSanction,
            input: { sanction: body },
        },
    };
}
