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

use crate::inventory::{
    InventoryDeliveryReplayedDomainEvent, InventoryIncomingReceivedDomainEvent,
    InventoryItemEquippedDomainEvent, InventoryItemUnequippedDomainEvent,
    InventoryItemsConsumedDomainEvent, InventoryItemsCraftedDomainEvent,
    InventoryItemsGrantedDomainEvent, InventoryItemsLockedDomainEvent,
    InventoryItemsUnlockedDomainEvent, InventoryLockTombstonedDomainEvent,
    InventoryLockedDeliveredDomainEvent, InventoryOpRecordedDomainEvent,
    InventoryTransferAbortedDomainEvent, InventoryTransferCommittedDomainEvent,
    InventoryTransferPreparedDomainEvent,
};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};
use crate::store::catalog::ItemCatalogPublishedDomainEvent;
use crate::store::code::{RedemptionCodeClaimedDomainEvent, RedemptionCodeCreatedDomainEvent};
use crate::store::loot::LootRollRolledDomainEvent;
use crate::store::offer::{StoreOfferOfferCreatedDomainEvent, StoreOfferPurchasedDomainEvent};
use crate::trade::auction::{
    AuctionListingBidPlacedDomainEvent, AuctionListingBoughtOutDomainEvent,
    AuctionListingCancelledDomainEvent, AuctionListingCreatedDomainEvent,
    AuctionListingSettledDomainEvent,
};
use crate::trade::session::{
    TradeSessionCancelledDomainEvent, TradeSessionCommittedDomainEvent,
    TradeSessionCompletedDomainEvent, TradeSessionConfirmedDomainEvent,
    TradeSessionOfferLockedDomainEvent, TradeSessionOfferProposedDomainEvent,
    TradeSessionOpenedDomainEvent,
};
use crate::wallet::{
    WalletCreditedDomainEvent, WalletDebitedDomainEvent, WalletHeldDomainEvent,
    WalletHoldCapturedDomainEvent, WalletHoldReleasedDomainEvent, WalletHoldTombstonedDomainEvent,
    WalletTransferAbortedDomainEvent, WalletTransferCapturedDomainEvent,
    WalletTransferCommittedDomainEvent, WalletTransferCreditedDomainEvent,
    WalletTransferPreparedDomainEvent, WalletTxRecordedDomainEvent,
};

/// One `inventories` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("inventories")]
pub struct Inventories {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Stacks JSON.
    pub stacks_json: String,
    /// Unique instances JSON.
    pub instances_json: String,
    /// Equipment JSON.
    pub equipment_json: String,
    /// Locks JSON.
    pub locks_json: String,
    /// Stack count.
    pub stack_count: i64,
    /// Instance count.
    pub instance_count: i64,
}

/// One `wallets` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("wallets")]
pub struct Wallets {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Balances JSON.
    pub balances_json: String,
    /// Holds JSON.
    pub holds_json: String,
    /// Ledger length.
    pub ledger_len: i64,
}

/// One `trade_sessions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("trade_sessions")]
pub struct TradeSessions {
    /// Trade id.
    #[id("trade_id")]
    pub trade_id: String,
    /// Initiator.
    pub initiator_id: String,
    /// Counterparty.
    pub counterparty_id: String,
    /// Status.
    pub status: String,
    /// Initiator offer JSON.
    pub initiator_offer_json: String,
    /// Counterparty offer JSON.
    pub counterparty_offer_json: String,
    /// Initiator locked.
    pub initiator_locked: bool,
    /// Counterparty locked.
    pub counterparty_locked: bool,
    /// Initiator confirmed.
    pub initiator_confirmed: bool,
    /// Counterparty confirmed.
    pub counterparty_confirmed: bool,
}

/// One `auction_listings` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("auction_listings")]
pub struct AuctionListings {
    /// Listing id.
    #[id("listing_id")]
    pub listing_id: String,
    /// Seller.
    pub seller_id: String,
    /// Status.
    pub status: String,
    /// Currency.
    pub currency: String,
    /// High bid.
    pub high_bid: i64,
    /// High bidder.
    pub high_bidder_id: String,
    /// Buyout.
    pub buyout: i64,
    /// House fee bps.
    pub house_fee_bps: i64,
    /// Bid count.
    pub bid_count: i64,
    /// Refunds JSON.
    pub refunds_json: String,
    /// End time.
    pub ends_at_ms: i64,
}

/// One `item_catalogs` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("item_catalogs")]
pub struct ItemCatalogs {
    /// Catalog id.
    #[id("catalog_id")]
    pub catalog_id: String,
    /// Version.
    pub version: i64,
    /// Item count.
    pub item_count: i64,
    /// Items JSON.
    pub items_json: String,
    /// Loot tables JSON.
    pub loot_tables_json: String,
}

/// One `store_offers` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("store_offers")]
pub struct StoreOffers {
    /// Offer id.
    #[id("offer_id")]
    pub offer_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: i64,
    /// Currency.
    pub currency: String,
    /// Price.
    pub price: i64,
    /// Window start.
    pub starts_at_ms: i64,
    /// Window end.
    pub ends_at_ms: i64,
    /// Purchase limit.
    pub purchase_limit: i64,
    /// Entitlement.
    pub entitlement: String,
    /// Purchase count.
    pub purchase_count: i64,
}

/// One `redemption_codes` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("redemption_codes")]
pub struct RedemptionCodes {
    /// Code id.
    #[id("code_id")]
    pub code_id: String,
    /// Max uses.
    pub max_uses: i64,
    /// Uses.
    pub uses: i64,
    /// Expiry.
    pub expires_at_ms: i64,
    /// Reward item.
    pub reward_item_def_id: String,
    /// Reward quantity.
    pub reward_quantity: i64,
    /// Reward currency.
    pub reward_currency: String,
    /// Reward amount.
    pub reward_amount: i64,
}

/// One `loot_rolls` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("loot_rolls")]
pub struct LootRolls {
    /// Roll id.
    #[id("roll_id")]
    pub roll_id: String,
    /// Table id.
    pub table_id: String,
    /// Player.
    pub player_id: String,
    /// Seed.
    pub seed: i64,
    /// Chosen item.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: i64,
    /// Table index.
    pub index: i64,
}

impl AuthorizedReadModel for Inventories {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Wallets {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for TradeSessions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for AuctionListings {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for ItemCatalogs {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for StoreOffers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for RedemptionCodes {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ADMIN_ROLE, read().all_columns())
            .grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for LootRolls {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

/// Upsert an [`Inventories`] row.
#[allow(non_snake_case)]
pub fn SaveInventory() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_inventory.mutation.graphql")
}

/// Upsert a [`Wallets`] row.
#[allow(non_snake_case)]
pub fn SaveWallet() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_wallet.mutation.graphql")
}

/// Upsert a [`TradeSessions`] row.
#[allow(non_snake_case)]
pub fn SaveTradeSession() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_trade_session.mutation.graphql")
}

/// Upsert an [`AuctionListings`] row.
#[allow(non_snake_case)]
pub fn SaveAuctionListing() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_auction_listing.mutation.graphql")
}

/// Upsert an [`ItemCatalogs`] row.
#[allow(non_snake_case)]
pub fn SaveItemCatalog() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_item_catalog.mutation.graphql")
}

/// Upsert a [`StoreOffers`] row.
#[allow(non_snake_case)]
pub fn SaveStoreOffer() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_store_offer.mutation.graphql")
}

/// Upsert a [`RedemptionCodes`] row.
#[allow(non_snake_case)]
pub fn SaveRedemptionCode() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_redemption_code.mutation.graphql")
}

/// Upsert a [`LootRolls`] row.
#[allow(non_snake_case)]
pub fn SaveLootRoll() -> Mutation<()> {
    mutation_file!("src/economy/mutations/save_loot_roll.mutation.graphql")
}

distributed::projection! {
    pub const INVENTORIES: ProjectionDescriptor<EventualOnly> = {
        name: "project_inventories",
        version: 1,
        model: Inventories,
        source: aggregate_snapshot,
        on {
            events: [
                InventoryItemsGrantedDomainEvent,
                InventoryItemsConsumedDomainEvent,
                InventoryItemsLockedDomainEvent,
                InventoryItemsUnlockedDomainEvent,
                InventoryLockTombstonedDomainEvent,
                InventoryItemEquippedDomainEvent,
                InventoryItemUnequippedDomainEvent,
                InventoryItemsCraftedDomainEvent,
                InventoryLockedDeliveredDomainEvent,
                InventoryOpRecordedDomainEvent,
                InventoryDeliveryReplayedDomainEvent,
                InventoryTransferPreparedDomainEvent,
                InventoryTransferCommittedDomainEvent,
                InventoryTransferAbortedDomainEvent,
                InventoryIncomingReceivedDomainEvent,
            ],
            mutation: SaveInventory,
            input: { inventory: body },
        },
    };
}

distributed::projection! {
    pub const WALLETS: ProjectionDescriptor<EventualOnly> = {
        name: "project_wallets",
        version: 1,
        model: Wallets,
        source: aggregate_snapshot,
        on {
            events: [
                WalletCreditedDomainEvent,
                WalletDebitedDomainEvent,
                WalletHeldDomainEvent,
                WalletHoldCapturedDomainEvent,
                WalletHoldReleasedDomainEvent,
                WalletHoldTombstonedDomainEvent,
                WalletTxRecordedDomainEvent,
                WalletTransferPreparedDomainEvent,
                WalletTransferCommittedDomainEvent,
                WalletTransferAbortedDomainEvent,
                WalletTransferCapturedDomainEvent,
                WalletTransferCreditedDomainEvent,
            ],
            mutation: SaveWallet,
            input: { wallet: body },
        },
    };
}

distributed::projection! {
    pub const TRADE_SESSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_trade_sessions",
        version: 1,
        model: TradeSessions,
        source: aggregate_snapshot,
        on {
            events: [
                TradeSessionOpenedDomainEvent,
                TradeSessionOfferProposedDomainEvent,
                TradeSessionOfferLockedDomainEvent,
                TradeSessionConfirmedDomainEvent,
                TradeSessionCancelledDomainEvent,
                TradeSessionCompletedDomainEvent,
                TradeSessionCommittedDomainEvent,
            ],
            mutation: SaveTradeSession,
            input: { trade: body },
        },
    };
}

distributed::projection! {
    pub const AUCTION_LISTINGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_auction_listings",
        version: 1,
        model: AuctionListings,
        source: aggregate_snapshot,
        on {
            events: [
                AuctionListingCreatedDomainEvent,
                AuctionListingBidPlacedDomainEvent,
                AuctionListingBoughtOutDomainEvent,
                AuctionListingCancelledDomainEvent,
                AuctionListingSettledDomainEvent,
            ],
            mutation: SaveAuctionListing,
            input: { listing: body },
        },
    };
}

distributed::projection! {
    pub const ITEM_CATALOGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_item_catalogs",
        version: 1,
        model: ItemCatalogs,
        source: aggregate_snapshot,
        on {
            events: [ItemCatalogPublishedDomainEvent],
            mutation: SaveItemCatalog,
            input: { catalog: body },
        },
    };
}

distributed::projection! {
    pub const STORE_OFFERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_store_offers",
        version: 1,
        model: StoreOffers,
        source: aggregate_snapshot,
        on {
            events: [
                StoreOfferOfferCreatedDomainEvent,
                StoreOfferPurchasedDomainEvent,
            ],
            mutation: SaveStoreOffer,
            input: { offer: body },
        },
    };
}

distributed::projection! {
    pub const REDEMPTION_CODES: ProjectionDescriptor<EventualOnly> = {
        name: "project_redemption_codes",
        version: 1,
        model: RedemptionCodes,
        source: aggregate_snapshot,
        on {
            events: [
                RedemptionCodeCreatedDomainEvent,
                RedemptionCodeClaimedDomainEvent,
            ],
            mutation: SaveRedemptionCode,
            input: { code: body },
        },
    };
}

distributed::projection! {
    pub const LOOT_ROLLS: ProjectionDescriptor<EventualOnly> = {
        name: "project_loot_rolls",
        version: 1,
        model: LootRolls,
        source: aggregate_snapshot,
        on {
            events: [LootRollRolledDomainEvent],
            mutation: SaveLootRoll,
            input: { roll: body },
        },
    };
}
