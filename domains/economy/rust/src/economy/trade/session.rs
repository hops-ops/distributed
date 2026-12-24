//! Two-player trade session protocol.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
    TRANSPORT_ROLE,
};
use distributed::saga::SagaReply;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::rejected;

use crate::error::{require_currency, require_id, require_quantity, OFFER_LINES_MAX};

/// Aggregate type (cell `TradeSession:{trade_id}`).
pub const TRADE_SESSION: &str = "TradeSession";

/// Trade is open for offers.
pub const TRADE_OPEN: &str = "open";
/// Both sides have locked.
pub const TRADE_LOCKED: &str = "locked";
/// Both sides confirmed; settlement should run.
pub const TRADE_SETTLING: &str = "settling";
/// Settlement commit is durable.
pub const TRADE_COMMITTED: &str = "committed";
/// Settlement completed.
pub const TRADE_COMPLETED: &str = "completed";
/// Cancelled; holds must be released.
pub const TRADE_CANCELLED: &str = "cancelled";

/// One stack or unique line on a trade offer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeItemLine {
    /// Item definition (stacks).
    pub item_def_id: String,
    /// Unique instance, if any.
    pub instance_id: String,
    /// Stack quantity (`1` for unique).
    pub quantity: u32,
}

/// One side's offer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeOffer {
    /// Items offered.
    pub items: Vec<TradeItemLine>,
    /// Currency offered.
    pub currency: String,
    /// Amount offered.
    pub amount: u64,
}

/// Two-player trade session.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct TradeSession {
    entity: Entity,
    trade_id: String,
    initiator_id: String,
    counterparty_id: String,
    status: String,
    initiator_offer: TradeOffer,
    counterparty_offer: TradeOffer,
    initiator_locked: bool,
    counterparty_locked: bool,
    initiator_confirmed: bool,
    counterparty_confirmed: bool,
    /// Aggregate version recorded when both sides confirmed.
    settling_version: u64,
}

/// Post-transition trade: one `trade_sessions` row.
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
pub struct TradeSessionState {
    /// Trade id.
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

impl From<&TradeSession> for TradeSessionState {
    fn from(trade: &TradeSession) -> Self {
        Self {
            trade_id: trade.trade_id.clone(),
            initiator_id: trade.initiator_id.clone(),
            counterparty_id: trade.counterparty_id.clone(),
            status: trade.status.clone(),
            initiator_offer_json: serde_json::to_string(&trade.initiator_offer)
                .unwrap_or_else(|_| "{}".into()),
            counterparty_offer_json: serde_json::to_string(&trade.counterparty_offer)
                .unwrap_or_else(|_| "{}".into()),
            initiator_locked: trade.initiator_locked,
            counterparty_locked: trade.counterparty_locked,
            initiator_confirmed: trade.initiator_confirmed,
            counterparty_confirmed: trade.counterparty_confirmed,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "TradeSession",
    events = "TradeSessionEvent",
    domain_state = TradeSessionState
)]
impl TradeSession {
    /// Open a trade and record the initiator's offer. Re-proposing while open
    /// replaces that side's offer and clears locks/confirms.
    #[command(
        "trade.propose_offer",
        shard = trade_id,
        load = or_create,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn propose_offer(
        &mut self,
        #[principal] actor: &str,
        input: ProposeOfferInput,
    ) -> Result<TradeSessionState, String> {
        let trade_id = require_id("trade_id", &input.trade_id)?;
        let actor = require_id("player_id", actor)?;
        let offer = validate_offer(&input.offer)?;
        if self.trade_id.is_empty() {
            let counterparty_id = require_id("counterparty_id", &input.counterparty_id)?;
            if counterparty_id == actor {
                return Err("cannot trade with yourself".into());
            }
            self.opened(trade_id, actor, counterparty_id, offer)
                .map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        self.require_open_or_locked()?;
        self.require_party(&actor)?;
        if self.status == TRADE_SETTLING {
            return Err("trade is settling".into());
        }
        self.offer_proposed(actor, offer)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Lock the caller's current offer. Both locks move the session to locked.
    #[command(
        "trade.lock_offer",
        shard = trade_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn lock_offer(
        &mut self,
        #[principal] actor: &str,
        input: TradeIdInput,
    ) -> Result<TradeSessionState, String> {
        let _ = input;
        self.require_open_or_locked()?;
        let actor = require_id("player_id", actor)?;
        self.require_party(&actor)?;
        if self.offer_of(&actor).items.is_empty() && self.offer_of(&actor).amount == 0 {
            return Err("propose an offer before locking".into());
        }
        if self.is_locked(&actor) {
            return Ok(self.state());
        }
        self.offer_locked(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Confirm a locked trade. Both confirms move the session to settling.
    #[command(
        "trade.confirm",
        shard = trade_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn confirm_trade(
        &mut self,
        #[principal] actor: &str,
        input: TradeIdInput,
    ) -> Result<TradeSessionState, String> {
        let _ = input;
        if self.status == TRADE_SETTLING || self.status == TRADE_COMPLETED {
            return Ok(self.state());
        }
        if self.status != TRADE_LOCKED {
            return Err("both offers must be locked".into());
        }
        let actor = require_id("player_id", actor)?;
        self.require_party(&actor)?;
        if self.is_confirmed(&actor) {
            return Ok(self.state());
        }
        self.trade_confirmed(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Cancel the trade. Completed trades cannot be cancelled.
    #[command(
        "trade.cancel",
        shard = trade_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn cancel_trade(
        &mut self,
        #[principal] actor: &str,
        input: TradeIdInput,
    ) -> Result<TradeSessionState, String> {
        let _ = input;
        if self.status == TRADE_CANCELLED {
            return Ok(self.state());
        }
        if self.status == TRADE_COMPLETED {
            return Err("trade already completed".into());
        }
        if self.status == TRADE_SETTLING || self.status == TRADE_COMMITTED {
            return Err("trade is settling".into());
        }
        let actor = require_id("player_id", actor)?;
        self.require_party(&actor)?;
        self.trade_cancelled(actor).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Mark settlement complete (host / saga).
    #[command(
        "trade.complete",
        shard = trade_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn complete_trade(
        &mut self,
        #[principal] _admin: &str,
        input: TradeIdInput,
    ) -> Result<TradeSessionState, String> {
        let _ = input;
        if self.status == TRADE_COMPLETED {
            return Ok(self.state());
        }
        if self.status != TRADE_COMMITTED && self.status != TRADE_SETTLING {
            return Err("trade is not settling".into());
        }
        self.trade_completed().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Durable settlement commit bound to the confirmed session version.
    pub fn commit_settlement(
        &mut self,
        trade_id: &str,
        session_version: u64,
    ) -> Result<TradeSessionState, String> {
        let trade_id = require_id("trade_id", trade_id)?;
        if self.trade_id != trade_id {
            return Err("trade id mismatch".into());
        }
        if self.status == TRADE_COMMITTED || self.status == TRADE_COMPLETED {
            return Ok(self.state());
        }
        if self.status == TRADE_CANCELLED {
            return Err("trade is cancelled".into());
        }
        if self.status != TRADE_SETTLING {
            return Err("trade is not settling".into());
        }
        if session_version != 0 && session_version != self.entity.version() {
            return Err("trade session version mismatch".into());
        }
        self.trade_committed().map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Abort settlement only before the commit decision.
    pub fn abort_settlement(&mut self, trade_id: &str) -> Result<TradeSessionState, String> {
        let trade_id = require_id("trade_id", trade_id)?;
        if self.trade_id != trade_id {
            return Err("trade id mismatch".into());
        }
        if self.status == TRADE_COMMITTED || self.status == TRADE_COMPLETED {
            return Err("trade is already committed".into());
        }
        if self.status == TRADE_CANCELLED {
            return Ok(self.state());
        }
        if self.status != TRADE_SETTLING {
            return Err("trade is not settling".into());
        }
        self.trade_cancelled("settlement".into())
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Resolve an unknown commit outcome. An uncommitted trade is aborted.
    /// A committed trade stays committed so settlement can recover forward.
    pub fn resolve_settlement(&mut self, trade_id: &str) -> Result<TradeSessionState, String> {
        let trade_id = require_id("trade_id", trade_id)?;
        if self.trade_id != trade_id {
            return Err("trade id mismatch".into());
        }
        if self.status == TRADE_COMMITTED
            || self.status == TRADE_COMPLETED
            || self.status == TRADE_CANCELLED
        {
            return Ok(self.state());
        }
        if self.status != TRADE_SETTLING {
            return Err("trade is not settling".into());
        }
        self.trade_cancelled("settlement".into())
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Current aggregate version.
    pub fn version(&self) -> u64 {
        self.entity.version()
    }

    #[event("trade.opened", version = 1, domain)]
    fn opened(
        &mut self,
        trade_id: String,
        initiator_id: String,
        counterparty_id: String,
        offer: TradeOffer,
    ) {
        self.entity.set_id(&trade_id);
        self.trade_id = trade_id;
        self.initiator_id = initiator_id;
        self.counterparty_id = counterparty_id;
        self.status = TRADE_OPEN.to_string();
        self.initiator_offer = offer;
    }

    #[event("trade.offer_proposed", version = 1, domain)]
    fn offer_proposed(&mut self, actor: String, offer: TradeOffer) {
        if actor == self.initiator_id {
            self.initiator_offer = offer;
        } else {
            self.counterparty_offer = offer;
        }
        self.initiator_locked = false;
        self.counterparty_locked = false;
        self.initiator_confirmed = false;
        self.counterparty_confirmed = false;
        self.status = TRADE_OPEN.to_string();
    }

    #[event("trade.offer_locked", version = 1, domain)]
    fn offer_locked(&mut self, actor: String) {
        if actor == self.initiator_id {
            self.initiator_locked = true;
        } else {
            self.counterparty_locked = true;
        }
        if self.initiator_locked && self.counterparty_locked {
            self.status = TRADE_LOCKED.to_string();
        }
    }

    #[event("trade.confirmed", version = 1, domain)]
    fn trade_confirmed(&mut self, actor: String) {
        if actor == self.initiator_id {
            self.initiator_confirmed = true;
        } else {
            self.counterparty_confirmed = true;
        }
        if self.initiator_confirmed && self.counterparty_confirmed {
            self.status = TRADE_SETTLING.to_string();
            self.settling_version = self.entity.version().saturating_add(1);
        }
    }

    #[event("trade.committed", version = 1, domain)]
    fn trade_committed(&mut self) {
        self.status = TRADE_COMMITTED.to_string();
    }

    #[event("trade.cancelled", version = 1, domain)]
    fn trade_cancelled(&mut self, _actor: String) {
        self.status = TRADE_CANCELLED.to_string();
        self.initiator_locked = false;
        self.counterparty_locked = false;
        self.initiator_confirmed = false;
        self.counterparty_confirmed = false;
    }

    #[event("trade.completed", version = 1, domain)]
    fn trade_completed(&mut self) {
        self.status = TRADE_COMPLETED.to_string();
    }
}

impl TradeSession {
    /// Outward state.
    pub fn state(&self) -> TradeSessionState {
        TradeSessionState::from(self)
    }

    /// Initiator offer.
    pub fn initiator_offer(&self) -> &TradeOffer {
        &self.initiator_offer
    }

    /// Counterparty offer.
    pub fn counterparty_offer(&self) -> &TradeOffer {
        &self.counterparty_offer
    }

    fn require_party(&self, actor: &str) -> Result<(), String> {
        if actor == self.initiator_id || actor == self.counterparty_id {
            Ok(())
        } else {
            Err("not a party to this trade".into())
        }
    }

    fn require_open_or_locked(&self) -> Result<(), String> {
        match self.status.as_str() {
            TRADE_OPEN | TRADE_LOCKED => Ok(()),
            TRADE_CANCELLED => Err("trade is cancelled".into()),
            TRADE_COMPLETED => Err("trade already completed".into()),
            TRADE_SETTLING | TRADE_COMMITTED => Err("trade is settling".into()),
            _ => Err("trade is not open".into()),
        }
    }

    fn offer_of(&self, actor: &str) -> &TradeOffer {
        if actor == self.initiator_id {
            &self.initiator_offer
        } else {
            &self.counterparty_offer
        }
    }

    fn is_locked(&self, actor: &str) -> bool {
        if actor == self.initiator_id {
            self.initiator_locked
        } else {
            self.counterparty_locked
        }
    }

    fn is_confirmed(&self, actor: &str) -> bool {
        if actor == self.initiator_id {
            self.initiator_confirmed
        } else {
            self.counterparty_confirmed
        }
    }
}

fn validate_offer(offer: &TradeOfferInput) -> Result<TradeOffer, String> {
    if offer.items.len() > OFFER_LINES_MAX {
        return Err(format!("at most {OFFER_LINES_MAX} offer lines"));
    }
    let mut items = Vec::new();
    for line in &offer.items {
        let quantity = require_quantity(line.quantity)?;
        let instance_id = if line.instance_id.trim().is_empty() {
            String::new()
        } else {
            require_id("instance_id", &line.instance_id)?
        };
        let item_def_id = if line.item_def_id.trim().is_empty() {
            String::new()
        } else {
            require_id("item_def_id", &line.item_def_id)?
        };
        if instance_id.is_empty() && item_def_id.is_empty() {
            return Err("offer line needs item_def_id or instance_id".into());
        }
        items.push(TradeItemLine {
            item_def_id,
            instance_id,
            quantity,
        });
    }
    let (currency, amount) = if offer.amount == 0 {
        (String::new(), 0)
    } else {
        (require_currency(&offer.currency)?, offer.amount)
    };
    if items.is_empty() && amount == 0 {
        return Err("offer must include items or currency".into());
    }
    Ok(TradeOffer {
        items,
        currency,
        amount,
    })
}

/// [`propose_offer`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ProposeOfferInput {
    /// Trade id.
    pub trade_id: String,
    /// Counterparty (required when opening).
    pub counterparty_id: String,
    /// Offer.
    pub offer: TradeOfferInput,
}

/// Offer payload.
#[derive(Debug, Clone, Default, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct TradeOfferInput {
    /// Item lines.
    pub items: Vec<TradeItemLineInput>,
    /// Currency.
    pub currency: String,
    /// Amount.
    pub amount: u64,
}

/// One offer line.
#[derive(Debug, Clone, Default, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct TradeItemLineInput {
    /// Item definition.
    pub item_def_id: String,
    /// Unique instance.
    pub instance_id: String,
    /// Quantity.
    pub quantity: u32,
}

/// Trade shard.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct TradeIdInput {
    /// Trade id.
    pub trade_id: String,
}

/// Commit settlement (transport).
pub const COMMIT_SETTLEMENT: &str = "trade.commit_settlement";
/// Abort settlement before commit (transport).
pub const ABORT_SETTLEMENT: &str = "trade.abort_settlement";
/// Resolve an unknown commit outcome (transport).
pub const RESOLVE_SETTLEMENT: &str = "trade.resolve_settlement";
/// Complete a committed settlement (transport).
pub const COMPLETE_SETTLEMENT: &str = "trade.complete_settlement";

/// Transport input for session settlement.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SettlementCommitInput {
    /// Trade id.
    pub trade_id: String,
    /// Confirmed session version the saga was started against.
    pub session_version: u64,
}

async fn handle_session_settlement(
    ctx: &CausalCommandContext<'_, TradeSession>,
    input: SettlementCommitInput,
) -> Result<PreparedCommand<Succeeded<TradeSessionState>>, HandlerError> {
    let reply = SagaReply::from_session(ctx.session()).map_err(rejected)?;
    let trade_id = require_id("trade_id", &input.trade_id).map_err(rejected)?;
    let mut trade = ctx
        .get(&trade_id)
        .await?
        .ok_or_else(|| rejected("trade does not exist"))?;
    let outcome = match ctx.command_name() {
        COMMIT_SETTLEMENT => trade
            .commit_settlement(&trade_id, input.session_version)
            .map(|_| ()),
        ABORT_SETTLEMENT => trade.abort_settlement(&trade_id).map(|_| ()),
        RESOLVE_SETTLEMENT => trade.resolve_settlement(&trade_id).map(|_| ()),
        COMPLETE_SETTLEMENT => trade
            .complete_trade(
                "admin",
                TradeIdInput {
                    trade_id: trade_id.clone(),
                },
            )
            .map(|_| ()),
        other => Err(format!("unknown trade settlement command {other}")),
    };
    let state = trade.state();
    let reply = match &outcome {
        Ok(()) => reply.succeeded_json(&state),
        Err(reason) => reply.failed(reason.clone()),
    }
    .map_err(rejected)?;
    ctx.publish_events()
        .outbox(reply)
        .commit(trade)?
        .succeeded(state)
}

macro_rules! session_settlement_command {
    ($name:ident, $command:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = TradeSession> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<
                        SettlementCommitInput,
                        Succeeded<TradeSessionState>,
                    >($command))
                    .roles([TRANSPORT_ROLE])
                    .shard_by(|input: &SettlementCommitInput| input.trade_id.clone())
                    .handle(handle_session_settlement)
            }
        }
    };
}

session_settlement_command!(CommitSettlement, COMMIT_SETTLEMENT);
session_settlement_command!(AbortSettlement, ABORT_SETTLEMENT);
session_settlement_command!(ResolveSettlement, RESOLVE_SETTLEMENT);
session_settlement_command!(CompleteSettlement, COMPLETE_SETTLEMENT);

/// Install every trade-session command on service routes.
pub fn install_trade_session<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = TradeSession> + Send + Sync + 'static,
{
    routes
        .mount(ProposeOffer)
        .mount(LockOffer)
        .mount(Confirm)
        .mount(Cancel)
        .mount(Complete)
        .mount(CommitSettlement)
        .mount(AbortSettlement)
        .mount(ResolveSettlement)
        .mount(CompleteSettlement)
}

/// Mount every trade-session command.
pub fn mount_trade_session(cell: AggregateCell<TradeSession>) -> AggregateCell<TradeSession> {
    cell.mount(ProposeOffer)
        .mount(LockOffer)
        .mount(Confirm)
        .mount(Cancel)
        .mount(Complete)
        .mount(CommitSettlement)
        .mount(AbortSettlement)
        .mount(ResolveSettlement)
        .mount(CompleteSettlement)
}

/// Generated command mount names follow the method names.
pub const PROPOSE_OFFER: &str = ProposeOffer::COMMAND;
/// Lock offer command.
pub const LOCK_OFFER: &str = LockOffer::COMMAND;
/// Confirm command.
pub const CONFIRM_TRADE: &str = Confirm::COMMAND;
/// Cancel command.
pub const CANCEL_TRADE: &str = Cancel::COMMAND;
