//! GraphQL read-model views of the toolkit aggregates.
//!
//! Each domain event carries the aggregate's whole post-transition state, so
//! a row is an upsert fenced on the cell's aggregate sequence
//! (`source: aggregate_snapshot`). Mount [`projectors`] on a consumer
//! service fed by the bus the cells' outbox reaches.

#![allow(missing_docs)]

use distributed::graphql::SurfaceProjector;
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::RelationalReadModel;
use distributed::table::ReadModelCatalog;

#[cfg(test)]
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};
#[cfg(test)]
use distributed::graphql::AuthorizedReadModel;

pub use distributed_domain_content::views::*;
pub use distributed_domain_economy::views::*;
pub use distributed_domain_groups::views::*;
pub use distributed_domain_matches::views::*;
pub use distributed_domain_players::views::*;
pub use distributed_domain_progression::views::*;
pub use distributed_domain_relationships::views::*;
pub use distributed_domain_safety::views::*;

/// Application of the read model (catalog and projector owner).
pub const APPLICATION: &str = "game-toolkit";

/// Player identity, session, and channel-setting tables.
pub fn player_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(PlayerProfiles::schema().clone())
        .table_schema(PlaySessions::schema().clone())
        .table_schema(CommunicationPreferences::schema().clone())
}

/// Party, guild, relationship, and mail tables.
pub fn group_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(Guilds::schema().clone())
        .table_schema(Parties::schema().clone())
        .table_schema(Relationships::schema().clone())
        .table_schema(PlayerMail::schema().clone())
}

/// Matchmaking, rating, and lobby tables.
pub fn match_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(MatchmakingPools::schema().clone())
        .table_schema(SkillRatings::schema().clone())
        .table_schema(Lobbies::schema().clone())
}

/// Inventory, wallet, trade, auction, and store tables.
pub fn economy_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(Inventories::schema().clone())
        .table_schema(Wallets::schema().clone())
        .table_schema(TradeSessions::schema().clone())
        .table_schema(AuctionListings::schema().clone())
        .table_schema(ItemCatalogs::schema().clone())
        .table_schema(StoreOffers::schema().clone())
        .table_schema(RedemptionCodes::schema().clone())
        .table_schema(LootRolls::schema().clone())
}

/// Progression and leaderboard tables.
pub fn progression_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(Progressions::schema().clone())
        .table_schema(QuestTrackers::schema().clone())
        .table_schema(SeasonPasses::schema().clone())
        .table_schema(Achievements::schema().clone())
        .table_schema(Leaderboards::schema().clone())
        .table_schema(SeasonRollovers::schema().clone())
}

/// Review, release, and generation tables.
pub fn content_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(ContentReviews::schema().clone())
        .table_schema(ContentReleases::schema().clone())
        .table_schema(GenerationJobs::schema().clone())
}

/// Report and sanction tables.
pub fn safety_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(PlayerReports::schema().clone())
        .table_schema(Sanctions::schema().clone())
}

/// Physical read-model catalog.
pub fn read_model_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(PlayerProfiles::schema().clone())
        .table_schema(PlaySessions::schema().clone())
        .table_schema(CommunicationPreferences::schema().clone())
        .table_schema(Guilds::schema().clone())
        .table_schema(Parties::schema().clone())
        .table_schema(ContentReviews::schema().clone())
        .table_schema(ContentReleases::schema().clone())
        .table_schema(GenerationJobs::schema().clone())
        .table_schema(MatchmakingPools::schema().clone())
        .table_schema(SkillRatings::schema().clone())
        .table_schema(Lobbies::schema().clone())
        .table_schema(Inventories::schema().clone())
        .table_schema(Wallets::schema().clone())
        .table_schema(TradeSessions::schema().clone())
        .table_schema(AuctionListings::schema().clone())
        .table_schema(ItemCatalogs::schema().clone())
        .table_schema(StoreOffers::schema().clone())
        .table_schema(RedemptionCodes::schema().clone())
        .table_schema(LootRolls::schema().clone())
        .table_schema(Relationships::schema().clone())
        .table_schema(PlayerMail::schema().clone())
        .table_schema(Progressions::schema().clone())
        .table_schema(QuestTrackers::schema().clone())
        .table_schema(SeasonPasses::schema().clone())
        .table_schema(Achievements::schema().clone())
        .table_schema(Leaderboards::schema().clone())
        .table_schema(SeasonRollovers::schema().clone())
        .table_schema(PlayerReports::schema().clone())
        .table_schema(Sanctions::schema().clone())
}

/// Modeled projectors for every toolkit view, in catalog order.
pub fn projectors() -> [SurfaceProjector; 29] {
    let mounts = LocalProjectionMounts::builder(APPLICATION, "ordered-domain-events")
        .eventual(PLAYER_PROFILES)
        .eventual(PLAY_SESSIONS)
        .eventual(COMMUNICATION_PREFERENCES)
        .eventual(GUILDS)
        .eventual(PARTIES)
        .eventual(CONTENT_REVIEWS)
        .eventual(CONTENT_RELEASES)
        .eventual(GENERATION_JOBS)
        .eventual(MATCHMAKING_POOLS)
        .eventual(SKILL_RATINGS)
        .eventual(LOBBIES)
        .eventual(INVENTORIES)
        .eventual(WALLETS)
        .eventual(TRADE_SESSIONS)
        .eventual(AUCTION_LISTINGS)
        .eventual(ITEM_CATALOGS)
        .eventual(STORE_OFFERS)
        .eventual(REDEMPTION_CODES)
        .eventual(LOOT_ROLLS)
        .eventual(RELATIONSHIPS)
        .eventual(PLAYER_MAIL)
        .eventual(PROGRESSIONS)
        .eventual(QUEST_TRACKERS)
        .eventual(SEASON_PASSES)
        .eventual(ACHIEVEMENTS)
        .eventual(LEADERBOARDS)
        .eventual(SEASON_ROLLOVERS)
        .eventual(PLAYER_REPORTS)
        .eventual(SANCTIONS)
        .build()
        .expect("game toolkit projections");
    [
        mounts.projector(PLAYER_PROFILES),
        mounts.projector(PLAY_SESSIONS),
        mounts.projector(COMMUNICATION_PREFERENCES),
        mounts.projector(GUILDS),
        mounts.projector(PARTIES),
        mounts.projector(CONTENT_REVIEWS),
        mounts.projector(CONTENT_RELEASES),
        mounts.projector(GENERATION_JOBS),
        mounts.projector(MATCHMAKING_POOLS),
        mounts.projector(SKILL_RATINGS),
        mounts.projector(LOBBIES),
        mounts.projector(INVENTORIES),
        mounts.projector(WALLETS),
        mounts.projector(TRADE_SESSIONS),
        mounts.projector(AUCTION_LISTINGS),
        mounts.projector(ITEM_CATALOGS),
        mounts.projector(STORE_OFFERS),
        mounts.projector(REDEMPTION_CODES),
        mounts.projector(LOOT_ROLLS),
        mounts.projector(RELATIONSHIPS),
        mounts.projector(PLAYER_MAIL),
        mounts.projector(PROGRESSIONS),
        mounts.projector(QUEST_TRACKERS),
        mounts.projector(SEASON_PASSES),
        mounts.projector(ACHIEVEMENTS),
        mounts.projector(LEADERBOARDS),
        mounts.projector(SEASON_ROLLOVERS),
        mounts.projector(PLAYER_REPORTS),
        mounts.projector(SANCTIONS),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_projectors_compile_against_every_outward_event() {
        assert_eq!(read_model_catalog().tables.len(), 29);
        let projectors = projectors();
        assert_eq!(projectors.len(), 29);
    }

    #[test]
    fn party_permissions_grant_players_moderators_and_admins() {
        let grants = Parties::permissions().by_role();
        assert!(grants.contains_key(PLAYER_ROLE));
        assert!(grants.contains_key(MODERATOR_ROLE));
        assert!(grants.contains_key(ADMIN_ROLE));
    }
}
