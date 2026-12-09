//! The `player_stats` read model: one row per Crawler, the post-kill
//! [`CrawlerState`](crate::CrawlerState) carried by every
//! `crawler.mob_killed` domain event.
//!
//! Projected from the bus by every reader that needs it, each with its own
//! consumer identity and its own database: `mobpit_service` (GraphQL
//! `@live` leaderboard) and the zone server (the crawler list behind
//! `/dev/mobpit/crawlers` and the leaderboard rebuild). celld cannot list
//! cells, and a cell every player passes through would be a global hot
//! spot; the read model is the list.

use distributed::graphql::SurfaceProjector;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::ReadModelCatalog;
use serde::{Deserialize, Serialize};

use crate::CrawlerMobKilledDomainEvent;

/// Application of the read model (catalog and projector owner).
pub const APPLICATION: &str = "mobpit";

/// One player's settled progress (a projection of their Crawler cell).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_stats")]
pub struct PlayerStats {
    /// Principal (the verified session's user id).
    #[id("player_id")]
    pub player_id: String,
    /// Display name at the last kill.
    pub name: String,
    /// Total XP (decided by the Crawler cell, never by a caller).
    pub xp: i64,
    /// Mobs killed.
    pub kills: i64,
    /// Level for `xp`.
    pub level: i64,
}

/// Upsert one `player_stats` row from the domain event's state body.
#[allow(non_snake_case)]
pub fn SavePlayerStats() -> Mutation<()> {
    mutation_file!("src/mutations/save_player_stats.mutation.graphql")
}

distributed::projection! {
    pub const PLAYER_STATS: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_stats",
        version: 2,
        model: PlayerStats,
        // Every event carries the Crawler's whole post-kill state, and the
        // outbox Queue retries a refused relay after later kills went
        // through: a late, older state must not overwrite a newer row.
        source: aggregate_snapshot,
        on {
            events: [CrawlerMobKilledDomainEvent],
            mutation: SavePlayerStats,
            input: { player: body },
        },
    };
}

/// Physical read-model catalog (`player_stats`).
pub fn read_model_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION).table_schema(PlayerStats::schema().clone())
}

/// The modeled projector mount for [`PLAYER_STATS`].
pub fn projector() -> SurfaceProjector {
    LocalProjectionMounts::builder(APPLICATION, "ordered-domain-events")
        .eventual(PLAYER_STATS)
        .build()
        .expect("player stats projection")
        .projector(PLAYER_STATS)
}
