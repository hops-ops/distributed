//! Escrow-backed auction listings.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected};
use crate::error::{
    require_amount, require_currency, require_id, require_op_id, require_quantity,
    AUCTION_BIDS_MAX, HOUSE_FEE_BPS_MAX,
};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `AuctionListing:{listing_id}`).
pub const AUCTION_LISTING: &str = "AuctionListing";

/// Auction is accepting bids.
pub const AUCTION_ACTIVE: &str = "active";
/// Buyout or settle chose a winner; payout pending.
pub const AUCTION_SOLD: &str = "sold";
/// Seller cancelled.
pub const AUCTION_CANCELLED: &str = "cancelled";
/// Winner paid and seller received proceeds.
pub const AUCTION_SETTLED: &str = "settled";

/// One bid on an auction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuctionBid {
    /// Bidder.
    pub bidder_id: String,
    /// Amount.
    pub amount: u64,
    /// Hold id for this bid.
    pub hold_id: String,
}

/// Escrow-backed auction listing.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct AuctionListing {
    entity: Entity,
    listing_id: String,
    seller_id: String,
    item_def_id: String,
    instance_id: String,
    quantity: u32,
    currency: String,
    min_bid: u64,
    buyout: u64,
    house_fee_bps: u32,
    status: String,
    high_bidder_id: String,
    high_bid: u64,
    high_hold_id: String,
    bids: Vec<AuctionBid>,
    ends_at_ms: u64,
    item_lock_id: String,
}

/// Event payload for creating a listing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedListing {
    /// Listing id.
    pub listing_id: String,
    /// Seller.
    pub seller_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Unique instance.
    pub instance_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Currency.
    pub currency: String,
    /// Minimum bid.
    pub min_bid: u64,
    /// Buyout.
    pub buyout: u64,
    /// House fee bps.
    pub house_fee_bps: u32,
    /// End time.
    pub ends_at_ms: u64,
    /// Item lock id.
    pub item_lock_id: String,
}

/// Post-transition listing: one `auction_listings` row.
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
pub struct AuctionListingState {
    /// Listing id.
    pub listing_id: String,
    /// Seller.
    pub seller_id: String,
    /// Status.
    pub status: String,
    /// Currency.
    pub currency: String,
    /// Current high bid.
    pub high_bid: u64,
    /// High bidder.
    pub high_bidder_id: String,
    /// Buyout price (`0` = none).
    pub buyout: u64,
    /// House fee in basis points.
    pub house_fee_bps: u32,
    /// Bid count.
    pub bid_count: u32,
    /// Outbid refunds as JSON (`[{bidder_id, amount, hold_id}]`).
    pub refunds_json: String,
    /// Ends at Unix ms.
    pub ends_at_ms: u64,
}

impl From<&AuctionListing> for AuctionListingState {
    fn from(listing: &AuctionListing) -> Self {
        let refunds: Vec<&AuctionBid> = listing
            .bids
            .iter()
            .filter(|bid| bid.bidder_id != listing.high_bidder_id)
            .collect();
        Self {
            listing_id: listing.listing_id.clone(),
            seller_id: listing.seller_id.clone(),
            status: listing.status.clone(),
            currency: listing.currency.clone(),
            high_bid: listing.high_bid,
            high_bidder_id: listing.high_bidder_id.clone(),
            buyout: listing.buyout,
            house_fee_bps: listing.house_fee_bps,
            bid_count: listing.bids.len() as u32,
            refunds_json: serde_json::to_string(&refunds).unwrap_or_else(|_| "[]".into()),
            ends_at_ms: listing.ends_at_ms,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "AuctionListing",
    events = "AuctionListingEvent",
    domain_state = AuctionListingState
)]
impl AuctionListing {
    /// Create a listing. The host locks the seller's item under `item_lock_id`.
    #[command(
        "auction.create",
        shard = listing_id,
        load = create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn create_listing(
        &mut self,
        #[principal] seller: &str,
        input: CreateListingInput,
    ) -> Result<AuctionListingState, String> {
        if !self.listing_id.is_empty() {
            return Err("listing already exists".into());
        }
        let listing_id = require_id("listing_id", &input.listing_id)?;
        let seller_id = require_id("seller_id", seller)?;
        let item_def_id = require_id("item_def_id", &input.item_def_id)?;
        let quantity = require_quantity(input.quantity)?;
        let currency = require_currency(&input.currency)?;
        let min_bid = require_amount(input.min_bid)?;
        if input.house_fee_bps > HOUSE_FEE_BPS_MAX {
            return Err("house_fee_bps must be 0..=10000".into());
        }
        if input.buyout > 0 && input.buyout < min_bid {
            return Err("buyout must be at least min_bid".into());
        }
        let instance_id = if input.instance_id.trim().is_empty() {
            String::new()
        } else {
            require_id("instance_id", &input.instance_id)?
        };
        self.created(CreatedListing {
            listing_id: listing_id.clone(),
            seller_id,
            item_def_id,
            instance_id,
            quantity,
            currency,
            min_bid,
            buyout: input.buyout,
            house_fee_bps: input.house_fee_bps,
            ends_at_ms: input.ends_at_ms,
            item_lock_id: format!("auc-{listing_id}"),
        })
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Place a bid. A previous high bidder is recorded as outbid (refund).
    /// Bids after `ends_at_ms` are rejected when a deadline is set.
    pub fn place_bid(
        &mut self,
        bidder: &str,
        input: PlaceBidInput,
        now_ms: u64,
    ) -> Result<AuctionListingState, String> {
        self.require_active()?;
        self.require_before_end(now_ms)?;
        let bidder_id = require_id("bidder_id", bidder)?;
        if bidder_id == self.seller_id {
            return Err("seller cannot bid".into());
        }
        let amount = require_amount(input.amount)?;
        let min = if self.high_bid == 0 {
            self.min_bid
        } else {
            self.high_bid + 1
        };
        if amount < min {
            return Err(format!("bid must be at least {min}"));
        }
        if self.bids.len() >= AUCTION_BIDS_MAX {
            return Err("bid history is full".into());
        }
        let hold_id = require_op_id("hold_id", &input.hold_id)?;
        self.bid_placed(bidder_id, amount, hold_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Buy out at the listed price. Early buyout is allowed until the deadline.
    pub fn buyout(
        &mut self,
        buyer: &str,
        input: BuyoutInput,
        now_ms: u64,
    ) -> Result<AuctionListingState, String> {
        self.require_active()?;
        self.require_before_end(now_ms)?;
        if self.buyout == 0 {
            return Err("listing has no buyout".into());
        }
        let buyer_id = require_id("buyer_id", buyer)?;
        if buyer_id == self.seller_id {
            return Err("seller cannot buy out".into());
        }
        let hold_id = require_op_id("hold_id", &input.hold_id)?;
        self.bought_out(buyer_id, self.buyout, hold_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Cancel a listing with no winning settlement. High bidder is refunded.
    #[command(
        "auction.cancel",
        shard = listing_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn cancel_listing(
        &mut self,
        #[principal] actor: &str,
        input: ListingIdInput,
    ) -> Result<AuctionListingState, String> {
        let _ = input;
        if self.status == AUCTION_CANCELLED {
            return Ok(self.state());
        }
        self.require_active()?;
        if actor != self.seller_id {
            return Err("only the seller may cancel".into());
        }
        self.cancelled().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Settle after buyout, or after the listing ends with a high bidder.
    /// Active listings cannot settle before `ends_at_ms` when a deadline is set.
    pub fn settle_auction(
        &mut self,
        input: ListingIdInput,
        now_ms: u64,
    ) -> Result<AuctionListingState, String> {
        let _ = input;
        if self.status == AUCTION_SETTLED {
            return Ok(self.state());
        }
        if self.status == AUCTION_ACTIVE {
            if self.ends_at_ms == 0 || now_ms < self.ends_at_ms {
                return Err("listing has not ended".into());
            }
        } else if self.status != AUCTION_SOLD {
            return Err("nothing to settle".into());
        }
        if self.high_bidder_id.is_empty() || self.high_bid == 0 {
            return Err("no winning bid".into());
        }
        self.settled().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("auction.created", version = 1, domain)]
    fn created(&mut self, created: CreatedListing) {
        self.entity.set_id(&created.listing_id);
        self.listing_id = created.listing_id;
        self.seller_id = created.seller_id;
        self.item_def_id = created.item_def_id;
        self.instance_id = created.instance_id;
        self.quantity = created.quantity;
        self.currency = created.currency;
        self.min_bid = created.min_bid;
        self.buyout = created.buyout;
        self.house_fee_bps = created.house_fee_bps;
        self.status = AUCTION_ACTIVE.to_string();
        self.ends_at_ms = created.ends_at_ms;
        self.item_lock_id = created.item_lock_id;
    }

    #[event("auction.bid_placed", version = 1, domain)]
    fn bid_placed(&mut self, bidder_id: String, amount: u64, hold_id: String) {
        self.bids.push(AuctionBid {
            bidder_id: bidder_id.clone(),
            amount,
            hold_id: hold_id.clone(),
        });
        self.high_bidder_id = bidder_id;
        self.high_bid = amount;
        self.high_hold_id = hold_id;
    }

    #[event("auction.bought_out", version = 1, domain)]
    fn bought_out(&mut self, buyer_id: String, amount: u64, hold_id: String) {
        self.bids.push(AuctionBid {
            bidder_id: buyer_id.clone(),
            amount,
            hold_id: hold_id.clone(),
        });
        self.high_bidder_id = buyer_id;
        self.high_bid = amount;
        self.high_hold_id = hold_id;
        self.status = AUCTION_SOLD.to_string();
    }

    #[event("auction.cancelled", version = 1, domain)]
    fn cancelled(&mut self) {
        self.status = AUCTION_CANCELLED.to_string();
    }

    #[event("auction.settled", version = 1, domain)]
    fn settled(&mut self) {
        self.status = AUCTION_SETTLED.to_string();
    }
}

impl AuctionListing {
    /// Outward state.
    pub fn state(&self) -> AuctionListingState {
        AuctionListingState::from(self)
    }

    /// Seller proceeds after the house fee.
    pub fn seller_proceeds(&self) -> u64 {
        let fee = self.high_bid.saturating_mul(u64::from(self.house_fee_bps)) / 10_000;
        self.high_bid.saturating_sub(fee)
    }

    /// House fee on the winning bid.
    pub fn house_fee(&self) -> u64 {
        self.high_bid.saturating_sub(self.seller_proceeds())
    }

    /// Item lock id.
    pub fn item_lock_id(&self) -> &str {
        &self.item_lock_id
    }

    /// Winning hold id.
    pub fn high_hold_id(&self) -> &str {
        &self.high_hold_id
    }

    /// Listed item definition.
    pub fn item_def_id(&self) -> &str {
        &self.item_def_id
    }

    /// Unique instance, if any.
    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    /// Stack quantity.
    pub fn quantity(&self) -> u32 {
        self.quantity
    }

    /// Currency.
    pub fn currency(&self) -> &str {
        &self.currency
    }

    /// Seller.
    pub fn seller_id(&self) -> &str {
        &self.seller_id
    }

    /// High bidder.
    pub fn high_bidder_id(&self) -> &str {
        &self.high_bidder_id
    }

    /// High bid.
    pub fn high_bid(&self) -> u64 {
        self.high_bid
    }

    /// Previous high bidder to refund, if the latest bid outbid someone.
    pub fn last_outbid(&self) -> Option<&AuctionBid> {
        if self.bids.len() < 2 {
            None
        } else {
            self.bids.get(self.bids.len() - 2)
        }
    }

    fn require_active(&self) -> Result<(), String> {
        if self.status != AUCTION_ACTIVE {
            Err("listing is not active".into())
        } else {
            Ok(())
        }
    }

    fn require_before_end(&self, now_ms: u64) -> Result<(), String> {
        if self.ends_at_ms > 0 && now_ms >= self.ends_at_ms {
            Err("listing has ended".into())
        } else {
            Ok(())
        }
    }
}

/// Create listing input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreateListingInput {
    /// Listing id.
    pub listing_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Unique instance, if any.
    pub instance_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Currency.
    pub currency: String,
    /// Minimum bid.
    pub min_bid: u64,
    /// Buyout (`0` = none).
    pub buyout: u64,
    /// House fee in basis points.
    pub house_fee_bps: u32,
    /// End time Unix ms.
    pub ends_at_ms: u64,
}

/// Bid input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PlaceBidInput {
    /// Listing id.
    pub listing_id: String,
    /// Bid amount.
    pub amount: u64,
    /// Wallet hold id for this bid.
    pub hold_id: String,
}

/// Buyout input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct BuyoutInput {
    /// Listing id.
    pub listing_id: String,
    /// Wallet hold id for the buyout.
    pub hold_id: String,
}

/// Listing shard.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ListingIdInput {
    /// Listing id.
    pub listing_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, AuctionListing>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, AuctionListing>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_bid(
    ctx: &CausalCommandContext<'_, AuctionListing>,
    input: PlaceBidInput,
) -> Result<PreparedCommand<Succeeded<AuctionListingState>>, HandlerError> {
    let listing_id = require_id("listing_id", &input.listing_id).map_err(rejected)?;
    let bidder = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut listing = repo
        .get(&listing_id)
        .await?
        .ok_or_else(|| rejected("listing does not exist"))?;
    listing.place_bid(&bidder, input, now).map_err(rejected)?;
    let state = listing.state();
    repo.publish_events().commit(listing)?.succeeded(state)
}

async fn handle_buyout(
    ctx: &CausalCommandContext<'_, AuctionListing>,
    input: BuyoutInput,
) -> Result<PreparedCommand<Succeeded<AuctionListingState>>, HandlerError> {
    let listing_id = require_id("listing_id", &input.listing_id).map_err(rejected)?;
    let buyer = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut listing = repo
        .get(&listing_id)
        .await?
        .ok_or_else(|| rejected("listing does not exist"))?;
    listing.buyout(&buyer, input, now).map_err(rejected)?;
    let state = listing.state();
    repo.publish_events().commit(listing)?.succeeded(state)
}

async fn handle_settle(
    ctx: &CausalCommandContext<'_, AuctionListing>,
    input: ListingIdInput,
) -> Result<PreparedCommand<Succeeded<AuctionListingState>>, HandlerError> {
    let listing_id = require_id("listing_id", &input.listing_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut listing = repo
        .get(&listing_id)
        .await?
        .ok_or_else(|| rejected("listing does not exist"))?;
    listing.settle_auction(input, now).map_err(rejected)?;
    let state = listing.state();
    repo.publish_events().commit(listing)?.succeeded(state)
}

macro_rules! auction_clock_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = AuctionListing> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<AuctionListingState>>(
                        $command,
                    ))
                    .roles($roles)
                    .shard_by(|input: &$input| input.listing_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

auction_clock_command!(
    Bid,
    PLACE_BID,
    PlaceBidInput,
    [PLAYER_ROLE],
    is_player,
    handle_bid
);
auction_clock_command!(
    Buyout,
    BUYOUT,
    BuyoutInput,
    [PLAYER_ROLE],
    is_player,
    handle_buyout
);
auction_clock_command!(
    Settle,
    SETTLE_AUCTION,
    ListingIdInput,
    [ADMIN_ROLE],
    is_admin,
    handle_settle
);

/// Install every auction command on service routes.
pub fn install_auction_listing<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = AuctionListing> + Send + Sync + 'static,
{
    routes
        .mount(Create)
        .mount(Bid)
        .mount(Buyout)
        .mount(Cancel)
        .mount(Settle)
}

/// Mount every auction command.
pub fn mount_auction_listing(cell: AggregateCell<AuctionListing>) -> AggregateCell<AuctionListing> {
    cell.mount(Create)
        .mount(Bid)
        .mount(Buyout)
        .mount(Cancel)
        .mount(Settle)
}

/// Create listing command.
pub const CREATE_LISTING: &str = Create::COMMAND;
/// Place bid command.
pub const PLACE_BID: &str = "auction.bid";
/// Buyout command.
pub const BUYOUT: &str = "auction.buyout";
/// Cancel listing command.
pub const CANCEL_LISTING: &str = Cancel::COMMAND;
/// Settle command.
pub const SETTLE_AUCTION: &str = "auction.settle";
