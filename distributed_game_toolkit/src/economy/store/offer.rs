//! Time-boxed store offers.

#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};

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
    PURCHASE_LIMIT_MAX,
};
use crate::roles::{session_entitlements, PLAYER_ROLE};

/// Aggregate type (cell `StoreOffer:{offer_id}`).
pub const STORE_OFFER: &str = "StoreOffer";

#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct StoreOffer {
    entity: Entity,
    offer_id: String,
    item_def_id: String,
    quantity: u32,
    currency: String,
    price: u64,
    starts_at_ms: u64,
    ends_at_ms: u64,
    purchase_limit: u32,
    entitlement: String,
    purchases: BTreeMap<String, u32>,
    applied: BTreeSet<String>,
}

/// Event payload for creating an offer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedOffer {
    /// Offer id.
    pub offer_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Currency.
    pub currency: String,
    /// Price.
    pub price: u64,
    /// Window start.
    pub starts_at_ms: u64,
    /// Window end.
    pub ends_at_ms: u64,
    /// Purchase limit.
    pub purchase_limit: u32,
    /// Entitlement.
    pub entitlement: String,
}

/// Post-transition offer: one `store_offers` row.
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
pub struct StoreOfferState {
    /// Offer id.
    pub offer_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Quantity per purchase.
    pub quantity: u32,
    /// Currency.
    pub currency: String,
    /// Price.
    pub price: u64,
    /// Window start.
    pub starts_at_ms: u64,
    /// Window end.
    pub ends_at_ms: u64,
    /// Per-player purchase limit.
    pub purchase_limit: u32,
    /// Required entitlement, or empty.
    pub entitlement: String,
    /// Total purchases.
    pub purchase_count: u32,
}

impl From<&StoreOffer> for StoreOfferState {
    fn from(offer: &StoreOffer) -> Self {
        Self {
            offer_id: offer.offer_id.clone(),
            item_def_id: offer.item_def_id.clone(),
            quantity: offer.quantity,
            currency: offer.currency.clone(),
            price: offer.price,
            starts_at_ms: offer.starts_at_ms,
            ends_at_ms: offer.ends_at_ms,
            purchase_limit: offer.purchase_limit,
            entitlement: offer.entitlement.clone(),
            purchase_count: offer.purchases.values().copied().sum(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "StoreOffer",
    events = "StoreOfferEvent",
    domain_state = StoreOfferState
)]
impl StoreOffer {
    /// Create or replace a time-boxed offer.
    #[command(
        "store.create_offer",
        shard = offer_id,
        load = or_create,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn create_offer(
        &mut self,
        #[principal] _admin: &str,
        input: CreateOfferInput,
    ) -> Result<StoreOfferState, String> {
        let offer_id = require_id("offer_id", &input.offer_id)?;
        let item_def_id = require_id("item_def_id", &input.item_def_id)?;
        let quantity = require_quantity(input.quantity)?;
        let currency = require_currency(&input.currency)?;
        let price = require_amount(input.price)?;
        if input.purchase_limit == 0 || input.purchase_limit > PURCHASE_LIMIT_MAX {
            return Err(format!("purchase_limit must be 1..={PURCHASE_LIMIT_MAX}"));
        }
        if input.ends_at_ms > 0 && input.ends_at_ms <= input.starts_at_ms {
            return Err("ends_at_ms must be after starts_at_ms".into());
        }
        let entitlement = if input.entitlement.trim().is_empty() {
            String::new()
        } else {
            require_id("entitlement", &input.entitlement)?
        };
        if self.offer_id.is_empty() {
            self.created(CreatedOffer {
                offer_id,
                item_def_id,
                quantity,
                currency,
                price,
                starts_at_ms: input.starts_at_ms,
                ends_at_ms: input.ends_at_ms,
                purchase_limit: input.purchase_limit,
                entitlement,
            })
            .map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    /// Purchase using the host clock and entitlements resolved by the host.
    /// The same `purchase_id` is a no-op.
    pub fn purchase_at(
        &mut self,
        player: &str,
        purchase_id: &str,
        now_ms: u64,
        entitlements: &[String],
    ) -> Result<StoreOfferState, String> {
        if self.offer_id.is_empty() {
            return Err("offer does not exist".into());
        }
        let player_id = require_id("player_id", player)?;
        let purchase_id = require_op_id("purchase_id", purchase_id)?;
        if self.applied.contains(&purchase_id) {
            return Ok(self.state());
        }
        if now_ms < self.starts_at_ms {
            return Err("offer is not yet available".into());
        }
        if self.ends_at_ms > 0 && now_ms >= self.ends_at_ms {
            return Err("offer has ended".into());
        }
        if !self.entitlement.is_empty()
            && !entitlements.iter().any(|held| held == &self.entitlement)
        {
            return Err("entitlement required".into());
        }
        let bought = self.purchases.get(&player_id).copied().unwrap_or(0);
        if bought >= self.purchase_limit {
            return Err("purchase limit reached".into());
        }
        self.purchased(player_id, purchase_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("store.offer_created", version = 1, domain)]
    fn created(&mut self, created: CreatedOffer) {
        self.entity.set_id(&created.offer_id);
        self.offer_id = created.offer_id;
        self.item_def_id = created.item_def_id;
        self.quantity = created.quantity;
        self.currency = created.currency;
        self.price = created.price;
        self.starts_at_ms = created.starts_at_ms;
        self.ends_at_ms = created.ends_at_ms;
        self.purchase_limit = created.purchase_limit;
        self.entitlement = created.entitlement;
    }

    #[event("store.purchased", version = 1, domain)]
    fn purchased(&mut self, player_id: String, purchase_id: String) {
        *self.purchases.entry(player_id).or_insert(0) += 1;
        self.applied.insert(purchase_id);
    }
}

impl StoreOffer {
    /// Outward state.
    pub fn state(&self) -> StoreOfferState {
        StoreOfferState::from(self)
    }

    /// Purchases by `player_id`.
    pub fn purchases_of(&self, player_id: &str) -> u32 {
        self.purchases.get(player_id).copied().unwrap_or(0)
    }
}

/// Create offer input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreateOfferInput {
    /// Offer id.
    pub offer_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Currency.
    pub currency: String,
    /// Price.
    pub price: u64,
    /// Window start.
    pub starts_at_ms: u64,
    /// Window end (`0` = open).
    pub ends_at_ms: u64,
    /// Per-player limit.
    pub purchase_limit: u32,
    /// Optional entitlement.
    pub entitlement: String,
}

/// Purchase input. Time and entitlements come from the host, never the caller.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PurchaseOfferInput {
    /// Offer id.
    pub offer_id: String,
    /// Idempotency id.
    pub purchase_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, StoreOffer>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
}

async fn handle_purchase(
    ctx: &CausalCommandContext<'_, StoreOffer>,
    input: PurchaseOfferInput,
) -> Result<PreparedCommand<Succeeded<StoreOfferState>>, HandlerError> {
    let offer_id = require_id("offer_id", &input.offer_id).map_err(rejected)?;
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let entitlements = session_entitlements(ctx.session());
    let repo = ctx.repo();
    let mut offer = repo
        .get(&offer_id)
        .await?
        .ok_or_else(|| rejected("offer does not exist"))?;
    offer
        .purchase_at(&player_id, &input.purchase_id, now, &entitlements)
        .map_err(rejected)?;
    let state = offer.state();
    repo.publish_events().commit(offer)?.succeeded(state)
}

struct Purchase;
impl<D> PortableCommand<D> for Purchase
where
    D: CausalRouteDependencies<Aggregate = StoreOffer> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                PurchaseOfferInput,
                Succeeded<StoreOfferState>,
            >(PURCHASE))
            .roles([PLAYER_ROLE])
            .shard_by(|input: &PurchaseOfferInput| input.offer_id.clone())
            .requires(Capability::Clock)
            .guarded(is_player, handle_purchase)
    }
}

/// Install every store-offer command on service routes.
pub fn install_store_offer<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = StoreOffer> + Send + Sync + 'static,
{
    routes.mount(CreateOffer).mount(Purchase)
}

/// Mount store offer commands.
pub fn mount_store_offer(cell: AggregateCell<StoreOffer>) -> AggregateCell<StoreOffer> {
    cell.mount(CreateOffer).mount(Purchase)
}

/// Create offer command name.
pub const CREATE_OFFER: &str = CreateOffer::COMMAND;
/// Purchase command name.
pub const PURCHASE: &str = "store.purchase";
